//! `rest-json` — container-level serde policy attribute `#[rest_json]` for the
//! CPM REST/JSON wire format (`REST_NetAPI_Common` XML-to-JSON rules: camelCase
//! element names, acronyms kept in full caps like `resourceURL`).
//!
//! The macro does not re-implement serde: it **lowers to plain `#[serde(...)]`
//! attributes** (dtolnay's recommended pattern for custom rename rules,
//! serde-rs/serde#2153) and lets `#[derive(Serialize, Deserialize)]` do the
//! real work. Place it **above** `#[derive(...)]` — attribute macros expand
//! outside-in, and a misplaced `#[rest_json]` is a compile error, not a silent
//! no-op.
//!
//! ```ignore
//! #[rest_json]                                        // rename_all = "camelCase", skip_none
//! #[rest_json(default)]                               // other args -> container #[serde(default)]
//! #[rest_json(acronyms("URL"))]                       // resource_url -> resourceURL
//! #[rest_json(rename(disposition_type = "type"))]     // per-member wire override
//! #[rest_json(rename_all = "snake_case", skip_none = false)]
//! #[rest_json(de_with("Option<u64>" => "super::de_u64_or_str", "!Vec<u8>"))]
//!                                                     // typed field rules (see Semantics)
//! #[derive(Debug, Serialize, Deserialize)]
//! pub struct Foo { pub resource_url: Option<String>, ... }
//! ```
//!
//! Semantics:
//! - container: emits one `#[serde(rename_all = "...", <forwarded args>)]`,
//!   skipping keys already present in a manual `#[serde(...)]` on the item;
//! - members: emits `#[serde(rename = "...")]` only where the policy differs
//!   from what the container rule alone would produce (acronym words, or an
//!   explicit `rename(...)` entry) — a manual field-level `rename` always wins
//!   and is left untouched;
//! - fields: with `skip_none` (default), every `Option<...>` field without its
//!   own `skip_serializing_if` and without `flatten` gets
//!   `skip_serializing_if = "Option::is_none"`;
//! - fields: with `de_with("pattern" => "path", ...)`, a field whose type
//!   matches a pattern gets `#[serde(deserialize_with = "path")]`, plus
//!   `#[serde(default)]` when the container has no container-level `default`:
//!   a custom `deserialize_with` suppresses serde's implicit `Option`
//!   missing-key handling, so without the emitted `default` a missing key
//!   would be a hard error. Patterns match the whitespace-free type shape
//!   (last path segment + generic arguments, looked through macro groups and
//!   references); a pattern ending in `<` is a prefix match, any other pattern
//!   must equal the type exactly, matching looks through generic arguments,
//!   the shallowest then longest match wins, and two equally specific rules
//!   are a compile error. A `"!pattern"` entry excludes that type from every
//!   rule. A manual `deserialize_with` keeps the field hand-managed (nothing
//!   is emitted for it), a manual `default` suppresses only the emitted
//!   `default`, a manual `skip_serializing_if` blocks nothing, and `flatten`
//!   fields never receive `de_with` attributes. Nothing de_with-related is
//!   emitted on items that do not derive `Deserialize`.
//!
//! A fully custom `fn(&str) -> String` rename cannot be evaluated at macro
//! expansion time (same limitation as serde-rs/serde#2852): use the acronym
//! dictionary plus the declarative `rename(...)` map, or keep a manual
//! `#[serde(rename = "...")]` on the single member that needs it.

#![forbid(unsafe_code)]

use proc_macro::TokenStream;
use quote::{ToTokens, quote};
use syn::{
    Attribute, GenericArgument, Ident, Item, LitStr, PathArguments, Type, parse_macro_input,
};

mod case;
mod policy;

use case::{IdentKind, RenameRule};
use policy::{Policy, TypeShape, strip_ws};

// ==== Proc-macro entry point ====

