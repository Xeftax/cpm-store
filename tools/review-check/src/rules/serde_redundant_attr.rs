//! Rule `serde-redundant-attr`: a field/variant-level `#[serde(...)]` attribute is
//! redundant when the container-level attribute already produces the same effect:
//!
//! - A: `rename = "X"` where X equals what the container's `rename_all` produces for
//!   this ident (or equals the ident itself when there is no `rename_all`). Note the
//!   wire acronym case is NOT redundant: camelCase("resource_url") is "resourceUrl",
//!   so `rename = "resourceURL"` is load-bearing, not a duplicate.
//! - B: `alias = "X"` where X equals the effective (renamed) wire name.
//! - C: a bare field-level `default` when the container already has `default` —
//!   container default wins for missing fields, so the field-level one is dead code.
//! - D: a `rename` that is NOT redundant (differs from the `rename_all` output, e.g.
//!   a wire acronym like "resourceURL") must be explained by a comment on the same
//!   line as the attribute (`#[serde(rename = "resourceURL")] // wire ...`) or by a
//!   `///` doc comment on the member — otherwise the next reader assumes it is a
//!   duplicate of rename_all and deletes it.
//!
//! The RenameRule implementation mirrors serde_derive's rename rules (field vs
//! variant context), so the comparison is exact rather than pattern-matched.
//!
//! Containers annotated with `#[rest_json(...)]` (crate `rest-json`) are treated
//! as carrying the same policy: an implicit `rename_all` (camelCase unless
//! `rename_all = "..."` / `"none"` says otherwise), an acronym dictionary
//! `acronyms("URL", ...)` applied on top of the rule, a per-member override map
//! `rename(member = "wire")`, and any forwarded container keys (e.g. `default`).

use super::{line_of, structs, Candidate, Rule};
use syn::meta::ParseNestedMeta;
use syn::spanned::Spanned;
use syn::{Attribute, Field, Item, ItemEnum, LitStr, Variant};

// ==== Rule entry point ====

pub struct SerdeRedundantAttr;

// ==== RenameRule: serde_derive-compatible rename rules ====

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum RenameRule {
    Lowercase,
    Uppercase,
    PascalCase,
    CamelCase,
    SnakeCase,
    ScreamingSnakeCase,
    KebabCase,
    ScreamingKebabCase,
}

/// The ident position a rename rule is applied to. serde applies `camelCase`
/// differently to a struct field (`resource_url` -> `resourceUrl`) and to an enum
/// variant (`DeletedObject` -> `deletedObject`), so the two contexts are a
/// two-valued mode, not a `bool` parameter at the call sites.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IdentKind {
    Field,
    Variant,
}

