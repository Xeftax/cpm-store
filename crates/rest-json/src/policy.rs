//! Parsing of the `#[rest_json(...)]` attribute arguments into a [`Policy`].
//!
//! Recognized arguments (comma-separated):
//! - `rename_all = "camelCase"` (default) — one of serde's eight rule names,
//!   or `"none"` to emit no container-level `rename_all`;
//! - `acronyms("URL", ...)` — dictionary of words kept verbatim (full caps)
//!   when they appear as a `_`-separated word of a member ident;
//! - `rename(member = "wireName", ...)` — repeatable per-member wire-name
//!   override (wins over the computed rule output);
//! - `skip_none` (default) / `skip_none = false` — field rule: every
//!   `Option<...>` field without its own `skip_serializing_if` gets
//!   `skip_serializing_if = "Option::is_none"`;
//! - `de_with("pattern" => "path", ...)` — typed field rules: a field whose
//!   type matches a pattern gets `#[serde(deserialize_with = "path")]`, plus
//!   `#[serde(default)]` with it when the container has no container-level
//!   `default`; a `"!pattern"` entry (no `=>`) excludes that type from every
//!   rule. See [`Policy::resolve_de_with`] for the matching model;
//! - anything else (`default`, `deny_unknown_fields`, `tag = "..."`, ...) is
//!   forwarded verbatim into the emitted container-level `#[serde(...)]`.

use std::collections::BTreeMap;

use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::meta::ParseNestedMeta;
use syn::parse::Parser;
use syn::{LitBool, LitStr, Meta, Token};

use crate::case::RenameRule;

// ==== Policy ====

#[derive(Debug)]
pub struct Policy {
    /// The rename rule to emit as container-level `rename_all`, if any.
    pub rename_all: Option<RenameRule>,
    /// Acronym dictionary (verbatim words), e.g. `["URL"]`.
    pub acronyms: Vec<String>,
    /// Per-member wire-name overrides: member ident (without `r#`) -> wire name.
    pub renames: BTreeMap<String, String>,
    /// Whether to add `skip_serializing_if = "Option::is_none"` to `Option` fields.
    pub skip_none: bool,
    /// Typed `deserialize_with` rules, in declaration order.
    pub de_with: Vec<DeWithRule>,
    /// Exclusion patterns (stored without the leading `!`): a field whose own
    /// type matches one receives no `de_with` emission at all.
    pub de_with_exclusions: Vec<String>,
    /// Remaining arguments, forwarded verbatim into the container `#[serde(...)]`.
    pub forwarded: Vec<TokenStream2>,
}

/// One `de_with` rule: a whitespace-free type pattern and the
/// `deserialize_with` path emitted when it matches.
#[derive(Debug)]
pub struct DeWithRule {
    /// Whitespace-free pattern, e.g. `"Option<Vec<"` (open: prefix match) or
    /// `"Option<u64>"` (exact: full match).
    pub pattern: String,
    /// Path emitted as `#[serde(deserialize_with = "path")]`.
    pub path: String,
}

/// Whitespace-free structural shape of a field type, matched against the
/// `de_with` patterns: the last path segment plus its generic arguments. The
/// expansion looks through invisible macro groups and references when building
/// it (see `shape_of` in the crate root).
#[derive(Debug)]
pub struct TypeShape {
    head: String,
    args: Vec<TypeShape>,
}

impl TypeShape {
    /// A shape without generic arguments (`u64`, `String`).
    pub fn leaf(head: &str) -> Self {
        Self {
            head: head.to_string(),
            args: Vec::new(),
        }
    }

    /// A shape with generic arguments (`Vec<String>`).
    pub fn node(head: &str, args: Vec<TypeShape>) -> Self {
        Self {
            head: head.to_string(),
            args,
        }
    }

