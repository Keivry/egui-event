use {
    proc_macro::TokenStream,
    proc_macro2::TokenStream as TokenStream2,
    quote::quote,
    syn::{parse_macro_input, Data, DeriveInput, Fields, GenericParam, LitInt},
};

// ── FNV-1a hash ──────────────────────────────────────────────────────────────────────────────
// Used to derive a stable u64 event ID from the type/variant name.
// The hash value is embedded as a literal in the generated code, so there is
// zero runtime cost.

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0001_0000_01b3;

fn fnv1a(s: &str) -> u64 {
    let mut h = FNV_OFFSET;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(FNV_PRIME);
    }
    h
}

// ── Helper: parse an optional #[event_id(N)] attribute ────────────────────────

/// Parse `#[event_id(N)]` from `attrs`; fall back to `fnv1a(fallback_name)`.
/// Returns a `Result` so call-sites can surface proper `syn::Error` diagnostics.
fn parse_event_id_attr(
    attrs: &[syn::Attribute],
    fallback_name: &str,
    span_tokens: &dyn quote::ToTokens,
) -> Result<u64, syn::Error> {
    match attrs.iter().find(|a| a.path().is_ident("event_id")) {
        None => Ok(fnv1a(fallback_name)),
        Some(attr) => {
            let lit: LitInt = attr.parse_args().map_err(|_| {
                syn::Error::new_spanned(
                    span_tokens,
                    "#[event_id(...)] must contain an integer literal, e.g. #[event_id(42)]",
                )
            })?;
            lit.base10_parse::<u64>().map_err(|_| {
                syn::Error::new_spanned(span_tokens, "#[event_id(...)] value must fit in a u64")
            })
        }
    }
}

