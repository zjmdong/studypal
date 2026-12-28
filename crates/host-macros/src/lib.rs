//! `#[tauri::command]` and `tauri::generate_handler!` for the native host.
use proc_macro::TokenStream;
use quote::{format_ident, quote};
use syn::{
    parse::{Parse, ParseStream},
    parse_macro_input,
    punctuated::Punctuated,
    Attribute, FnArg, ItemFn, Pat, Path, ReturnType, Token, Type,
};

fn type_name(ty: &Type) -> String {
    match ty {
        Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        _ => None,
    }
    .unwrap_or_default()
}

fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in name.chars() {
        if c == '_' {
            upper = true;
        } else if std::mem::take(&mut upper) {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// Keeps the function as it is and adds `__cmd_<name>`, which reads the arguments
/// from JSON by the same names the web frontend uses.
#[proc_macro_attribute]
pub fn command(attr: TokenStream, item: TokenStream) -> TokenStream {
    let snake = attr.to_string().contains("snake_case");
    let func = parse_macro_input!(item as ItemFn);
    let (vis, name) = (&func.vis, &func.sig.ident);
    let wrapper = format_ident!("__cmd_{}", name);
    let args = func.sig.inputs.iter().map(|arg| {
        let FnArg::Typed(arg) = arg else {
            return quote!(compile_error!("commands take no self"));
        };
        let Pat::Ident(pat) = &*arg.pat else {
            return quote!(compile_error!("command arguments need names"));
        };
        let raw = pat.ident.to_string();
        let raw = raw.trim_start_matches("r#").trim_start_matches('_');
        let key = if snake { raw.to_owned() } else { camel(raw) };
        match type_name(&arg.ty).as_str() {
            "AppHandle" => quote!(call.app.clone()),
            "WebviewWindow" => quote!(::tauri::WebviewWindow::new(call.app.clone())),
            "State" => quote!(::tauri::Manager::state(&call.app)),
            "Channel" => quote!(call.channel(#key)?),
            _ => quote!(call.arg(#key)?),
        }
    });
    let run = if func.sig.asyncness.is_some() {
        quote!(#name(#(#args),*).await)
    } else {
        quote!(#name(#(#args),*))
    };
    let fallible = matches!(&func.sig.output, ReturnType::Type(_, ty)
        if matches!(type_name(ty).as_str(), "Result" | "Cmd"));
    let reply = if fallible {
        quote!(match #run { Ok(v) => ::tauri::reply(v), Err(e) => Err(::tauri::reply(e)?) })
    } else {
        quote!(::tauri::reply(#run))
    };
    quote! {
        #func
        #[doc(hidden)]
        #vis fn #wrapper(call: ::tauri::Call) -> ::tauri::Pending {
            Box::pin(async move { #reply })
        }
    }
    .into()
}

struct Entry(Vec<Attribute>, Path);
impl Parse for Entry {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        Ok(Self(input.call(Attribute::parse_outer)?, input.parse()?))
    }
}
struct Entries(Punctuated<Entry, Token![,]>);
impl Parse for Entries {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        Punctuated::parse_terminated(input).map(Self)
    }
}

#[proc_macro]
pub fn generate_handler(input: TokenStream) -> TokenStream {
    let entries = parse_macro_input!(input as Entries).0;
    let arms = entries.iter().map(|Entry(attrs, path)| {
        let mut wrapper = path.clone();
        let last = wrapper.segments.last_mut().unwrap();
        let name = last.ident.to_string();
        last.ident = format_ident!("__cmd_{}", name);
        quote!(#(#attrs)* #name => Some(#wrapper(call)))
    });
    quote!(|name: &str, call: ::tauri::Call| -> Option<::tauri::Pending> {
        match name { #(#arms,)* _ => None }
    })
    .into()
}