    // ---- Rendering: the whitespace-free string the de_with matching below
    // ---- compares patterns against (node_matches / match_depth call render).
    /// Renders the shape as a whitespace-free type string
    /// (`Option<Vec<String>>`).
    pub fn render(&self) -> String {
        if self.args.is_empty() {
            self.head.clone()
        } else {
            let inner = self
                .args
                .iter()
                .map(|arg: &TypeShape| arg.render())
                .collect::<Vec<_>>()
                .join(",");
            format!("{}<{}>", self.head, inner)
        }
    }
}

// ==== Policy argument parsing ====

impl Policy {
    /// Parses the attribute arguments. `attr` is the raw token stream between
    /// the parentheses of `#[rest_json(...)]` (may be empty).
    pub fn parse(attr: proc_macro::TokenStream) -> syn::Result<Self> {
        Self::parse2(attr.into())
    }

    // ---- Core parsing: the proc_macro2 entry the unit tests drive (parse
    // ---- delegates to it; apply_meta / apply_de_with hang off it).
    /// Same as [`Policy::parse`] but from a `proc_macro2` stream, so the
    /// parsing logic is unit-testable outside a proc-macro expansion (the
    /// `proc_macro` API panics outside one).
    pub(crate) fn parse2(attr: TokenStream2) -> syn::Result<Self> {
        let mut policy = Policy {
            rename_all: Some(RenameRule::CamelCase),
            acronyms: Vec::new(),
            renames: BTreeMap::new(),
            skip_none: true,
            de_with: Vec::new(),
            de_with_exclusions: Vec::new(),
            forwarded: Vec::new(),
        };
        let parser = syn::punctuated::Punctuated::<Meta, Token![,]>::parse_terminated;
        let metas = parser.parse2(attr)?;
        for meta in &metas {
            policy.apply_meta(meta)?;
        }
        if !policy.acronyms.is_empty() && policy.rename_all.is_none() {
            return Err(syn::Error::new(
                proc_macro2::Span::call_site(),
                "rest_json: `acronyms` requires a `rename_all` rule",
            ));
        }
        Ok(policy)
    }

