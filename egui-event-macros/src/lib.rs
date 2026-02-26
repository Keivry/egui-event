use {
    proc_macro::TokenStream,
    proc_macro2::{Ident, Span, TokenStream as TokenStream2},
    quote::quote,
    syn::{Data, DeriveInput, Fields, GenericParam, LitInt, parse_macro_input},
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
        h ^= u64::from(b);
        h = h.wrapping_mul(FNV_PRIME);
    }
    h
}

/// Convert a `CamelCase` or `camelCase` identifier to `SCREAMING_SNAKE_CASE`.
/// Used to derive variant constant names, e.g. `ButtonClicked` → `BUTTON_CLICKED`.
///
/// Only ASCII identifiers are supported; behaviour for non-ASCII characters is unspecified.
fn to_screaming_snake(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    let mut chars = s.chars().peekable();
    let mut prev: Option<char> = None;
    while let Some(c) = chars.next() {
        if c.is_uppercase() && prev.is_some() {
            // Insert an underscore before this uppercase letter when transitioning
            // from a lowercase/digit run to uppercase, or from uppercase to a
            // lowercase-starting word.  This handles common cases:
            //   ButtonClicked  -> BUTTON_CLICKED
            //   HTTPSClient    -> HTTPS_CLIENT
            // Note: consecutive-acronym names like `XMLFoo` produce `XML_FOO`
            // because the transition C->l triggers the split at the right boundary.
            let prev_is_lower = prev.is_some_and(|p| p.is_lowercase() || p.is_ascii_digit());
            let next_is_lower = chars.peek().is_some_and(|n| n.is_lowercase());
            if prev_is_lower || next_is_lower {
                out.push('_');
            }
        }
        out.push(c.to_ascii_uppercase());
        prev = Some(c);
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
/// **Enum** — one constant per variant:
/// * `EnumName::VARIANT_NAME_ID` — individual ID for each variant (variant name converted to
///   `SCREAMING_SNAKE_CASE`).
///
/// ```rust,ignore
/// use {egui_event::EventId, egui_event_macros::Event};
///
/// #[derive(Clone, Event)]
/// pub struct LoginEvent {
///     pub username: String,
/// }
///
/// // Struct: single constant, matches id() on any instance.
/// let ev = LoginEvent {
///     username: "alice".to_string(),
/// };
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
/// assert_eq!(
///     UiAction::BUTTON_CLICKED_ID,
///     UiAction::ButtonClicked(String::new()).id()
/// );
/// assert_eq!(UiAction::SLIDER_MOVED_ID, UiAction::SliderMoved(0.0).id());
/// assert_eq!(UiAction::ADMIN_RESET_ID, 999);
/// ```
///
/// # Requirements
///
/// * The type must implement `Send` and `Sync`.
///
/// # Examples
///
/// ```rust,ignore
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
#[allow(clippy::too_many_lines)]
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
            // Single pass over variants: compute id, id_arm, and variant_const
            // together so parse_event_id_attr is called exactly once per variant.
            let mut id_arms: Vec<TokenStream2> = Vec::with_capacity(data_enum.variants.len());
            let mut variant_consts: Vec<TokenStream2> =
                Vec::with_capacity(data_enum.variants.len());
            for v in &data_enum.variants {
                let v_ident = &v.ident;
                let qualified = format!("{name_str}::{v_ident}");
                let id = match parse_event_id_attr(&v.attrs, &qualified, v_ident) {
                    Ok(v) => v,
                    Err(e) => return e.to_compile_error().into(),
                };
                id_arms.push(quote! {
                    Self::#v_ident { .. } => #id
                });
                // ButtonClicked -> BUTTON_CLICKED_ID
                let const_name = format!("{}_ID", to_screaming_snake(&v_ident.to_string()));
                let const_ident = Ident::new(&const_name, Span::call_site());
                let doc = format!("Event ID for [`{name_str}::{v_ident}`].");
                variant_consts.push(quote! {
                    #[doc = #doc]
                    pub const #const_ident: ::egui_event::EventId = #id;
                });
            }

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

                impl #impl_generics #name #ty_generics #where_clause {
                    #(#variant_consts)*
                }
            }
        }

        Data::Union(_) => {
            return syn::Error::new_spanned(
                name,
                "#[derive(Event)] is only supported on structs and enums, not unions",
            )
            .to_compile_error()
            .into();
        }
    };

    expanded.into()
}
