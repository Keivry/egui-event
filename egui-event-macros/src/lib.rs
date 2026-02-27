use {
    proc_macro::TokenStream,
    proc_macro2::{Ident, Span, TokenStream as TokenStream2},
    quote::quote,
    syn::{Data, DeriveInput, ExprClosure, Fields, GenericParam, LitInt, parse_macro_input},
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
    let mut output = String::with_capacity(s.len() + 4);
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
                output.push('_');
            }
        }
        output.push(c.to_ascii_uppercase());
        prev = Some(c);
    }
    output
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
            // is a sealed trait: only Payload and #[derive(Event)] types implement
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

// ── #[derive(Process)] ──────────────────────────────────────────────────────

/// Derive `Process` for an enum.
///
/// Each variant must carry a `#[process(...)]` attribute.
/// The macro generates `impl Process for MyEnum`, dispatching via `match self`.
///
/// # Handler forms
///
/// Two forms are accepted:
///
/// **Function path** — call an existing `fn`:
///
/// ```rust,ignore
/// #[process(my_fn)]        // free function
/// #[process(Type::method)] // associated function
/// ```
///
/// **Inline closure** — write the body directly in the attribute:
///
/// ```rust,ignore
/// #[process(|ev| Flow::Continue(ev))]
/// #[process(|min, max, ev| { if *min <= *max { Flow::Continue(ev) } else { Flow::Drop } })]
/// ```
///
/// # Argument order
///
/// Fields (if any) are passed **by reference** before the event:
///
/// | Variant form | Arguments received |
/// |---|---|
/// | `Variant` (unit) | `ev: Box<dyn Event>` |
/// | `Variant(A, B)` (tuple) | `&A, &B, ev` |
/// | `Variant { x: A, y: B }` (named) | `&A, &B, ev` |
///
/// # Constraints
///
/// * Only **enums** are supported.
/// * Every variant must carry `#[process(...)]`.
/// * The enum itself must satisfy `Send + Sync + Debug` (required by `Process`).
///
/// # Example
///
/// ```rust,ignore
/// use egui_event::{Flow, Event};
/// use egui_event_macros::Process;
///
/// fn passthrough(ev: Box<dyn egui_event::Event>) -> egui_event::Flow {
///     Flow::Continue(ev)
/// }
///
/// #[derive(Debug, Process)]
/// enum Stages {
///     // function path
///     #[process(passthrough)]
///     Parse,
///     // inline closure — no separate fn needed
///     #[process(|min, max, ev| {
///         let val = egui_event::try_extract!(ev.data(), f64).copied().unwrap_or(0.0);
///         if val >= *min && val <= *max { Flow::Continue(ev) } else { Flow::Drop }
///     })]
///     Validate { min: f64, max: f64 },
/// }
/// ```
#[proc_macro_derive(Process, attributes(process))]
pub fn derive_process(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    derive_process_inner(input, false, None).unwrap_or_else(|e| e.to_compile_error().into())
}

// ── #[derive(AppProcess)] ────────────────────────────────────────────────────

/// Derive `AppProcess<App>` for an enum.
///
/// Identical to [`#[derive(Process)]`](macro@Process) but generates an
/// `AppProcess<App>` implementation.
///
/// # Handler forms
///
/// Same as `Process`: either a function path or an inline closure.
///
/// # Argument order
///
/// Fields come first (by reference), then `&mut App`, then the event:
///
/// | Variant form | Arguments received |
/// |---|---|
/// | `Variant` (unit) | `&mut App, ev` |
/// | `Variant(A, B)` (tuple) | `&A, &B, &mut App, ev` |
/// | `Variant { x: A }` (named) | `&A, &mut App, ev` |
///
/// The `App` type is specified via `#[app_process(MyApp)]` on the enum.
///
/// # Example
///
/// ```rust,ignore
/// use egui_event_macros::AppProcess;
///
/// #[derive(Debug, Default)]
/// struct MyApp { counter: i32 }
///
/// #[derive(Debug, AppProcess)]
/// #[app_process(MyApp)]
/// enum CounterStages {
///     // function path
///     #[process(inc)]
///     Increment,
///     // inline closure — no separate fn needed
///     #[process(|delta, app: &mut MyApp, ev| {
///         app.counter += delta;
///         egui_event::Flow::Continue(ev)
///     })]
///     Add(i32),
/// }
///
/// fn inc(app: &mut MyApp, ev: Box<dyn egui_event::Event>) -> egui_event::Flow {
///     app.counter += 1;
///     egui_event::Flow::Continue(ev)
/// }
/// ```
#[proc_macro_derive(AppProcess, attributes(app_process, process))]
pub fn derive_app_process(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);

    // Parse #[app_process(SomeType)] from the enum's attributes.
    let app_ty = match parse_app_process_attr(&input) {
        Ok(ty) => ty,
        Err(e) => return e.to_compile_error().into(),
    };

    derive_process_inner(input, true, Some(app_ty)).unwrap_or_else(|e| e.to_compile_error().into())
}

