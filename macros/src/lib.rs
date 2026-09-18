use proc_macro::TokenStream;
use proc_macro2::Span;
use quote::{ToTokens, quote};
use syn::{Ident, ImplItem, ItemImpl, LitStr, parse_macro_input};

#[proc_macro_attribute]
pub fn native_module(
    attr: TokenStream,
    input: TokenStream,
) -> TokenStream {

    let mut input = parse_macro_input!(input as ItemImpl);
    let self_ty = &input.self_ty;
    let ty = self_ty.to_token_stream().to_string();
    let mod_name ;
    if !attr.is_empty() {
        mod_name = parse_macro_input!(attr as Ident).to_string();
    } else {
        mod_name = ty.to_lowercase();
    }

    let mut entries = Vec::new();
    for item in &mut input.items {
        let ImplItem::Fn(method) = item else {
            continue;
        };


        method.attrs.retain(|attr| {
            if !attr.path().is_ident("native") {
                return true;
            }

            let method_name = &method.sig.ident;

            let name = match attr.parse_args::<LitStr>() {
                Ok(name) => name,
                Err(_) => LitStr::new(
                    &method_name.to_string(),
                    method_name.span(),
                ),
            };

            entries.push(quote! {
                (
                    #name,
                    #self_ty::#method_name as ExFunction,
                )
            });

            false
        });

    }

    // let module_name = format!("{}_MODULE", ty.to_uppercase());
    let table_name = format!("{}_FUNCTIONS", mod_name.to_uppercase());
    let table_ident = Ident::new(&table_name, Span::call_site());
    let expanded = quote! {
        #input
        
        pub static #table_ident: LazyLock<HashMap<&'static str, ExFunction>> = LazyLock::new(|| {
            HashMap::from([
                #(#entries),*
            ])
        });

        pub fn register(registry: &mut HashMap<&'static str, ExModule>) {
            registry.insert(#mod_name, ExModule{interpreter: &NATIVE_MODULE_INTERPRETER, func_table: &#table_ident});
        }
    };

    expanded.into()
}