/// Derive the `egui_event::Event` trait for a struct or enum.
///
/// Also implements `egui_event::EventPayload` and `egui_event::private::Sealed`
/// for the type so that `data()` can return a `&dyn EventPayload` with zero allocation.
///
/// # Generics
///
/// Type parameters are supported.  For each type parameter `T`, the macro adds
/// `T: Send + Sync + 'static` bounds so the impl satisfies all trait
/// requirements automatically.
///
/// Lifetime parameters are **not** supported and produce a compile-time error.
///
/// # ID resolution
///
/// The event ID is resolved at compile time:
///
/// 1. If `#[event_id(N)]` is present on the item (struct) or variant (enum), `N` is used directly.
/// 2. Otherwise the ID is the **FNV-1a hash** of:
///    * `"TypeName"` for structs.
///    * `"TypeName::VariantName"` for enum variants.
///
/// # `data()` behaviour — structs vs enums
///
/// **Struct**: `data()` returns `self as &dyn EventPayload`.
/// Downcast with `try_extract!(ev.data(), MyStruct)`.
///
/// **Enum**: `data()` returns `self as &dyn EventPayload` for all variants.
/// Downcast with `try_extract!(ev.data(), MyEnum)` and match on the variant.
///
/// | Variant form | `data()` returns | How to read |
/// |---|---|---|
/// | `Variant(T)` — single field | `self as &dyn EventPayload` | `try_extract!(ev.data(), MyEnum)` |
/// | `Variant(A, B, …)` — multiple fields | `self as &dyn EventPayload` | `try_extract!(ev.data(), MyEnum)` |
/// | `Variant { x: A, … }` — named fields | `self as &dyn EventPayload` | `try_extract!(ev.data(), MyEnum)` |
/// | `Variant` — unit | `self as &dyn EventPayload` | `try_extract!(ev.data(), MyEnum)` |
///
/// All variants return `&self` so you can always match the enum directly:
///
/// # Requirements
///
/// * The type must implement `Send` and `Sync`.
///
/// # Examples
///
/// ```rust
/// use egui_event_macros::Event;
///
/// #[derive(Clone, Event)]
/// pub struct LoginEvent {
///     pub username: String,
/// }
///
/// #[derive(Clone, Debug, Event)]
/// pub enum UiAction {
///     ButtonClicked(String), // try_extract!(ev.data(), UiAction)
///     #[event_id(999)]
///     AdminReset, // try_extract!(ev.data(), UiAction)
/// }
///
/// // Generic structs are supported:
/// #[derive(Clone, Event)]
/// pub struct Wrapper<T: Send + Sync + 'static> {
///     pub inner: T,
/// }
/// ```
#[proc_macro_derive(Event, attributes(event_id))]
pub fn derive_event(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let name = &input.ident;
    let name_str = name.to_string();

    // ── Reject lifetime parameters ─────────────────────────────────────────
    for param in &input.generics.params {
        if let GenericParam::Lifetime(lt) = param {
            return syn::Error::new_spanned(
                lt,
                "#[derive(Event)] does not support lifetime parameters",
            )
            .to_compile_error()
            .into();
        }
    }

    // ── Build generics with extra bounds for type params ───────────────────
    // Clone the generics so we can add `Send + Sync + 'static` to each
    // type parameter without modifying the original `input`.
    let mut augmented_generics = input.generics.clone();
    for param in &mut augmented_generics.params {
        if let GenericParam::Type(tp) = param {
            tp.bounds.push(syn::parse_quote!(Send));
            tp.bounds.push(syn::parse_quote!(Sync));
            tp.bounds.push(syn::parse_quote!('static));
        }
    }

    let (impl_generics, ty_generics, where_clause) = augmented_generics.split_for_impl();

    let expanded: TokenStream2 = match &input.data {
        Data::Struct(_) => {
            let id = match parse_event_id_attr(&input.attrs, &name_str, name) {
                Ok(v) => v,
                Err(e) => return e.to_compile_error().into(),
            };
            quote! {
                impl #impl_generics ::egui_event::private::Sealed
                    for #name #ty_generics #where_clause {}

                impl #impl_generics ::egui_event::EventPayload
                    for #name #ty_generics #where_clause
                {
                    fn as_any(&self) -> &dyn ::std::any::Any { self }
                }

                impl #impl_generics ::egui_event::Event
                    for #name #ty_generics #where_clause
                {
                    fn id(&self) -> ::egui_event::EventId { #id }
                    fn data(&self) -> &dyn ::egui_event::EventPayload { self }
                }
            }
        }

        Data::Enum(data_enum) => {
            // Build per-variant arms for id() and data().
            let id_arms: Result<Vec<TokenStream2>, syn::Error> = data_enum
                .variants
                .iter()
                .map(|v| {
                    let v_ident = &v.ident;
                    let qualified = format!("{}::{}", name_str, v_ident);
                    let id = parse_event_id_attr(&v.attrs, &qualified, v_ident)?;
                    Ok(quote! {
                        Self::#v_ident { .. } => #id
                    })
                })
                .collect();

            let id_arms = match id_arms {
                Ok(v) => v,
                Err(e) => return e.to_compile_error().into(),
            };

            // data() arms — all variants return `self as &dyn EventPayload`.
            //
            // Returning the inner field directly is impossible because EventPayload
            // is a sealed trait: only DataType and #[derive(Event)] types implement
            // it. Inner field types (String, f32, etc.) do not, so casting
            // `&field as &dyn EventPayload` would fail to compile.
            //
            // Callers downcast with try_extract!(ev.data(), MyEnum) and match.
            let data_arms: Vec<TokenStream2> = data_enum
                .variants
                .iter()
                .map(|v| {
                    let v_ident = &v.ident;
                    match &v.fields {
                        Fields::Unit => quote! {
                            Self::#v_ident => self as &dyn ::egui_event::EventPayload,
                        },
                        Fields::Unnamed(fu) if fu.unnamed.len() == 1 => quote! {
                            Self::#v_ident(..) => self as &dyn ::egui_event::EventPayload,
                        },
                        Fields::Unnamed(_) => quote! {
                            Self::#v_ident(..) => self as &dyn ::egui_event::EventPayload,
                        },
                        Fields::Named(_) => quote! {
                            Self::#v_ident { .. } => self as &dyn ::egui_event::EventPayload,
                        },
                    }
                })
                .collect();

            quote! {
                impl #impl_generics ::egui_event::private::Sealed
                    for #name #ty_generics #where_clause {}

                impl #impl_generics ::egui_event::EventPayload
                    for #name #ty_generics #where_clause
                {
                    fn as_any(&self) -> &dyn ::std::any::Any { self }
                }

                impl #impl_generics ::egui_event::Event
                    for #name #ty_generics #where_clause
                {
                    fn id(&self) -> ::egui_event::EventId {
                        match self {
                            #(#id_arms),*
                        }
                    }

                    fn data(&self) -> &dyn ::egui_event::EventPayload {
                        match self {
                            #(#data_arms)*
                        }
                    }
                }
            }
        }

        _ => {
            return syn::Error::new_spanned(
                name,
                "#[derive(Event)] is only supported on structs and enums, not unions"
            )
            .to_compile_error()
            .into();
        }
    };

    expanded.into()
}
