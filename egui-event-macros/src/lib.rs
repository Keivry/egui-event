use {
    proc_macro::TokenStream,
    quote::quote,
    syn::{parse_macro_input, Data, DeriveInput, GenericParam},
};

/// Derive the `egui_event::Event` marker trait for a struct or enum.
///
/// # Generics
///
/// Type parameters are supported. For each type parameter `T`, the macro adds
/// `T: Send + Sync + 'static` bounds so the impl satisfies all trait
/// requirements automatically.
///
/// Lifetime parameters are **not** supported and produce a compile-time error.
///
/// # Examples
///
/// ```rust,ignore
/// use egui_event_macros::Event;
///
/// #[derive(Event)]
/// struct Login {
///     username: String,
/// }
///
/// #[derive(Event)]
/// enum UiAction {
///     ButtonClicked(String),
///     SliderMoved(f32),
/// }
///
/// // Generic structs are supported:
/// #[derive(Event)]
/// struct Wrapper<T: Send + Sync + 'static> {
///     inner: T,
/// }
/// ```
#[proc_macro_derive(Event)]
pub fn derive_event(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let name = &input.ident;

    // Reject lifetime parameters.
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

    // Reject unions.
    if matches!(&input.data, Data::Union(_)) {
        return syn::Error::new_spanned(
            name,
            "#[derive(Event)] is only supported on structs and enums, not unions",
        )
        .to_compile_error()
        .into();
    }

    // Clone generics and add Send + Sync + 'static bounds to type params.
    let mut augmented_generics = input.generics.clone();
    for param in &mut augmented_generics.params {
        if let GenericParam::Type(tp) = param {
            tp.bounds.push(syn::parse_quote!(Send));
            tp.bounds.push(syn::parse_quote!(Sync));
            tp.bounds.push(syn::parse_quote!('static));
        }
    }

    let (impl_generics, ty_generics, where_clause) = augmented_generics.split_for_impl();

    let expanded = quote! {
        impl #impl_generics ::egui_event::Event for #name #ty_generics #where_clause {}
    };

    expanded.into()
}