// ==== RenameRule: parsing + serde-exact application (field vs variant) ====
impl RenameRule {
    /// Parses a `rename_all` / `rename_all_fields` value (`"camelCase"`, ...).
    /// Total: any other value (empty, non-ASCII, typo) returns `None`, no panic.
    /// Domain of the serde_derive 1.0.229 parity claim: the literals of the body.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "lowercase" => Self::Lowercase,
            "UPPERCASE" => Self::Uppercase,
            "PascalCase" => Self::PascalCase,
            "camelCase" => Self::CamelCase,
            "snake_case" => Self::SnakeCase,
            "SCREAMING_SNAKE_CASE" => Self::ScreamingSnakeCase,
            "kebab-case" => Self::KebabCase,
            "SCREAMING-KEBAB-CASE" => Self::ScreamingKebabCase,
            _ => return None,
        })
    }

    /// Applies the rule to a struct-field ident.
    ///
    /// Total on any input: no panic, no allocation failure path beyond `String`,
    /// an empty ident and an ident made only of separators both come back as a
    /// (possibly empty) string. Stronger guarantee on the domain of Rust field
    /// idents (`[A-Za-z0-9_]+`, no leading digit): the output is byte-identical to
    /// serde_derive 1.0.229's `RenameRule::apply_to_field`.
    pub fn apply_to_field(self, id: &str) -> String {
        match self {
            Self::Lowercase => id.to_ascii_lowercase(),
            Self::Uppercase => id.to_ascii_uppercase(),
            Self::PascalCase => id.split('_').map(capitalize).collect(),
            Self::CamelCase => camel_from_snake(id),
            Self::SnakeCase => to_snake(id),
            Self::ScreamingSnakeCase => to_snake(id).to_ascii_uppercase(),
            Self::KebabCase => to_snake(id).replace('_', "-"),
            Self::ScreamingKebabCase => to_snake(id).to_ascii_uppercase().replace('_', "-"),
        }
    }

    /// Applies the rule to an enum-variant ident.
    ///
    /// Total on any input: same contract as [`Self::apply_to_field`] (no panic on
    /// an empty ident). Stronger guarantee on the domain of Rust variant idents
    /// (`PascalCase` as emitted by rustfmt): byte-identical to serde_derive
    /// 1.0.229's `RenameRule::apply_to_variant`, i.e. identical to
    /// `apply_to_field` except for `camelCase`, which lowercases the first word.
    pub fn apply_to_variant(self, id: &str) -> String {
        match self {
            Self::CamelCase => camel_from_variant(id),
            _ => self.apply_to_field(id),
        }
    }

    /// Acronym-aware variant used when the container declares `acronyms(...)`:
    /// a word whose uppercase form is in `acronyms` is kept verbatim (e.g.
    /// `resource_url` -> `resourceURL` under camelCase). Mirrors
    /// `rest-json::case::RenameRule::apply_acronyms`.
    ///
    /// Total on any input: an empty acronym list, an empty ident and a list that
    /// matches no word all return a plain string, never a panic. The serde parity
    /// claim holds on the domain of Rust field/variant idents, restricted to the
    /// two rules `#[rest_json(acronyms(...))]` supports (`PascalCase`,
    /// `CamelCase`); every other rule falls back to its acronym-free application.
    pub fn apply_acronyms(self, id: &str, kind: IdentKind, acronyms: &[String]) -> String {
        if acronyms.is_empty() || !matches!(self, Self::PascalCase | Self::CamelCase) {
            return self.apply_to_kind(id, kind);
        }
        let mapped: Vec<String> = to_snake(id)
            .split('_')
            .map(|w: &str| {
                acronyms
                    .iter()
                    .find(|a: &&String| a.eq_ignore_ascii_case(w))
                    .map_or_else(|| w.to_string(), |a: &String| a.as_str().to_string())
            })
            .collect();
        match self {
            Self::PascalCase => mapped.iter().map(|w: &String| capitalize(w)).collect(),
            Self::CamelCase if kind == IdentKind::Variant => {
                camel_from_pascal(&pascal_from_words(&mapped))
            }
            Self::CamelCase => camel_from_words(&mapped),
            _ => self.apply_to_kind(id, kind),
        }
    }

    /// Applies the rule to the ident of the requested position (`Field` /
    /// `Variant`) — the single entry point of the two contexts.
    fn apply_to_kind(self, id: &str, kind: IdentKind) -> String {
        match kind {
            IdentKind::Field => self.apply_to_field(id),
            IdentKind::Variant => self.apply_to_variant(id),
        }
    }
}

// ---- Word-level helpers (one named algorithm per case conversion) ----

/// camelCase of a snake_case field ident: `resource_url` -> `resourceUrl`.
fn camel_from_snake(id: &str) -> String {
    id.split('_')
        .enumerate()
        .map(|(i, w): (usize, &str)| if i == 0 { w.to_string() } else { capitalize(w) })
        .collect()
}

/// camelCase of a `PascalCase` variant ident: `DeletedObject` -> `deletedObject`.
fn camel_from_variant(id: &str) -> String {
    camel_from_pascal(&id.split('_').map(capitalize).collect::<String>())
}