    fn apply_meta(&mut self, meta: &Meta) -> syn::Result<()> {
        let path = meta.path();
        if path.is_ident("rename_all") {
            let lit: LitStr = parse_name_value(meta)?;
            self.rename_all = match lit.value().as_str() {
                "none" => None,
                rule => Some(RenameRule::parse(rule).ok_or_else(|| {
                    syn::Error::new_spanned(
                        &lit,
                        "rest_json: unknown rename_all rule (expected one of serde's eight \
                         rule names, or \"none\")",
                    )
                })?),
            };
        } else if path.is_ident("acronyms") {
            let Meta::List(list) = meta else {
                return Err(syn::Error::new_spanned(
                    meta,
                    "rest_json: expected acronyms(\"URL\", ...)",
                ));
            };
            let lits = list.parse_args_with(
                syn::punctuated::Punctuated::<LitStr, Token![,]>::parse_terminated,
            )?;
            for lit in lits {
                self.acronyms.push(lit.value());
            }
        } else if path.is_ident("rename") {
            let Meta::List(list) = meta else {
                return Err(syn::Error::new_spanned(
                    meta,
                    "rest_json: expected rename(member = \"wireName\", ...)",
                ));
            };
            list.parse_nested_meta(|nested: ParseNestedMeta| {
                let Some(ident) = nested.path.get_ident() else {
                    return Err(syn::Error::new_spanned(
                        &nested.path,
                        "rest_json: expected a member ident",
                    ));
                };
                let key = ident.to_string();
                let key = key.strip_prefix("r#").unwrap_or(&key).to_string();
                let lit: LitStr = nested.value()?.parse()?;
                self.renames.insert(key, lit.value());
                Ok(())
            })?;
        } else if path.is_ident("skip_none") {
            match meta {
                Meta::Path(_) => self.skip_none = true,
                Meta::NameValue(_) => {
                    let lit: LitBool = parse_name_value(meta)?;
                    self.skip_none = lit.value;
                }
                Meta::List(_) => {
                    return Err(syn::Error::new_spanned(
                        meta,
                        "rest_json: expected skip_none = false",
                    ));
                }
            }
        } else if path.is_ident("de_with") {
            let Meta::List(list) = meta else {
                return Err(syn::Error::new_spanned(
                    meta,
                    "rest_json: expected de_with(\"pattern\" => \"path\", ...)",
                ));
            };
            let entries = list.parse_args_with(
                syn::punctuated::Punctuated::<DeWithEntry, Token![,]>::parse_terminated,
            )?;
            for entry in &entries {
                self.apply_de_with(entry)?;
            }
        } else {
            // Forwarded verbatim into the emitted container-level #[serde(...)].
            self.forwarded.push(quote!(#meta));
        }
        Ok(())
    }

    /// Applies one `de_with` entry, rejecting malformed, duplicate and
    /// ambiguous patterns loud (a silent mis-parse would mis-wire fields).
    fn apply_de_with(&mut self, entry: &DeWithEntry) -> syn::Result<()> {
        match entry {
            DeWithEntry::Rule { pattern, path } => {
                let pat = strip_ws(&pattern.value());
                if pat.is_empty() {
                    return Err(syn::Error::new_spanned(
                        pattern,
                        "rest_json: empty de_with pattern",
                    ));
                }
                if pat.starts_with('!') {
                    return Err(syn::Error::new_spanned(
                        pattern,
                        "rest_json: an exclusion pattern takes no path; write \"!pattern\" \
                         without `=>`",
                    ));
                }
                let target = path.value();
                if target.is_empty() {
                    return Err(syn::Error::new_spanned(
                        path,
                        "rest_json: empty de_with path",
                    ));
                }
                if self
                    .de_with
                    .iter()
                    .any(|rule: &DeWithRule| rule.pattern == pat)
                {
                    return Err(syn::Error::new_spanned(
                        pattern,
                        format!("rest_json: duplicate de_with pattern `{pat}`"),
                    ));
                }
                if self
                    .de_with_exclusions
                    .iter()
                    .any(|excl: &String| excl == &pat)
                {
                    return Err(syn::Error::new_spanned(
                        pattern,
                        format!(
                            "rest_json: de_with pattern `{pat}` is both a rule and an exclusion"
                        ),
                    ));
                }
                self.de_with.push(DeWithRule {
                    pattern: pat,
                    path: target,
                });
            }
            DeWithEntry::Exclusion(lit) => {
                let raw = lit.value();
                let Some(pat) = raw.strip_prefix('!') else {
                    return Err(syn::Error::new_spanned(
                        lit,
                        "rest_json: expected \"pattern\" => \"path\", or \"!pattern\" to \
                         exclude a type",
                    ));
                };
                let pat = strip_ws(pat);
                if pat.is_empty() {
                    return Err(syn::Error::new_spanned(
                        lit,
                        "rest_json: empty de_with exclusion pattern",
                    ));
                }
                if self
                    .de_with_exclusions
                    .iter()
                    .any(|excl: &String| excl == &pat)
                {
                    return Err(syn::Error::new_spanned(
                        lit,
                        format!("rest_json: duplicate de_with exclusion `{pat}`"),
                    ));
                }
                if self
                    .de_with
                    .iter()
                    .any(|rule: &DeWithRule| rule.pattern == pat)
                {
                    return Err(syn::Error::new_spanned(
                        lit,
                        format!(
                            "rest_json: de_with pattern `{pat}` is both a rule and an exclusion"
                        ),
                    ));
                }
                self.de_with_exclusions.push(pat);
            }
        }
        Ok(())
    }
}

// ==== de_with entry parsing ====

/// One entry of the `de_with(...)` argument: a rule (`"pattern" => "path"`)
/// or an exclusion (`"!pattern"`, no path).
enum DeWithEntry {
    Rule { pattern: LitStr, path: LitStr },
    Exclusion(LitStr),
}

impl syn::parse::Parse for DeWithEntry {
    fn parse(input: syn::parse::ParseStream) -> syn::Result<Self> {
        let pattern: LitStr = input.parse()?;
        if input.peek(Token![=>]) {
            input.parse::<Token![=>]>()?;
            let path: LitStr = input.parse()?;
            Ok(Self::Rule { pattern, path })
        } else {
            Ok(Self::Exclusion(pattern))
        }
    }
}

// ==== de_with matching ====

impl Policy {
    /// Resolves the `de_with` rule for one field shape.
    ///
    /// Matching model: patterns are compared against the whitespace-free
    /// shape ([`TypeShape::render`]). A pattern ending in `<` is *open*: it
    /// matches a node whose rendered type starts with it (`"Vec<"` matches
    /// `Vec<String>`). Any other pattern is *exact*: it must equal the
    /// rendered node (`"Option<u64>"` matches `Option<u64>` only). Matching
    /// looks through generic arguments, so `"Vec<"` also matches
    /// `Option<Vec<String>>` at depth 1 — and an exact pattern such as `"u16"`
    /// also matches `Option<u16>` at depth 1 (add a more specific rule or an
    /// exclusion if that is not intended).
    ///
    /// Specificity: the shallowest match wins (a rule on the field's own
    /// constructor beats one inside a generic argument), then the longest
    /// pattern; two distinct rules tying on both are a compile error, never a
    /// silent first-match. Exclusions (`"!pattern"`) match the field's own
    /// node only (they do not look into generic arguments) and suppress every
    /// rule for that field.
    ///
    /// Returns `Ok(None)` when no rule matches or an exclusion covers the
    /// field, `Ok(Some(path))` with the path to emit otherwise.
    pub fn resolve_de_with(&self, shape: &TypeShape) -> syn::Result<Option<String>> {
        if self.de_with.is_empty() {
            return Ok(None);
        }
        for exclusion in &self.de_with_exclusions {
            if node_matches(exclusion, shape) {
                return Ok(None);
            }
        }
        let mut matches: Vec<(usize, usize, &DeWithRule)> = Vec::new();
        for rule in &self.de_with {
            if let Some(depth) = match_depth(&rule.pattern, shape) {
                matches.push((depth, rule.pattern.len(), rule));
            }
        }
        if matches.is_empty() {
            return Ok(None);
        }
        // Most specific first: shallowest match depth, then longest pattern.
        matches.sort_by(
            |a: &(usize, usize, &DeWithRule), b: &(usize, usize, &DeWithRule)| {
                a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1))
            },
        );
        let (best_depth, best_len, _) = matches[0];
        let winners: Vec<&DeWithRule> = matches
            .iter()
            .take_while(|m: &&(usize, usize, &DeWithRule)| m.0 == best_depth && m.1 == best_len)
            .map(|m: &(usize, usize, &DeWithRule)| m.2)
            .collect();
        // Distinct rules carry distinct patterns (duplicates are rejected at
        // parse time), so several winners mean a genuine ambiguity: fail loud.
        if winners.len() > 1 {
            let patterns = winners
                .iter()
                .map(|rule: &&DeWithRule| rule.pattern.as_str())
                .collect::<Vec<_>>()
                .join("`, `");
            return Err(syn::Error::new(
                proc_macro2::Span::call_site(),
                format!(
                    "rest_json: de_with rules `{patterns}` are equally specific for this field \
                     type; make one pattern more specific or exclude the type with \"!pattern\""
                ),
            ));
        }
        Ok(winners.first().map(|rule: &&DeWithRule| rule.path.clone()))
    }
}

