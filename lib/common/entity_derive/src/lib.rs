use proc_macro::TokenStream;
use quote::quote;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Data, DeriveInput, Fields, Ident, LitStr, Token, parse_macro_input};

#[proc_macro_attribute]
pub fn immutable(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let input = parse_macro_input!(item as DeriveInput);
    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

    let fields = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(fields) => &fields.named,
            _ => {
                return syn::Error::new_spanned(name, "只支持具名字段的结构体")
                    .to_compile_error()
                    .into();
            }
        },
        _ => {
            return syn::Error::new_spanned(name, "只支持结构体")
                .to_compile_error()
                .into();
        }
    };

    let field_defs = fields
        .iter()
        .filter_map(|field| {
            let field_name = field.ident.as_ref()?;
            let field_ty = &field.ty;
            Some((field_name, field_ty))
        })
        .collect::<Vec<_>>();

    let constructor_args = field_defs.iter().map(|(field_name, field_ty)| {
        quote! { #field_name: #field_ty }
    });

    let constructor_fields = field_defs.iter().map(|(field_name, _)| {
        quote! { #field_name }
    });

    let getters = field_defs.iter().map(|(field_name, field_ty)| {
        quote! {
            #[inline]
            pub const fn #field_name(&self) -> &#field_ty {
                &self.#field_name
            }
        }
    });

    let expanded = quote! {
        #input

        impl #impl_generics #name #ty_generics #where_clause {
            #[inline]
            pub fn new(#(#constructor_args),*) -> Self {
                Self { #(#constructor_fields),* }
            }

            #(#getters)*
        }
    };

    expanded.into()
}

/// 标识实体上的业务函数，不改变函数签名或运行时行为。
///
/// 允许的 kind:
/// - `business_query`: 不改变实体状态的业务查询
/// - `behavior`: 表达实体生命周期或业务状态变化的行为
#[proc_macro_attribute]
pub fn function(attr: TokenStream, item: TokenStream) -> TokenStream {
    if let Err(error) = validate_single_kind(
        attr,
        &["business_query", "behavior"],
        "function kind can only be specified once",
        "function only supports `kind = \"business_query\"` or `kind = \"behavior\"`",
        "function kind must be `business_query` or `behavior`",
        "function requires `kind = \"business_query\"` or `kind = \"behavior\"`",
    ) {
        return error;
    }

    item
}

/// 标识实体的业务对象类型，不改变结构体或运行时行为。
#[allow(non_snake_case)]
#[proc_macro_attribute]
pub fn ObjectType(attr: TokenStream, item: TokenStream) -> TokenStream {
    if let Err(error) = validate_object_type(attr) {
        return error;
    }

    item
}

/// 标识 use case hook 的业务动作阶段，不改变方法签名或运行时行为。
///
/// 允许的 kind:
/// - `pre_check_command`: 只检查 Internet-local 事实
/// - `validate_against_given_state`: 校验已加载状态上的业务不变量
/// - `compute_after_changes_unchecked`: 计算 use case 的 after truth
#[proc_macro_attribute]
pub fn action_type(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand_action_type(attr, item)
}

/// `action_type` 的兼容别名，用于需要字面 `#[ActionType(...)]` 的标注场景。
#[allow(non_snake_case)]
#[proc_macro_attribute]
pub fn ActionType(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand_action_type(attr, item)
}

fn expand_action_type(attr: TokenStream, item: TokenStream) -> TokenStream {
    if let Err(error) = validate_single_kind(
        attr,
        &[
            "pre_check_command",
            "validate_against_given_state",
            "compute_after_changes_unchecked",
        ],
        "action_type kind can only be specified once",
        "action_type only supports use case V2 hook kinds",
        "action_type kind must be `pre_check_command`, `validate_against_given_state`, or `compute_after_changes_unchecked`",
        "action_type requires `kind = \"pre_check_command\"`, `kind = \"validate_against_given_state\"`, or `kind = \"compute_after_changes_unchecked\"`",
    ) {
        return error;
    }

    item
}