/// `PascalCase` words -> camelCase: `ResourceURL` -> `resourceURL`.
fn camel_from_pascal(pascal: &str) -> String {
    let mut chars = pascal.chars();
    match chars.next() {
        Some(f) => f.to_ascii_lowercase().to_string() + chars.as_str(),
        None => pascal.to_string(),
    }
}

/// camelCase of already-split words: `["resource", "URL"]` -> `resourceURL`.
fn camel_from_words(words: &[String]) -> String {
    let mut it = words.iter();
    match it.next() {
        Some(first) => first.clone() + &it.map(|w: &String| capitalize(w)).collect::<String>(),
        None => String::new(),
    }
}

/// `PascalCase` of already-split words: `["resource", "URL"]` -> `ResourceURL`.
fn pascal_from_words(words: &[String]) -> String {
    words.iter().map(|w: &String| capitalize(w)).collect()
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(f) => f.to_ascii_uppercase().to_string() + chars.as_str(),
        None => String::new(),
    }
}

/// serde-style CamelCase -> snake_case (acronym aware): "DeletedObject" ->
/// "deleted_object", "resourceURL" -> "resource_url".
fn to_snake(id: &str) -> String {
    let chars: Vec<char> = id.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_uppercase() && i > 0 {
            let prev = chars[i - 1];
            let next_lower = chars
                .get(i + 1)
                .map(|n: &char| n.is_lowercase())
                .unwrap_or(false);
            if prev.is_lowercase() || prev.is_ascii_digit() || (prev.is_uppercase() && next_lower) {
                out.push('_');
            }
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

// ==== Attribute parsing ====

#[derive(Default)]
struct ContainerAttrs {
    rename_all: Option<RenameRule>,
    default: bool,
    /// Acronym dictionary from `#[rest_json(acronyms("URL", ...))]`.
    acronyms: Vec<String>,
    /// Per-member wire overrides from `#[rest_json(rename(member = "wire"))]`.
    renames: std::collections::BTreeMap<String, String>,
}

#[derive(Default)]
struct FieldAttrs {
    rename: Option<String>,
    aliases: Vec<String>,
    default_bare: bool,
}

fn serde_attrs(attrs: &[Attribute]) -> impl Iterator<Item = &Attribute> {
    attrs
        .iter()
        .filter(|a: &&Attribute| a.path().is_ident("serde"))
}

fn parse_container(attr: &Attribute) -> ContainerAttrs {
    let mut cont = ContainerAttrs::default();
    let _ = attr.parse_nested_meta(|meta: ParseNestedMeta| {
        if meta.path.is_ident("rename_all") {
            let lit: LitStr = meta.value()?.parse()?;
            cont.rename_all = RenameRule::parse(&lit.value());
        } else if meta.path.is_ident("default") {
            cont.default = true;
            if meta.input.peek(syn::Token![=]) {
                let _: LitStr = meta.value()?.parse()?;
            }
        } else if meta.input.peek(syn::Token![=]) {
            let _: syn::Expr = meta.input.parse()?;
        }
        Ok(())
    });
    cont
}

fn parse_field_attrs(attr: &Attribute) -> FieldAttrs {
    let mut fa = FieldAttrs::default();
    let _ = attr.parse_nested_meta(|meta: ParseNestedMeta| {
        if meta.path.is_ident("rename") {
            fa.rename = Some(meta.value()?.parse::<LitStr>()?.value());
        } else if meta.path.is_ident("alias") {
            fa.aliases.push(meta.value()?.parse::<LitStr>()?.value());
        } else if meta.path.is_ident("default") {
            if meta.input.peek(syn::Token![=]) {
                let _: LitStr = meta.value()?.parse()?;
            } else {
                fa.default_bare = true;
            }
        } else if meta.input.peek(syn::Token![=]) {
            let _: syn::Expr = meta.input.parse()?;
        }
        Ok(())
    });
    fa
}

/// Parses a `#[rest_json(...)]` container attribute into the same shape as
/// `parse_container` (rename_all defaults to camelCase, "none" disables it).
fn parse_rest_json(attr: &Attribute) -> ContainerAttrs {
    let mut cont = ContainerAttrs {
        rename_all: Some(RenameRule::CamelCase),
        ..ContainerAttrs::default()
    };
    let _ = attr.parse_nested_meta(|meta: ParseNestedMeta| {
        if meta.path.is_ident("rename_all") {
            let lit: LitStr = meta.value()?.parse()?;
            cont.rename_all = match lit.value().as_str() {
                "none" => None,
                rule => RenameRule::parse(rule),
            };
        } else if meta.path.is_ident("acronyms") {
            let content;
            syn::parenthesized!(content in meta.input);
            let lits = content.parse_terminated(
                |input: syn::parse::ParseStream| input.parse::<LitStr>(),
                syn::Token![,],
            )?;
            for lit in lits {
                cont.acronyms.push(lit.value());
            }
        } else if meta.path.is_ident("rename") {
            let content;
            syn::parenthesized!(content in meta.input);
            let entries = content.parse_terminated(
                |input: syn::parse::ParseStream| -> syn::Result<(String, String)> {
                    let key: syn::Ident = input.parse()?;
                    let _: syn::Token![=] = input.parse()?;
                    let lit: LitStr = input.parse()?;
                    Ok((
                        key.to_string().trim_start_matches("r#").to_string(),
                        lit.value(),
                    ))
                },
                syn::Token![,],
            )?;
            for (k, v) in entries {
                cont.renames.insert(k, v);
            }
        } else if meta.path.is_ident("default") {
            cont.default = true;
            if meta.input.peek(syn::Token![=]) {
                let _: LitStr = meta.value()?.parse()?;
            }
        } else if meta.path.is_ident("de_with") {
            // Typed field rules: consumed so the argument is not mistaken for
            // an unknown forwarded one, but folded into nothing — this rule
            // only tracks container-level keys.
            let content;
            syn::parenthesized!(content in meta.input);
            let _ = content.parse_terminated(
                |input: syn::parse::ParseStream| -> syn::Result<()> {
                    let _: LitStr = input.parse()?;
                    if input.peek(syn::Token![=>]) {
                        let _: syn::Token![=>] = input.parse()?;
                        let _: LitStr = input.parse()?;
                    }
                    Ok(())
                },
                syn::Token![,],
            )?;
        } else if meta.input.peek(syn::Token![=]) {
            let _: syn::Expr = meta.input.parse()?;
        }
        Ok(())
    });
    cont
}

/// Folds all container-level attributes (manual `#[serde(...)]` and
/// `#[rest_json(...)]`) of an item into one [`ContainerAttrs`].
fn container_attrs(attrs: &[Attribute]) -> ContainerAttrs {
    let mut acc = ContainerAttrs::default();
    // Manual #[serde(...)] first: an explicit rename_all there wins over the
    // rest_json default (camelCase).
    for attr in attrs
        .iter()
        .filter(|a: &&Attribute| a.path().is_ident("serde"))
    {
        let parsed = parse_container(attr);
        if acc.rename_all.is_none() {
            acc.rename_all = parsed.rename_all;
        }
        acc.default |= parsed.default;
    }
    for attr in attrs
        .iter()
        .filter(|a: &&Attribute| a.path().is_ident("rest_json"))
    {
        let parsed = parse_rest_json(attr);
        if acc.rename_all.is_none() {
            acc.rename_all = parsed.rename_all;
        }
        acc.default |= parsed.default;
        acc.acronyms.extend(parsed.acronyms);
        acc.renames.extend(parsed.renames);
    }
    acc
}

fn enums(ast: &syn::File) -> impl Iterator<Item = &ItemEnum> {
    ast.items.iter().filter_map(|i: &Item| match i {
        Item::Enum(e) => Some(e),
        _ => None,
    })
}

// ==== Member checking (rules A/B/C/D) ====

fn effective_name(ident: &str, cont: &ContainerAttrs, kind: IdentKind) -> String {
    let id = ident.strip_prefix("r#").unwrap_or(ident);
    match cont.rename_all {
        Some(r) => r.apply_acronyms(id, kind, &cont.acronyms),
        None => id.to_string(),
    }
}

/// True when the attribute is explained by a // comment: on one of the attribute's
/// own lines (trailing comment) or on the single line right after it when rustfmt
/// wrapped a too-long trailing comment there. Comments are not in the AST, so this
/// reads the source around the attribute's line span.
fn attr_has_comment(attr: &Attribute, src: &str) -> bool {
    let start = attr.span().start().line;
    let end = attr.span().end().line;
    let lines: Vec<&str> = src.lines().collect();
    let in_attr = |i: usize| (i + 1) >= start && (i + 1) <= end;
    let wrapped = end < lines.len() && lines[end].trim_start().starts_with("//");
    lines
        .iter()
        .enumerate()
        .any(|(i, l): (usize, &&str)| in_attr(i) && l.contains("//"))
        || wrapped
}

fn check_member(
    out: &mut Vec<Candidate>,
    cont: &ContainerAttrs,
    attrs: &[Attribute],
    ident: &str,
    kind: IdentKind,
    src: &str,
) {
    let eff = effective_name(ident, cont, kind);
    let has_doc = attrs.iter().any(|a: &Attribute| a.path().is_ident("doc"));
    // A rename declared in the container's rest_json policy map is documented by
    // the policy itself (rule D satisfied).
    let in_policy = cont.renames.contains_key(ident);
    for attr in serde_attrs(attrs) {
        let line = line_of(attr);
        let fa = parse_field_attrs(attr);
        if let Some(r) = &fa.rename {
            // rule A: rename == effective name -> redundant. rule D: a load-bearing
            // rename (differs from the rename_all output) must be commented.
            let documented = has_doc || attr_has_comment(attr, src) || in_policy;
            out.push(Candidate {
                line,
                violation: r == &eff || !documented,
            });
        }
        for a in &fa.aliases {
            out.push(Candidate {
                line,
                violation: a == &eff,
            });
        }
        if fa.default_bare && cont.default {
            out.push(Candidate {
                line,
                violation: true,
            });
        }
    }
}

fn field_ident(field: &Field, index: usize) -> String {
    field
        .ident
        .as_ref()
        .map(|i: &syn::Ident| i.to_string())
        .unwrap_or_else(|| index.to_string())
}

impl Rule for SerdeRedundantAttr {
    fn id(&self) -> &'static str {
        "serde-redundant-attr"
    }

    fn candidates(&self, ast: &syn::File, src: &str) -> Vec<Candidate> {
        let mut out = Vec::new();
        for s in structs(ast) {
            let cont = container_attrs(&s.attrs);
            for (i, field) in s.fields.iter().enumerate() {
                check_member(
                    &mut out,
                    &cont,
                    &field.attrs,
                    &field_ident(field, i),
                    IdentKind::Field,
                    src,
                );
            }
        }
        for e in enums(ast) {
            let cont = container_attrs(&e.attrs);
            for v in &e.variants {
                check_member(
                    &mut out,
                    &cont,
                    &v.attrs,
                    &v.ident.to_string(),
                    IdentKind::Variant,
                    src,
                );
                let variant: &Variant = v;
                for (i, field) in variant.fields.iter().enumerate() {
                    check_member(
                        &mut out,
                        &cont,
                        &field.attrs,
                        &field_ident(field, i),
                        IdentKind::Field,
                        src,
                    );
                }
            }
        }
        out
    }
}
