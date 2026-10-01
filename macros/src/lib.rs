use proc_macro::{TokenStream};
use proc_macro2::Span;
use quote::{ToTokens, quote};
use syn::{Error, Ident, ImplItem, ItemImpl, LitStr, parse::{Parse, ParseStream, Result}, parse_macro_input};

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

#[proc_macro_attribute]
pub fn ys_type(
    attr: TokenStream,
    input: TokenStream,
) -> TokenStream {

    let mut input_tok = parse_macro_input!(input as ItemImpl);
    let self_ty = &input_tok.self_ty;
    let ty = self_ty.to_token_stream().to_string();
    if attr.is_empty() {
        return Error::new_spanned(
            &ty,
            "Value type not provided",
        )
        .to_compile_error()
        .into();
    }

    struct AttrArgs {
        tp: Ident,
        name: LitStr,
    }

    impl Parse for AttrArgs {
        fn parse(input: ParseStream) -> Result<Self> {
            let tp: Ident = input.parse()?;
            input.parse::<syn::Token![,]>()?;
            let name: LitStr = input.parse()?;

            Ok(Self { tp, name })
        }
    }

    let args = syn::parse_macro_input!(attr as AttrArgs);

    let vt = args.tp;
    let tn = args.name;

    // let value_type = parse_macro_input!(attr as Ident);

    let mut entries = Vec::new();
    for item in &mut input_tok.items {
        let ImplItem::Fn(method) = item else {
            continue;
        };


        method.attrs.retain(|attr| {
            if !attr.path().is_ident("method") {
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
                    #self_ty::#method_name as fn(Value, &[Value]) -> FuncCallResult,
                )
            });

            false
        });

    }

    let tp_obj = format!("{}_TYPE", ty.to_uppercase());
    let tp_obj_id = Ident::new(&tp_obj, Span::call_site());
    let tp = Ident::new(&ty, Span::call_site());

    let expanded = quote! {
        pub struct #tp {}

        #input_tok
        
        pub static #tp_obj_id: LazyLock<&'static YsObjectType<#vt>> = LazyLock::new(|| {
            let mut t = YsObjectType::<#vt>::new(#tn);
            // let m: HashMap<&'static str, fn(Value, &[Value]) -> FuncCallResult> = HashMap::from([
            //     #(#entries),*
            // ]);
            t.methods.extend(HashMap::from([
                #(#entries),*
            ]));
            Box::leak(t)
        });

        // pub fn register(registry: &mut HashMap<&'static str, ExModule>) {
        //     registry.insert(#tp_name, ExModule{interpreter: &NATIVE_MODULE_INTERPRETER, func_table: &#table_ident});
        // }
    };

    expanded.into()
}