fn validate_object_type(attr: TokenStream) -> Result<(), TokenStream> {
    let mut seen_four_color = false;
    let mut seen_aggregate_role = false;

    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("four_color") {
            if seen_four_color {
                return Err(meta.error("ObjectType four_color can only be specified once"));
            }
            seen_four_color = true;

            let value = meta.value()?;
            let four_color: LitStr = value.parse()?;
            if four_color.value() == "party_place_thing" {
                Ok(())
            } else {
                Err(meta.error("ObjectType four_color must be `party_place_thing`"))
            }
        } else if meta.path.is_ident("aggregate_role") {
            if seen_aggregate_role {
                return Err(meta.error("ObjectType aggregate_role can only be specified once"));
            }
            seen_aggregate_role = true;

            let value = meta.value()?;
            let aggregate_role: LitStr = value.parse()?;
            if aggregate_role.value() == "aggregate_root" {
                Ok(())
            } else {
                Err(meta.error("ObjectType aggregate_role must be `aggregate_root`"))
            }
        } else {
            Err(meta.error(
                "ObjectType only supports `four_color = \"party_place_thing\"` and `aggregate_role = \"aggregate_root\"`",
            ))
        }
    });

    if let Err(error) = parser.parse(attr) {
        return Err(error.to_compile_error().into());
    }
    if !seen_four_color {
        return Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            "ObjectType requires `four_color = \"party_place_thing\"`",
        )
        .to_compile_error()
        .into());
    }
    if !seen_aggregate_role {
        return Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            "ObjectType requires `aggregate_role = \"aggregate_root\"`",
        )
        .to_compile_error()
        .into());
    }

    Ok(())
}

fn validate_single_kind(
    attr: TokenStream,
    allowed_kinds: &'static [&'static str],
    duplicate_kind_message: &'static str,
    unsupported_key_message: &'static str,
    unsupported_kind_message: &'static str,
    missing_kind_message: &'static str,
) -> Result<(), TokenStream> {
    let mut seen_kind = false;
    let parser = syn::meta::parser(|meta| {
        if !meta.path.is_ident("kind") {
            return Err(meta.error(unsupported_key_message));
        }

        if seen_kind {
            return Err(meta.error(duplicate_kind_message));
        }
        seen_kind = true;

        let value = meta.value()?;
        let kind: LitStr = value.parse()?;
        if allowed_kinds.contains(&kind.value().as_str()) {
            Ok(())
        } else {
            Err(meta.error(unsupported_kind_message))
        }
    });

    if let Err(error) = parser.parse(attr) {
        return Err(error.to_compile_error().into());
    }
    if !seen_kind {
        return Err(
            syn::Error::new(proc_macro2::Span::call_site(), missing_kind_message)
                .to_compile_error()
                .into(),
        );
    }

    Ok(())
}

/// 实现 EntityEventV7。每个字段须声明稳定的 id 和 codec，或显式 skip。
#[proc_macro_derive(Entity, attributes(v7))]
pub fn derive_entity(input: TokenStream) -> TokenStream {
    expand_entity(parse_macro_input!(input as DeriveInput))
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn expand_entity(input: DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let Data::Struct(syn::DataStruct {
        fields: Fields::Named(fields),
        ..
    }) = input.data
    else {
        return Err(syn::Error::new_spanned(
            input.ident,
            "Entity requires named fields",
        ));
    };
    let mut runtime: syn::Path = syn::parse_quote!(::entity);
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("v7")) {
        attr.parse_nested_meta(|meta| {
            if !meta.path.is_ident("crate_path") {
                return Err(meta.error("expected crate_path"));
            }
            runtime = meta.value()?.parse()?;
            Ok(())
        })?;
    }
    // 按稳定 ID 排序，调整结构体字段顺序不改变事件布局。
    let mut writes = std::collections::BTreeMap::new();
    for field in fields.named {
        let attrs: Vec<_> = field
            .attrs
            .iter()
            .filter(|a| a.path().is_ident("v7"))
            .collect();
        if attrs.is_empty() {
            return Err(syn::Error::new_spanned(
                &field.ident,
                "missing #[v7(id = ..., codec = ...)] or #[v7(skip)]",
            ));
        }
        for attr in &attrs {
            if attr.parse_args::<Ident>().is_ok_and(|i| i == "skip") {
                if attrs.len() != 1 {
                    return Err(syn::Error::new_spanned(attr, "skip must be used alone"));
                }
                continue;
            }
            let (id, write) = field_writer(attr, &field.ident)?;
            if writes.insert(id, write).is_some() {
                return Err(syn::Error::new_spanned(attr, "duplicate V7 field id"));
            }
        }
    }
    // ID 是互不重复的非零 u16，声明数量必定能用 u16 表示。
    let count = writes.len() as u16;
    let writes = writes.into_values();
    let name = input.ident;
    let (imp, ty, bounds) = input.generics.split_for_impl();
    Ok(quote! {
        impl #imp #runtime::EntityEventV7 for #name #ty #bounds {
            const FIELD_COUNT: u16 = #count;

            fn write_fields(&self, before: ::core::option::Option<&Self>,
                event: &mut #runtime::ReplayableDomainEventV7<&#runtime::Bump>
            ) -> ::core::result::Result<(), #runtime::ReplayErrorV7> {
                #(#writes)*
                Ok(())
            }
        }
    })
}