/// `true` when `pattern` matches this node itself (not its generic arguments):
/// an open pattern (ending in `<`) is a prefix of the rendered node, any other
/// pattern must equal it exactly.
fn node_matches(pattern: &str, shape: &TypeShape) -> bool {
    let rendered = shape.render();
    if pattern.ends_with('<') {
        rendered.starts_with(pattern)
    } else {
        rendered == pattern
    }
}

/// Shallowest depth at which `pattern` matches inside `shape`: 0 for the node
/// itself, 1 for its generic arguments, and so on.
fn match_depth(pattern: &str, shape: &TypeShape) -> Option<usize> {
    if node_matches(pattern, shape) {
        return Some(0);
    }
    for arg in &shape.args {
        if let Some(depth) = match_depth(pattern, arg) {
            return Some(depth + 1);
        }
    }
    None
}

// ==== Helpers ====

fn parse_name_value<T: syn::parse::Parse>(meta: &Meta) -> syn::Result<T> {
    let Meta::NameValue(nv) = meta else {
        return Err(syn::Error::new_spanned(
            meta,
            "rest_json: expected `key = value`",
        ));
    };
    let value = &nv.value;
    syn::parse2(quote!(#value))
}

/// Removes every whitespace character: type shapes and patterns are matched
/// whitespace-free (`TokenStream::to_string()` re-inserts spaces, as in
/// `Vec < T >`).
pub(crate) fn strip_ws(s: &str) -> String {
    s.chars().filter(|c: &char| !c.is_whitespace()).collect()
}

// ==== Tests ====

#[cfg(test)]
mod tests {
    use super::{Policy, TypeShape};
    use quote::quote;

    fn parse(attr: proc_macro2::TokenStream) -> syn::Result<Policy> {
        Policy::parse2(attr)
    }

    fn ok(attr: proc_macro2::TokenStream) -> Policy {
        parse(attr).expect("policy should parse")
    }

    fn opt_vec(inner: &str) -> TypeShape {
        TypeShape::node(
            "Option",
            vec![TypeShape::node("Vec", vec![TypeShape::leaf(inner)])],
        )
    }

    #[test]
    fn de_with_parses_rules_and_exclusions() {
        let policy = ok(quote!(de_with(
            "Option<Vec<" => "super::one_or_many_opt",
            "Vec<" => "super::one_or_many",
            "!Vec<u8>"
        )));
        assert_eq!(policy.de_with.len(), 2);
        assert_eq!(policy.de_with[0].pattern, "Option<Vec<");
        assert_eq!(policy.de_with[0].path, "super::one_or_many_opt");
        assert_eq!(policy.de_with[1].pattern, "Vec<");
        assert_eq!(policy.de_with_exclusions, vec!["Vec<u8>".to_string()]);
        // de_with is consumed by the policy, not forwarded to the container.
        assert!(policy.forwarded.is_empty());
    }

    #[test]
    fn de_with_rejects_malformed_entries() {
        // Rule without `=>`.
        assert!(parse(quote!(de_with("Vec<"))).is_err());
        // Exclusion carrying a path.
        assert!(parse(quote!(de_with("!Vec<u8>" => "super::one_or_many"))).is_err());
        // Empty pattern, empty path, empty exclusion.
        assert!(parse(quote!(de_with("" => "super::one_or_many"))).is_err());
        assert!(parse(quote!(de_with("Vec<" => ""))).is_err());
        assert!(parse(quote!(de_with("!"))).is_err());
        // Not a list.
        assert!(parse(quote!(de_with = "Vec<")).is_err());
    }

    #[test]
    fn de_with_rejects_duplicate_and_ambiguous_patterns() {
        assert!(parse(quote!(de_with("Vec<" => "a", "Vec<" => "b"))).is_err());
        assert!(parse(quote!(de_with("!Vec<u8>", "!Vec<u8>"))).is_err());
        // The same pattern as rule and exclusion, in both orders.
        assert!(parse(quote!(de_with("Vec<u8>" => "a", "!Vec<u8>"))).is_err());
        assert!(parse(quote!(de_with("!Vec<u8>", "Vec<u8>" => "a"))).is_err());
    }

    #[test]
    fn de_with_patterns_are_whitespace_free() {
        let policy = ok(quote!(de_with("Option< Vec<" => "a")));
        assert_eq!(policy.de_with[0].pattern, "Option<Vec<");
    }

    #[test]
    fn resolve_prefers_the_shallowest_match() {
        let policy = ok(quote!(de_with("Vec<" => "inner", "Option<Vec<" => "outer")));
        // "Vec<" matches at depth 1, "Option<Vec<" at depth 0: depth wins.
        assert_eq!(
            policy
                .resolve_de_with(&opt_vec("String"))
                .expect("resolution"),
            Some("outer".to_string())
        );
    }

    #[test]
    fn resolve_prefers_the_longest_pattern_at_equal_depth() {
        let policy = ok(quote!(de_with("Option<" => "short", "Option<Vec<" => "long")));
        // Both match at depth 0: the longer pattern wins.
        assert_eq!(
            policy
                .resolve_de_with(&opt_vec("String"))
                .expect("resolution"),
            Some("long".to_string())
        );
    }

    #[test]
    fn resolve_errors_on_equally_specific_rules() {
        // "Abc" and "Abd" both match at depth 1 with the same pattern length.
        let policy = ok(quote!(de_with("Abc" => "a", "Abd" => "b")));
        let shape = TypeShape::node("Foo", vec![TypeShape::leaf("Abc"), TypeShape::leaf("Abd")]);
        assert!(policy.resolve_de_with(&shape).is_err());
    }

    #[test]
    fn resolve_exclusion_blocks_the_fields_own_type_only() {
        let policy = ok(quote!(de_with(
            "Vec<" => "a",
            "Option<Vec<" => "b",
            "!Vec<u8>",
            "!Option<Vec<u8>>"
        )));
        let bytes = TypeShape::node("Vec", vec![TypeShape::leaf("u8")]);
        assert_eq!(policy.resolve_de_with(&bytes).expect("resolution"), None);
        assert_eq!(
            policy.resolve_de_with(&opt_vec("u8")).expect("resolution"),
            None
        );
        // Other Vec types still match.
        let strings = TypeShape::node("Vec", vec![TypeShape::leaf("String")]);
        assert_eq!(
            policy.resolve_de_with(&strings).expect("resolution"),
            Some("a".to_string())
        );
        // An exclusion does not look into generic arguments: "!Vec<u8>" alone
        // does not block an "Option<Vec<u8>>" field.
        let policy = ok(quote!(de_with("Option<Vec<" => "b", "!Vec<u8>")));
        assert_eq!(
            policy.resolve_de_with(&opt_vec("u8")).expect("resolution"),
            Some("b".to_string())
        );
    }

    #[test]
    fn resolve_returns_none_without_rules_or_match() {
        let shape = TypeShape::leaf("u64");
        let policy = ok(quote!(de_with("Vec<" => "a")));
        assert_eq!(policy.resolve_de_with(&shape).expect("resolution"), None);
        let policy = ok(quote!());
        assert_eq!(policy.resolve_de_with(&shape).expect("resolution"), None);
    }

    #[test]
    fn resolve_exact_pattern_matches_at_any_depth() {
        // Documented sharp edge: an exact pattern also matches inside generic
        // arguments, so "u16" fires on "Option<u16>" (depth 1) unless a more
        // specific rule covers it.
        let shape = TypeShape::node("Option", vec![TypeShape::leaf("u16")]);
        let policy = ok(quote!(de_with("u16" => "a")));
        assert_eq!(
            policy.resolve_de_with(&shape).expect("resolution"),
            Some("a".to_string())
        );
        let policy = ok(quote!(de_with("u16" => "a", "Option<u16>" => "b")));
        assert_eq!(
            policy.resolve_de_with(&shape).expect("resolution"),
            Some("b".to_string())
        );
    }
}