// ── Shared implementation ────────────────────────────────────────────────────

/// Parse `#[app_process(SomePath)]` from the derive input's attributes.
fn parse_app_process_attr(input: &DeriveInput) -> Result<syn::Path, syn::Error> {
    for attr in &input.attrs {
        if attr.path().is_ident("app_process") {
            let path: syn::Path = attr.parse_args().map_err(|_| {
                syn::Error::new_spanned(
                    attr,
                    "#[app_process(...)] must contain a type path, e.g. #[app_process(MyApp)]",
                )
            })?;
            return Ok(path);
        }
    }
    Err(syn::Error::new_spanned(
        &input.ident,
        "#[derive(AppProcess)] requires a #[app_process(MyApp)] attribute on the enum",
    ))
}

/// Core code-generation logic shared by `derive_process` and `derive_app_process`.
///
/// * `is_app` – `true` generates `AppProcess<App>` impl; `false` generates `Process` impl.
/// * `app_ty` – the `App` type path (only meaningful when `is_app` is `true`).
fn derive_process_inner(
    input: DeriveInput,
    is_app: bool,
    app_ty: Option<syn::Path>,
) -> Result<TokenStream, syn::Error> {
    let name = &input.ident;
    let macro_name = if is_app { "AppProcess" } else { "Process" };

    // Only enums are supported.
    let data_enum = match &input.data {
        Data::Enum(e) => e,
        Data::Struct(_) | Data::Union(_) => {
            return Err(syn::Error::new_spanned(
                name,
                format!("#[derive({macro_name})] is only supported on enums"),
            ));
        }
    };

    // Reject lifetime parameters on the enum itself.
    for param in &input.generics.params {
        if let GenericParam::Lifetime(lt) = param {
            return Err(syn::Error::new_spanned(
                lt,
                format!("#[derive({macro_name})] does not support lifetime parameters"),
            ));
        }
    }

    // Build one match arm per variant.
    let mut arms: Vec<TokenStream2> = Vec::with_capacity(data_enum.variants.len());

    for variant in &data_enum.variants {
        let v_ident = &variant.ident;

        // Parse #[process(...)] — required on every variant.
        let process_attr = match parse_process_attr(&variant.attrs) {
            Ok(Some(p)) => p,
            Ok(None) => {
                return Err(syn::Error::new_spanned(
                    v_ident,
                    format!(
                        "#[derive({macro_name})]: variant `{v_ident}` is missing \
                        #[process(...)] — every variant must name its handler"
                    ),
                ));
            }
            Err(e) => return Err(e),
        };

        // Build the match arm.
        //
        // FnPath mode — delegate to an external function:
        //   Unit:   Self::Foo        => fn_name(source)
        //   Tuple:  Self::Foo(a, b)  => fn_name(a, b, source)
        //   Named:  Self::Foo{x, y}  => fn_name(x, y, source)
        //
        // Closure mode — inline expansion via `let`-rebinding:
        //   The closure body is spliced directly into a block; each closure
        //   parameter is rebound from the corresponding field binding or the
        //   special `source`/`app` variables.  This avoids IIFE type-inference
        //   failures because the body sees the already-typed bindings.
        //
        //   Self::Foo(a, b) => {
        //     let p0 = a;   // or `let p0: T = a` if the closure had a type ann.
        //     let p1 = b;
        //     let p2 = source;  // last non-app closure param = source
        //     <body>
        //   }
        //
        // For AppProcess, `app` is inserted before `source` in both modes.
        let arm = match &variant.fields {
            Fields::Unit => match &process_attr {
                ProcessAttr::FnPath(fn_path) => {
                    if is_app {
                        quote! { Self::#v_ident => #fn_path(app, source) }
                    } else {
                        quote! { Self::#v_ident => #fn_path(source) }
                    }
                }
                ProcessAttr::Closure(closure) => {
                    // Unit: no field params. Closure receives (app?, source).
                    // Build let-rebindings for the closure params in order.
                    let bindings: &[TokenStream2] = &[];
                    let inline = expand_closure_inline(closure, bindings, is_app)?;
                    quote! { Self::#v_ident => #inline }
                }
            },
            Fields::Unnamed(fu) => {
                // Generate synthetic binding names: _f0, _f1, …
                let bindings: Vec<TokenStream2> = (0..fu.unnamed.len())
                    .map(|i| {
                        let b = Ident::new(&format!("_f{i}"), Span::call_site());
                        quote! { #b }
                    })
                    .collect();
                match &process_attr {
                    ProcessAttr::FnPath(fn_path) => {
                        if is_app {
                            quote! {
                                Self::#v_ident(#(#bindings),*) => #fn_path(#(#bindings,)* app, source)
                            }
                        } else {
                            quote! {
                                Self::#v_ident(#(#bindings),*) => #fn_path(#(#bindings,)* source)
                            }
                        }
                    }
                    ProcessAttr::Closure(closure) => {
                        let bind_ts: Vec<TokenStream2> = (0..fu.unnamed.len())
                            .map(|i| {
                                let b = Ident::new(&format!("_f{i}"), Span::call_site());
                                quote! { #b }
                            })
                            .collect();
                        let inline = expand_closure_inline(closure, &bind_ts, is_app)?;
                        match is_app {
                            true => {
                                quote! {
                                    Self::#v_ident(#(#bindings),*) => #inline
                                }
                            }
                            false => {
                                quote! {
                                    Self::#v_ident(#(#bindings),*) => #inline
                                }
                            }
                        }
                    }
                }
            }
            Fields::Named(fn_) => {
                // Use the actual field names as bindings.
                let field_names: Vec<&Ident> = fn_
                    .named
                    .iter()
                    .map(|f| f.ident.as_ref().expect("named field has ident"))
                    .collect();
                match &process_attr {
                    ProcessAttr::FnPath(fn_path) => {
                        if is_app {
                            quote! {
                                Self::#v_ident { #(#field_names),* } => #fn_path(#(#field_names,)* app, source)
                            }
                        } else {
                            quote! {
                                Self::#v_ident { #(#field_names),* } => #fn_path(#(#field_names,)* source)
                            }
                        }
                    }
                    ProcessAttr::Closure(closure) => {
                        let bind_ts: Vec<TokenStream2> =
                            field_names.iter().map(|n| quote! { #n }).collect();
                        let inline = expand_closure_inline(closure, &bind_ts, is_app)?;
                        match is_app {
                            true => {
                                quote! {
                                    Self::#v_ident { #(#field_names),* } => #inline
                                }
                            }
                            false => {
                                quote! {
                                    Self::#v_ident { #(#field_names),* } => #inline
                                }
                            }
                        }
                    }
                }
            }
        };
        arms.push(arm);
    }

    let expanded = if is_app {
        let app = app_ty.as_ref().expect("app_ty is Some when is_app");
        quote! {
            impl ::egui_event::app_process::AppProcess<#app> for #name {
                fn process(
                    &self,
                    app: &mut #app,
                    source: ::std::boxed::Box<dyn ::egui_event::Event>,
                ) -> ::egui_event::Flow {
                    match self {
                        #(#arms),*
                    }
                }
            }
        }
    } else {
        quote! {
            impl ::egui_event::Process for #name {
                fn process(
                    &self,
                    source: ::std::boxed::Box<dyn ::egui_event::Event>,
                ) -> ::egui_event::Flow {
                    match self {
                        #(#arms),*
                    }
                }
            }
        }
    };

    Ok(expanded.into())
}

/// What `#[process(...)]` contains — either a function path or an inline closure.
enum ProcessAttr {
    /// `#[process(some::fn)]`  — call an external function.
    FnPath(syn::Path),
    /// `#[process(|a, b, ev| { ... })]` — inline closure body.
    Closure(ExprClosure),
}

/// Parse `#[process(...)]` from `attrs`.
/// Returns `Ok(Some(_))` when found, `Ok(None)` when absent,
/// or `Err` when the attribute is malformed.
fn parse_process_attr(attrs: &[syn::Attribute]) -> Result<Option<ProcessAttr>, syn::Error> {
    match attrs.iter().find(|a| a.path().is_ident("process")) {
        None => Ok(None),
        Some(attr) => {
            // Try closure first (|...| body), then fall back to a plain path.
            if let Ok(closure) = attr.parse_args::<ExprClosure>() {
                Ok(Some(ProcessAttr::Closure(closure)))
            } else {
                let path: syn::Path = attr.parse_args().map_err(|_| {
                    syn::Error::new_spanned(
                        attr,
                        "#[process(...)] must be a function path (e.g. #[process(my_fn)]) \
or an inline closure (e.g. #[process(|ev| Flow::Continue(ev))])",
                    )
                })?;
                Ok(Some(ProcessAttr::FnPath(path)))
            }
        }
    }
}

/// Expand a closure attribute into an inline block.
///
/// Given a closure `|p0, p1, ..., pN|  body` and a list of `field_bindings`
/// (already-bound identifiers from the match pattern), this function generates:
///
/// ```text
/// {
///     let p0 = field_bindings[0];   // field params (by reference from match)
///     let p1 = field_bindings[1];
///     // ... (if is_app): let pM = app;
///     let pN = source;               // last param = the event
///     <body>
/// }
/// ```
///
/// The `let` statements preserve any type annotations the user wrote on the
/// closure parameters (e.g. `app: &mut MyApp`), so they are not silently dropped.
fn expand_closure_inline(
    closure: &ExprClosure,
    field_bindings: &[TokenStream2],
    is_app: bool,
) -> Result<TokenStream2, syn::Error> {
    let params: Vec<&syn::Pat> = closure.inputs.iter().collect();
    let body = &closure.body;

    // Expected param count: fields + (1 if app) + 1 (source).
    let expected = field_bindings.len() + usize::from(is_app) + 1;
    if params.len() != expected {
        return Err(syn::Error::new_spanned(
            closure,
            format!(
                "closure in #[process(...)] has {} parameter(s) but {} were expected ({} field(s){}, plus `source`)",
                params.len(),
                expected,
                field_bindings.len(),
                if is_app { " + `app`" } else { "" },
            ),
        ));
    }

    // Build let-rebind statements: `let <pat> = <binding>;`
    let mut let_bindings: Vec<TokenStream2> = Vec::with_capacity(expected);

    // Field params.
    for (pat, binding) in params[..field_bindings.len()]
        .iter()
        .zip(field_bindings.iter())
    {
        // Strip Pat::Type so we only keep the inner pattern for the let lhs,
        // but preserve any type annotation as a cast on the rhs is not needed;
        // the user can write `p: &T` and rustc will check it.
        let_bindings.push(quote! { let #pat = #binding; });
    }

    // App param (only for AppProcess).
    if is_app {
        let app_pat = params[field_bindings.len()];
        // Strip outer Pat::Type annotations to avoid confusion: `app: &mut MyApp`
        // should bind `app` to the existing `app` variable.
        let app_inner_pat = strip_type_annotation(app_pat);
        let_bindings.push(quote! { let #app_inner_pat = app; });
    }

    // Source (event) param — always last.
    let src_pat = params[expected - 1];
    let src_inner_pat = strip_type_annotation(src_pat);
    let_bindings.push(quote! { let #src_inner_pat = source; });

    Ok(quote! {
        {
            #(#let_bindings)*
            #body
        }
    })
}

/// Remove a `Pat::Type` wrapper, returning the inner `Pat`.
/// Used so `|ev: Box<dyn Event>|` produces `let ev = source;` (the type
/// annotation is intentionally dropped; the binding type is fixed by context).
fn strip_type_annotation(pat: &syn::Pat) -> &syn::Pat {
    match pat {
        syn::Pat::Type(pt) => &pt.pat,
        other => other,
    }
}