fn field_writer(
    attr: &syn::Attribute,
    field: &Option<Ident>,
) -> syn::Result<(u16, proc_macro2::TokenStream)> {
    let mut id = None;
    let mut codec: Option<LitStr> = None;
    let mut encode: Option<syn::Path> = None;
    let mut getter: Option<Ident> = None;
    let mut path = Punctuated::<Ident, Token![.]>::new();
    let mut optional = false;
    attr.parse_nested_meta(|meta| {
        if meta.path.is_ident("id") && id.is_none() {
            id = Some(
                meta.value()?
                    .parse::<syn::LitInt>()?
                    .base10_parse::<u16>()?,
            );
        } else if meta.path.is_ident("codec") && codec.is_none() {
            codec = Some(meta.value()?.parse()?);
        } else if meta.path.is_ident("encode") && encode.is_none() {
            encode = Some(meta.value()?.parse()?);
        } else if meta.path.is_ident("getter") && getter.is_none() {
            getter = Some(meta.value()?.parse()?);
        } else if meta.path.is_ident("path") && path.is_empty() {
            let value: LitStr = meta.value()?.parse()?;
            path = value.parse_with(Punctuated::<Ident, Token![.]>::parse_separated_nonempty)?;
        } else if meta.path.is_ident("optional") && !optional {
            optional = true;
        } else {
            return Err(meta.error("unknown or repeated V7 field option"));
        }
        Ok(())
    })?;
    let id = id.ok_or_else(|| syn::Error::new_spanned(attr, "missing V7 field id"))?;
    if id == 0 {
        return Err(syn::Error::new_spanned(attr, "V7 field id must be nonzero"));
    }
    let codec = codec.ok_or_else(|| syn::Error::new_spanned(attr, "missing V7 codec"))?;
    let kind = codec.value();
    let method = match kind.as_str() {
        "u32" => quote!(add_u32),
        "u64" => quote!(add_u64),
        "u128" => quote!(add_u128),
        "i32" => quote!(add_i32),
        "i64" => quote!(add_i64),
        "i128" => quote!(add_i128),
        "bool" => quote!(add_bool),
        "str" => quote!(add_str),
        "bytes" => quote!(add_bytes),
        "enum_u32" if encode.is_none() => quote!(add_u32),
        _ => {
            return Err(syn::Error::new_spanned(
                codec,
                "unsupported V7 codec or encoder",
            ));
        }
    };
    let getter = getter.map(|g| quote!(.#g()));
    let path = path.iter();
    let access = quote!(#field #(.#path)* #getter);
    let convert = |value: proc_macro2::TokenStream| {
        if let Some(func) = &encode {
            quote!(#func(#value))
        } else {
            match kind.as_str() {
                "str" | "bytes" => quote!(::core::convert::AsRef::as_ref(#value)),
                "enum_u32" => quote!(*#value as u32),
                _ => quote!(*#value),
            }
        }
    };
    let value = |root: proc_macro2::TokenStream| {
        if optional {
            let encoded = convert(quote!(v));
            quote!(#root.#access.as_ref().map(|v| #encoded))
        } else {
            let encoded =
                if getter.is_some() && matches!(kind.as_str(), "str" | "bytes") && encode.is_none()
                {
                    quote!(#root.#access)
                } else {
                    convert(quote!(&#root.#access))
                };
            quote!(Some(#encoded))
        }
    };
    let old = value(quote!(old));
    let new = value(quote!(self));
    Ok((
        id,
        quote! {
            if before.is_none_or(|old|old.#access != self.#access) {
                event.#method(#id, before.and_then(|old| #old), #new)?;
            }
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_declarations_fail_during_expansion() -> syn::Result<()> {
        for (fields, message) in [
            ("a:u32", "missing #[v7"),
            (r#"#[v7(codec="u32")] a:u32"#, "missing V7 field id"),
            (r#"#[v7(id=0,codec="u32")] a:u32"#, "nonzero"),
            (r#"#[v7(id=1)] a:u32"#, "missing V7 codec"),
            (r#"#[v7(id=1,codec="f32")] a:f32"#, "unsupported V7 codec"),
            (
                r#"#[v7(id=1,codec="u32")] a:u32, #[v7(id=1,codec="bool")] b:bool"#,
                "duplicate V7 field id",
            ),
            (r#"#[v7(id=1,id=2,codec="u32")] a:u32"#, "repeated"),
            (
                r#"#[v7(skip)] #[v7(id=1,codec="u32")] a:u32"#,
                "skip must be used alone",
            ),
        ] {
            let fields = syn::parse_str::<proc_macro2::TokenStream>(fields)?;
            let input = syn::parse_quote!(struct Sample { #fields });
            assert!(
                expand_entity(input).is_err_and(|e| e.to_string().contains(message)),
                "{fields}"
            );
        }
        Ok(())
    }
}