#[proc_macro_attribute]
pub fn rest_json(attr: TokenStream, item: TokenStream) -> TokenStream {
    let policy = match Policy::parse(attr) {
        Ok(policy) => policy,
        Err(err) => return err.to_compile_error().into(),
    };
    let item = parse_macro_input!(item as Item);
    match expand(policy, item) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

// ==== Expansion ====

fn expand(policy: Policy, mut item: Item) -> syn::Result<proc_macro2::TokenStream> {
    let mode = check_placement(&item)?;
    match &mut item {
        Item::Struct(item_struct) => {
            push_container_attr(&policy, &mut item_struct.attrs);
            let cx = container_cx(&policy, &item_struct.attrs, mode);
            for field in item_struct.fields.iter_mut() {
                process_member(
                    &policy,
                    &cx,
                    &mut field.attrs,
                    field.ident.as_ref(),
                    Some(&field.ty),
                    IdentKind::Field,
                )?;
            }
        }
        Item::Enum(item_enum) => {
            push_container_attr(&policy, &mut item_enum.attrs);
            let cx = container_cx(&policy, &item_enum.attrs, mode);
            for variant in item_enum.variants.iter_mut() {
                process_member(
                    &policy,
                    &cx,
                    &mut variant.attrs,
                    Some(&variant.ident),
                    None,
                    IdentKind::Variant,
                )?;
                for field in variant.fields.iter_mut() {
                    process_member(
                        &policy,
                        &cx,
                        &mut field.attrs,
                        field.ident.as_ref(),
                        Some(&field.ty),
                        IdentKind::Field,
                    )?;
                }
            }
        }
        other => {
            return Err(syn::Error::new_spanned(
                other,
                "rest_json: only applies to structs and enums",
            ));
        }
    }
    Ok(quote!(#item))
}

/// `#[rest_json]` must sit above `#[derive(...)]`: attribute macros expand
/// outside-in, so the derive is still visible here; below the derive it would
/// have run already and the emitted `#[serde(...)]` attributes would be ignored.
///
/// Returns the derives the item carries ([`DeriveMode`]): the `de_with`
/// emission is mode-aware, a Serialize-only item receives nothing.
fn check_placement(item: &Item) -> syn::Result<DeriveMode> {
    let attrs = match item {
        Item::Struct(s) => &s.attrs,
        Item::Enum(e) => &e.attrs,
        other => {
            return Err(syn::Error::new_spanned(
                other,
                "rest_json: only applies to structs and enums",
            ));
        }
    };
    let mut derives_serialize = false;
    let mut derives_deserialize = false;
    for attr in attrs
        .iter()
        .filter(|a: &&Attribute| a.path().is_ident("derive"))
    {
        let _ = attr.parse_nested_meta(|meta: syn::meta::ParseNestedMeta| {
            if let Some(last) = meta.path.segments.last() {
                if last.ident == "Serialize" {
                    derives_serialize = true;
                }
                if last.ident == "Deserialize" {
                    derives_deserialize = true;
                }
            }
            Ok(())
        });
    }
    if derives_serialize || derives_deserialize {
        Ok(if derives_deserialize {
            DeriveMode::Deserialize
        } else {
            DeriveMode::SerializeOnly
        })
    } else {
        Err(syn::Error::new_spanned(
            item,
            "rest_json: place #[rest_json(...)] above #[derive(... Serialize, Deserialize ...)]",
        ))
    }
}

// ==== Container-level #[serde(...)] emission ====

/// Which serde derives the item carries. `de_with` is mode-aware: it emits
/// only on items that derive `Deserialize`; a Serialize-only item receives
/// nothing de_with-related (`skip_none` still applies on the serialize side).
/// Named enum rather than a `bool` parameter: `f(x, true)` reads as nothing
/// at the call site.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DeriveMode {
    SerializeOnly,
    Deserialize,
}

/// Container-level facts the member emission needs, computed once per item
/// after `push_container_attr` has run.
struct ContainerCx {
    /// The derives the item carries: `de_with` emits nothing on a
    /// Serialize-only item.
    mode: DeriveMode,
    /// Whether the container already has a `default` (forwarded through
    /// `#[rest_json(default)]` or present in a manual container `#[serde(...)]`):
    /// the policy then emits no field-level `default`.
    has_default: bool,
}

fn container_cx(policy: &Policy, attrs: &[Attribute], mode: DeriveMode) -> ContainerCx {
    let (keys, _) = container_serde_keys(attrs);
    let forwarded_default = policy
        .forwarded
        .iter()
        .any(|tokens: &proc_macro2::TokenStream| {
            syn::parse2::<syn::Meta>(tokens.clone())
                .ok()
                .and_then(|meta: syn::Meta| {
                    meta.path().get_ident().map(|i: &syn::Ident| i.to_string())
                })
                .as_deref()
                == Some("default")
        });
    ContainerCx {
        mode,
        // `push_container_attr` runs first, so a forwarded `default` is already
        // visible in `attrs`; the forwarded check also covers the case where a
        // manual container attribute already carried the key.
        has_default: keys.iter().any(|k: &String| k == "default") || forwarded_default,
    }
}

/// Idents of the top-level keys of every existing container-level `#[serde(...)]`,
/// plus whether a `rename_all` is already present (serde rejects duplicates).
fn container_serde_keys(attrs: &[Attribute]) -> (Vec<String>, bool) {
    let mut keys = Vec::new();
    let mut has_rename_all = false;
    for attr in attrs
        .iter()
        .filter(|a: &&Attribute| a.path().is_ident("serde"))
    {
        let _ = attr.parse_nested_meta(|meta: syn::meta::ParseNestedMeta| {
            if let Some(ident) = meta.path.get_ident() {
                if ident == "rename_all" {
                    has_rename_all = true;
                }
                keys.push(ident.to_string());
            }
            Ok(())
        });
    }
    (keys, has_rename_all)
}

/// Builds the single container-level `#[serde(...)]` attribute to add and pushes
/// it, unless the policy adds nothing beyond what manual attributes already say.
fn push_container_attr(policy: &Policy, attrs: &mut Vec<Attribute>) {
    let (keys, has_rename_all) = container_serde_keys(attrs);
    let mut parts: Vec<proc_macro2::TokenStream> = Vec::new();
    if let Some(rule) = policy.rename_all {
        if !has_rename_all {
            let lit = LitStr::new(rule_name(rule), proc_macro2::Span::call_site());
            parts.push(quote!(rename_all = #lit));
        }
    }
    for forwarded in &policy.forwarded {
        // Re-parse the forwarded meta to read its top-level key.
        let Ok(meta) = syn::parse2::<syn::Meta>(forwarded.clone()) else {
            continue;
        };
        let key = meta.path().get_ident().map(|i: &syn::Ident| i.to_string());
        if key
            .as_deref()
            .is_none_or(|k: &str| !keys.contains(&k.to_string()))
        {
            parts.push(forwarded.clone());
        }
    }
    if !parts.is_empty() {
        attrs.push(syn::parse_quote!(#[serde(#(#parts),*)]));
    }
}

fn rule_name(rule: RenameRule) -> &'static str {
    match rule {
        RenameRule::Lowercase => "lowercase",
        RenameRule::Uppercase => "UPPERCASE",
        RenameRule::PascalCase => "PascalCase",
        RenameRule::CamelCase => "camelCase",
        RenameRule::SnakeCase => "snake_case",
        RenameRule::ScreamingSnakeCase => "SCREAMING_SNAKE_CASE",
        RenameRule::KebabCase => "kebab-case",
        RenameRule::ScreamingKebabCase => "SCREAMING-KEBAB-CASE",
    }
}

// ==== Member-level attribute emission ====

/// Adds the policy's `rename` / `skip_serializing_if` / `de_with` attributes to
/// one member (struct field or enum variant), leaving manual `#[serde(...)]`
/// untouched: a manual attribute only suppresses the emission for its own key.
fn process_member(
    policy: &Policy,
    cx: &ContainerCx,
    attrs: &mut Vec<Attribute>,
    ident: Option<&Ident>,
    ty: Option<&Type>,
    kind: IdentKind,
) -> syn::Result<()> {
    let flags = member_serde_flags(attrs);
    if let Some(ident) = ident {
        let raw = ident.to_string();
        let id = raw.strip_prefix("r#").unwrap_or(&raw).to_string();
        if !flags.has_rename {
            if let Some(wire) = policy.renames.get(&id) {
                let lit = LitStr::new(wire, ident.span());
                attrs.push(syn::parse_quote!(#[serde(rename = #lit)]));
            } else if let Some(rule) = policy.rename_all {
                let plain = rule.apply_plain(&id, kind);
                let acronym = rule.apply_acronyms(&id, kind, &policy.acronyms);
                if acronym != plain {
                    let lit = LitStr::new(&acronym, ident.span());
                    attrs.push(syn::parse_quote!(#[serde(rename = #lit)]));
                }
            }
        }
    }
    if policy.skip_none
        && kind == IdentKind::Field
        && !flags.has_skip_serializing_if
        && !flags.has_flatten
        && ty.is_some_and(is_option)
    {
        attrs.push(syn::parse_quote!(#[serde(skip_serializing_if = "Option::is_none")]));
    }
    // de_with: only on plain fields of Deserialize-deriving items, never on
    // `flatten` fields, and never over a manual `deserialize_with` (a
    // hand-managed field keeps its exact current behavior).
    if kind == IdentKind::Field
        && cx.mode == DeriveMode::Deserialize
        && !flags.has_flatten
        && !flags.has_deserialize_with
    {
        if let Some(ty) = ty {
            if let Some(path) = policy.resolve_de_with(&shape_of(ty))? {
                let span = ident
                    .map(|i: &Ident| i.span())
                    .unwrap_or_else(proc_macro2::Span::call_site);
                let lit = LitStr::new(&path, span);
                attrs.push(syn::parse_quote!(#[serde(deserialize_with = #lit)]));
                // A custom deserialize_with suppresses serde's implicit Option
                // missing-key handling, so the default is emitted with it
                // unless the container or the field already has one.
                if !cx.has_default && !flags.has_default {
                    attrs.push(syn::parse_quote!(#[serde(default)]));
                }
            }
        }
    }
    Ok(())
}

/// Existing `#[serde(...)]` keys of one member, detected key by key so that a
/// manual attribute only suppresses the policy emission for the same key.
#[derive(Default)]
struct MemberSerdeFlags {
    has_rename: bool,
    has_skip_serializing_if: bool,
    has_flatten: bool,
    has_default: bool,
    has_deserialize_with: bool,
}

/// Reads the member's existing `#[serde(...)]` attributes into
/// [`MemberSerdeFlags`].
fn member_serde_flags(attrs: &[Attribute]) -> MemberSerdeFlags {
    let mut flags = MemberSerdeFlags::default();
    for attr in attrs
        .iter()
        .filter(|a: &&Attribute| a.path().is_ident("serde"))
    {
        let _ = attr.parse_nested_meta(|meta: syn::meta::ParseNestedMeta| {
            if let Some(ident) = meta.path.get_ident() {
                match ident.to_string().as_str() {
                    "rename" => flags.has_rename = true,
                    "skip_serializing_if" => flags.has_skip_serializing_if = true,
                    "flatten" => flags.has_flatten = true,
                    "default" => flags.has_default = true,
                    "deserialize_with" => flags.has_deserialize_with = true,
                    _ => {}
                }
            }
            Ok(())
        });
    }
    flags
}

/// Structural, whitespace-free shape of a field type for `de_with` matching:
/// the last path segment plus its generic arguments, looked through invisible
/// `macro_rules!` groups (`Type::Group`) and references. Module prefixes are
/// dropped (`std::vec::Vec<T>` shapes as `Vec<T>`); non-path types (tuples,
/// arrays, ...) fall back to their token stream with all whitespace stripped.
fn shape_of(ty: &Type) -> TypeShape {
    match ty {
        // A field emitted by a `macro_rules!` expansion carries its type inside
        // an invisible (None-delimited) group, which syn parses as `Type::Group`.
        Type::Group(group) => shape_of(&group.elem),
        // Look through references: `&Option<T>` fields are Option fields too.
        Type::Reference(reference) => shape_of(&reference.elem),
        Type::Path(type_path) if type_path.qself.is_none() => path_shape(ty, type_path),
        other => TypeShape::leaf(&strip_ws(&other.to_token_stream().to_string())),
    }
}

/// Shape of a plain path type: the last segment plus its generic arguments,
/// each argument shaped recursively. Module prefixes are dropped
/// (`std::vec::Vec<T>` shapes as `Vec<T>`); a path without a last segment
/// falls back to the whitespace-stripped token stream.
fn path_shape(ty: &Type, type_path: &syn::TypePath) -> TypeShape {
    let Some(segment) = type_path.path.segments.last() else {
        return TypeShape::leaf(&strip_ws(&ty.to_token_stream().to_string()));
    };
    let head = segment.ident.to_string();
    match &segment.arguments {
        PathArguments::AngleBracketed(arguments) => {
            let args = arguments
                .args
                .iter()
                .map(|arg: &GenericArgument| match arg {
                    GenericArgument::Type(inner) => shape_of(inner),
                    other => TypeShape::leaf(&strip_ws(&other.to_token_stream().to_string())),
                })
                .collect();
            TypeShape::node(&head, args)
        }
        _ => TypeShape::leaf(&head),
    }
}

fn is_option(ty: &Type) -> bool {
    match ty {
        // Look through references: `&Option<T>` fields are Option fields too.
        Type::Reference(reference) => is_option(&reference.elem),
        // A field emitted by a `macro_rules!` expansion carries its type inside an
        // invisible (None-delimited) group, which syn parses as `Type::Group`: the
        // policy must see the `Option<...>` through it, or `skip_none` is silently
        // dropped for every generated wire container.
        Type::Group(group) => is_option(&group.elem),
        Type::Path(type_path) => path_is_option(type_path),
        _ => false,
    }
}

/// `true` for a plain `Option<...>` path (`qself` is the `<T as Trait>::Assoc`
/// form, never an `Option` field type).
fn path_is_option(type_path: &syn::TypePath) -> bool {
    type_path.qself.is_none()
        && type_path
            .path
            .segments
            .last()
            .is_some_and(|seg: &syn::PathSegment| seg.ident == "Option")
}

// ==== Tests ====

#[cfg(test)]
mod tests {
    use super::shape_of;
    use crate::policy::{Policy, TypeShape};
    use quote::quote;

    fn shape_of_str(source: &str) -> TypeShape {
        let ty: syn::Type = syn::parse_str(source).expect("test type should parse");
        shape_of(&ty)
    }

    #[test]
    fn shape_drops_module_prefixes() {
        assert_eq!(
            shape_of_str("std::vec::Vec<String>").render(),
            "Vec<String>"
        );
    }

    #[test]
    fn shape_looks_through_references() {
        assert_eq!(shape_of_str("&Option<u64>").render(), "Option<u64>");
    }

    #[test]
    fn shape_strips_whitespace_in_fallback_leaves() {
        // `TokenStream::to_string()` re-inserts spaces (`(u64, String)`); the
        // fallback leaf must strip them all.
        assert_eq!(
            shape_of_str("Option<(u64, String)>").render(),
            "Option<(u64,String)>"
        );
        assert_eq!(shape_of_str("[u8; 16]").render(), "[u8;16]");
    }

    #[test]
    fn shape_looks_through_invisible_groups() {
        // A `macro_rules!` interpolation arrives as a None-delimited group,
        // which syn parses as `Type::Group`.
        let group = proc_macro2::Group::new(proc_macro2::Delimiter::None, quote!(Option<u64>));
        let tokens = proc_macro2::TokenStream::from(proc_macro2::TokenTree::Group(group));
        let ty: syn::Type = syn::parse2(tokens).expect("invisible group should parse as a type");
        assert_eq!(shape_of(&ty).render(), "Option<u64>");
    }

    #[test]
    fn de_with_resolution_end_to_end() {
        let policy = Policy::parse2(quote!(de_with("Option<Vec<" => "a", "Vec<" => "b")))
            .expect("policy should parse");
        let shape = shape_of_str("Option<Vec<String>>");
        assert_eq!(
            policy.resolve_de_with(&shape).expect("resolution"),
            Some("a".to_string())
        );
        let shape = shape_of_str("Vec<String>");
        assert_eq!(
            policy.resolve_de_with(&shape).expect("resolution"),
            Some("b".to_string())
        );
    }

    #[test]
    fn de_with_emission_guards() {
        use super::{ContainerCx, DeriveMode, IdentKind, member_serde_flags, process_member};
        use syn::{Attribute, Ident, Type};

        let policy = Policy::parse2(quote!(de_with("Option<u64>" => "de_u64_or_str")))
            .expect("policy should parse");
        let ident: Ident = syn::parse_quote!(count);
        let ty: Type = syn::parse_str("Option<u64>").expect("type should parse");
        let deserialize = ContainerCx {
            mode: DeriveMode::Deserialize,
            has_default: false,
        };

        // Positive control: a plain field gets deserialize_with + default.
        let mut attrs: Vec<Attribute> = Vec::new();
        process_member(
            &policy,
            &deserialize,
            &mut attrs,
            Some(&ident),
            Some(&ty),
            IdentKind::Field,
        )
        .expect("member should expand");
        let flags = member_serde_flags(&attrs);
        assert!(flags.has_deserialize_with && flags.has_default);

        // flatten guard: nothing de_with-related is emitted.
        let mut attrs: Vec<Attribute> = vec![syn::parse_quote!(#[serde(flatten)])];
        process_member(
            &policy,
            &deserialize,
            &mut attrs,
            Some(&ident),
            Some(&ty),
            IdentKind::Field,
        )
        .expect("member should expand");
        let flags = member_serde_flags(&attrs);
        assert!(!flags.has_deserialize_with && !flags.has_default);

        // Serialize-only mode: no deserialize_with/default, but skip_none
        // (serialize-side) still applies.
        let serialize_only = ContainerCx {
            mode: DeriveMode::SerializeOnly,
            has_default: false,
        };
        let mut attrs: Vec<Attribute> = Vec::new();
        process_member(
            &policy,
            &serialize_only,
            &mut attrs,
            Some(&ident),
            Some(&ty),
            IdentKind::Field,
        )
        .expect("member should expand");
        let flags = member_serde_flags(&attrs);
        assert!(!flags.has_deserialize_with && !flags.has_default);
        assert!(flags.has_skip_serializing_if);
    }
}
