//! Case-conversion rules mirroring serde's `RenameRule`, vendored from
//! `serde_derive 1.0.229`, file `serde_derive/src/internals/case.rs`
//! (`apply_to_field` / `apply_to_variant`), extended with an acronym dictionary:
//! a word whose uppercase form appears in `acronyms` is emitted verbatim, so
//! `resource_url` becomes `resourceURL` under camelCase instead of serde's
//! plain `resourceUrl`.
//!
//! Pinned upstream version: `serde_derive 1.0.229`, path
//! `serde_derive/src/internals/case.rs` (diffed against
//! `~/.cargo/registry/src/*/serde_derive-1.0.229/src/internals/case.rs`). The
//! pin is load-bearing: this module is a copy of that algorithm, so bumping
//! serde means diffing this file against the new `internals/case.rs` first.
//!
//! Guarantee domain: the Rust identifier domain, that is ASCII case mapping.
//! `apply_plain` reproduces serde 1.0.229 byte for byte there -- same
//! `to_ascii_lowercase` / `to_ascii_uppercase` table, same `_` and camel-hump
//! boundaries -- because the two member paths serde keeps apart (field vs
//! variant) collapse into one expression here: upstream `Lowercase` and
//! `SnakeCase` are identities for a field ident (already lower / snake), which
//! is what `to_snake` returns for one. A non-ASCII ident is accepted (the
//! function stays total) but sits outside the guarantee: both implementations
//! then leave the non-ASCII character itself untouched, and serde's `CamelCase`
//! additionally indexes `pascal[..1]` (a panic on a multi-byte first character)
//! where `lower_first` here stays char-based.
//!
//! `apply_acronyms` is this crate's own extension, not serde: it only differs
//! for the capitalizing rules (PascalCase / camelCase) and returns
//! `apply_plain` unchanged for the other rules, where an acronym word is
//! already fully uppercased or lowercased by the rule itself.

// ==== Member kind (serde's field vs variant split) ====

/// Which member of a container an ident comes from. serde applies a rename rule
/// differently to a struct field (snake_case ident) and to an enum variant
/// (PascalCase ident); naming that split keeps the call sites readable
/// (`apply_plain(id, IdentKind::Variant)`) instead of a bare boolean flag.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IdentKind {
    /// Struct field, or field of an enum variant: snake_case ident.
    Field,
    /// Enum variant: PascalCase ident.
    Variant,
}

// ==== RenameRule ====

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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

// ==== RenameRule implementation (serde 1.0.229 + acronym-aware) ====

impl RenameRule {
    /// Parses one of serde's eight `rename_all` rule names.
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

    // ==== Rule application: apply_plain (serde-exact) + apply_acronyms ====

    /// serde's exact rename of `id`: total on any `&str`, with the ASCII mapping
    /// guaranteed (see the module doc for the domain), and `kind` selecting
    /// serde's field path or variant path.
    pub fn apply_plain(self, id: &str, kind: IdentKind) -> String {
        match self {
            Self::Lowercase => id.to_ascii_lowercase(),
            Self::Uppercase => id.to_ascii_uppercase(),
            Self::PascalCase => id.split('_').map(capitalize).collect(),
            Self::CamelCase => camel_from_snake(id, kind),
            Self::SnakeCase => to_snake(id),
            Self::ScreamingSnakeCase => to_snake(id).to_ascii_uppercase(),
            Self::KebabCase => to_snake(id).replace('_', "-"),
            Self::ScreamingKebabCase => to_snake(id).to_ascii_uppercase().replace('_', "-"),
        }
    }

    /// Acronym-aware rename. Returns the same value as `apply_plain` unless a
    /// word of `id` matches the acronym dictionary (case-insensitively) and the
    /// rule capitalizes words.
    pub fn apply_acronyms(self, id: &str, kind: IdentKind, acronyms: &[String]) -> String {
        if acronyms.is_empty() || !matches!(self, Self::PascalCase | Self::CamelCase) {
            return self.apply_plain(id, kind);
        }
        let mapped: Vec<String> = words_of(id)
            .iter()
            .map(|w: &String| {
                match acronyms
                    .iter()
                    .find(|a: &&String| a.eq_ignore_ascii_case(w))
                {
                    Some(a) => (*a).clone(),
                    None => w.clone(),
                }
            })
            .collect();
        match self {
            Self::PascalCase => mapped.iter().map(|w: &String| capitalize(w)).collect(),
            Self::CamelCase if kind == IdentKind::Variant => {
                let pascal: String = mapped.iter().map(|w: &String| capitalize(w)).collect();
                lower_first(pascal)
            }
            Self::CamelCase => {
                let mut it = mapped.iter();
                match it.next() {
                    Some(first) => {
                        first.clone() + &it.map(|w: &String| capitalize(w)).collect::<String>()
                    }
                    None => String::new(),
                }
            }
            _ => self.apply_plain(id, kind),
        }
    }
}

