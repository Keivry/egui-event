use {
    proc_macro::TokenStream,
    proc_macro2::{Ident, Span, TokenStream as TokenStream2},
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

/// Convert a `CamelCase` or `camelCase` identifier to `SCREAMING_SNAKE_CASE`.
/// Used to derive variant constant names, e.g. `ButtonClicked` → `BUTTON_CLICKED`.
fn to_screaming_snake(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_uppercase() && i > 0 {
            // Insert underscore before uppercase unless the previous char was
            // already an underscore or the next char is lowercase (avoids
            // splitting acronyms like `HTTPSClient` → `HTTPS_CLIENT`).
            let prev_is_lower = chars[i - 1].is_lowercase() || chars[i - 1].is_ascii_digit();
            let next_is_lower = chars
                .get(i + 1)
                .map(|c| c.is_lowercase())
                .unwrap_or(false);
            if prev_is_lower || next_is_lower {
                out.push('_');
            }
        }
        out.push(c.to_uppercase().next().unwrap());
    }
    out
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
/// # Associated constants
///
/// The macro also generates compile-time associated constants so you never need
/// to maintain a parallel `const` block:
///
/// **Struct** — one constant:
/// * `TypeName::EVENT_ID: EventId` — the struct's event ID.
///
/// **Enum** — one constant per variant, plus a convenience alias:
/// * `EnumName::EVENT_ID` — ID of the **first** variant (useful as a single
///   pipeline registration key when all variants share one pipeline).
/// * `EnumName::VARIANT_NAME_ID` — individual ID for each variant
///   (variant name converted to `SCREAMING_SNAKE_CASE`).
///
/// ```rust
/// use egui_event_macros::Event;
/// use egui_event::EventId;
///
/// #[derive(Clone, Event)]
/// pub struct LoginEvent { pub username: String }
///
/// // Struct: single constant, matches id() on any instance.
/// let ev = LoginEvent { username: "alice".to_string() };
/// assert_eq!(LoginEvent::EVENT_ID, ev.id());
///
/// #[derive(Clone, Debug, Event)]
/// pub enum UiAction {
///     ButtonClicked(String),
///     SliderMoved(f32),
///     #[event_id(999)]
///     AdminReset,
/// }
///
/// // Enum: per-variant *_ID constants.
/// assert_eq!(UiAction::BUTTON_CLICKED_ID, UiAction::ButtonClicked(String::new()).id());
/// assert_eq!(UiAction::SLIDER_MOVED_ID,   UiAction::SliderMoved(0.0).id());
/// assert_eq!(UiAction::ADMIN_RESET_ID,    999);
/// // EVENT_ID is the first variant's ID.
/// assert_eq!(UiAction::EVENT_ID, UiAction::BUTTON_CLICKED_ID);
/// ```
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

                impl #impl_generics #name #ty_generics #where_clause {
                    /// The event ID for this type, as a compile-time constant.
                    ///
                    /// Use this constant to register pipelines and match productions
                    /// without keeping a separate `const` in sync:
                    ///
                    /// ```rust,ignore
                    /// dispatcher.register(MyEvent::EVENT_ID, pipeline);
                    /// // ...
                    /// if ev.id() == MyEvent::EVENT_ID { ... }
                    /// ```
                    pub const EVENT_ID: ::egui_event::EventId = #id;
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

            // Build per-variant associated constants: VARIANT_NAME_ID.
            let variant_consts: Result<Vec<TokenStream2>, syn::Error> = data_enum
                .variants
                .iter()
                .map(|v| {
                    let v_ident = &v.ident;
                    let qualified = format!("{}::{}", name_str, v_ident);
                    let id = parse_event_id_attr(&v.attrs, &qualified, v_ident)?;
                    // ButtonClicked -> BUTTON_CLICKED_ID
                    let const_name = format!("{}_ID", to_screaming_snake(&v_ident.to_string()));
                    let const_ident = Ident::new(&const_name, Span::call_site());
                    let doc = format!("Event ID for [`{name_str}::{v_ident}`].");
                    Ok(quote! {
                        #[doc = #doc]
                        pub const #const_ident: ::egui_event::EventId = #id;
                    })
                })
                .collect();
            let variant_consts = match variant_consts {
                Ok(v) => v,
                Err(e) => return e.to_compile_error().into(),
            };

            // Determine the "primary" EVENT_ID for the enum as a whole.
            // We use the smallest variant id (first in source order) so there is
            // always a single stable constant callers can use to register a pipeline.
            // The per-variant *_ID constants are used for matching productions.
            let first_variant = data_enum.variants.first().unwrap();
            let first_qualified = format!("{}::{}", name_str, first_variant.ident);
            let enum_event_id = match parse_event_id_attr(
                &first_variant.attrs,
                &first_qualified,
                &first_variant.ident,
            ) {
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

                impl #impl_generics #name #ty_generics #where_clause {
                    /// The event ID of the **first variant**, provided as a convenience
                    /// constant for registering a single pipeline that handles all
                    /// variants of this enum.  Each variant has its own `*_ID` constant
                    /// for use when matching productions.
                    ///
                    /// ```rust,ignore
                    /// // Register once for all UiAction variants:
                    /// dispatcher.register(UiAction::BUTTON_CLICKED_ID, pipeline);
                    /// // Match in update():
                    /// match ev.id() {
                    ///     UiAction::BUTTON_CLICKED_ID => { ... }
                    ///     UiAction::SLIDER_MOVED_ID => { ... }
                    ///     _ => {}
                    /// }
                    /// ```
                    pub const EVENT_ID: ::egui_event::EventId = #enum_event_id;
                    #(#variant_consts)*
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