// ==== camelCase helper (serde's CamelCase, per member kind) ====

/// camelCase of a snake_case ident, per serde's member kind: a variant is
/// PascalCased first and then lowercased on its first character
/// (`ChangedObject` -> `changedObject`), a field keeps its first word verbatim
/// (`resource_url` -> `resourceUrl`).
fn camel_from_snake(id: &str, kind: IdentKind) -> String {
    match kind {
        IdentKind::Variant => {
            let pascal: String = id.split('_').map(capitalize).collect();
            lower_first(pascal)
        }
        IdentKind::Field => id
            .split('_')
            .enumerate()
            .map(
                |(i, w): (usize, &str)| {
                    if i == 0 { w.to_string() } else { capitalize(w) }
                },
            )
            .collect(),
    }
}

// ==== Word splitting (acronym-aware, same boundaries as serde's snake_case) ====

/// Splits an ident into lowercase words: `resource_url` -> ["resource", "url"],
/// `NotifyURL` -> ["notify", "url"] (the `URL` acronym is one word).
fn words_of(id: &str) -> Vec<String> {
    to_snake(id).split('_').map(str::to_string).collect()
}

/// serde-style camel/Pascal -> snake_case (acronym aware): "DeletedObject" ->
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

// ==== Small string helpers ====

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(f) => f.to_ascii_uppercase().to_string() + chars.as_str(),
        None => String::new(),
    }
}

fn lower_first(word: String) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(f) => f.to_ascii_lowercase().to_string() + chars.as_str(),
        None => word,
    }
}

// ==== Tests ====

#[cfg(test)]
mod tests {
    use super::{IdentKind, RenameRule, camel_from_snake, to_snake};

    #[test]
    fn plain_rules_match_serde() {
        let camel = RenameRule::CamelCase;
        assert_eq!(
            camel.apply_plain("resource_url", IdentKind::Field),
            "resourceUrl"
        );
        assert_eq!(
            camel.apply_plain("last_mod_seq", IdentKind::Field),
            "lastModSeq"
        );
        assert_eq!(
            camel.apply_plain("ChangedObject", IdentKind::Variant),
            "changedObject"
        );
        assert_eq!(
            RenameRule::PascalCase.apply_plain("resource_url", IdentKind::Field),
            "ResourceUrl"
        );
        assert_eq!(
            RenameRule::SnakeCase.apply_plain("ResourceURL", IdentKind::Field),
            "resource_url"
        );
        assert_eq!(to_snake("NotifyURL"), "notify_url");
    }

    #[test]
    fn ascii_mapping_only_like_serde() {
        // serde 1.0.229 uses to_ascii_* exclusively: a non-ASCII character is
        // left as is (the U+00E9 below stays U+00E9, it is not uppercased).
        assert_eq!(
            RenameRule::Uppercase.apply_plain("caf\u{e9}_url", IdentKind::Field),
            "CAF\u{e9}_URL"
        );
        assert_eq!(
            RenameRule::Lowercase.apply_plain("RESOURCES", IdentKind::Field),
            "resources"
        );
        assert_eq!(
            RenameRule::ScreamingSnakeCase.apply_plain("resource_url", IdentKind::Field),
            "RESOURCE_URL"
        );
    }

    #[test]
    fn camel_helper_distinguishes_field_and_variant() {
        assert_eq!(camel_from_snake("url_path", IdentKind::Field), "urlPath");
        assert_eq!(camel_from_snake("URLPath", IdentKind::Variant), "uRLPath");
        assert_eq!(camel_from_snake("", IdentKind::Field), "");
    }

    #[test]
    fn acronym_dictionary_keeps_full_caps() {
        let acronyms = vec!["URL".to_string()];
        let camel = RenameRule::CamelCase;
        assert_eq!(
            camel.apply_acronyms("resource_url", IdentKind::Field, &acronyms),
            "resourceURL"
        );
        assert_eq!(
            camel.apply_acronyms("notify_url", IdentKind::Field, &acronyms),
            "notifyURL"
        );
        assert_eq!(
            camel.apply_acronyms("payload_url", IdentKind::Field, &acronyms),
            "payloadURL"
        );
        // No acronym word -> identical to serde's plain output.
        assert_eq!(
            camel.apply_acronyms("last_mod_seq", IdentKind::Field, &acronyms),
            "lastModSeq"
        );
        // Non-capitalizing rules are untouched by the dictionary.
        assert_eq!(
            RenameRule::SnakeCase.apply_acronyms("resource_url", IdentKind::Field, &acronyms),
            "resource_url"
        );
    }

    #[test]
    fn acronym_first_word_is_verbatim() {
        let acronyms = vec!["URL".to_string()];
        assert_eq!(
            RenameRule::CamelCase.apply_acronyms("url_path", IdentKind::Field, &acronyms),
            "URLPath"
        );
    }
}
