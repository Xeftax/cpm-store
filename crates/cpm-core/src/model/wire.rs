//! Wire-format mapping macros (JSON string <-> enum), one source of truth per
//! enumeration: the `Variant => "wire-literal"` table. No dependency, no I/O,
//! no unsafe.
//!
//! serde attributes plus `#[rest_json]` cover every mapping the container can
//! express (scope S); this module owns the residual they cannot request
//! (scope M), so the shape is written once instead of being re-stamped on each
//! type (see `.vibe/skills/serde-mapping-owner`):
//!
//! - `wire_enum` - string-mapped enumeration: declares the `enum` and generates
//!   `as_str`, `parse` (case-insensitive), `Display`, `Serialize`,
//!   `Deserialize` and the `WireParse` impl from the table. Open form: an
//!   unknown input keeps the original string in a catch-all variant, so profiles
//!   can extend the enumeration (REST-NMS Appendix H note, Appendix I). Total
//!   form: an unknown input falls back to one documented variant.
//! - `wire_sorted_map` - single-key map (`{"key": [ ... ]}`) whose entries are
//!   serialized in wire-name order, not in the `Ord` order of the variants
//!   (REST-NMS §5.3.2.4: the flag order is not preserved).
//! - `wire_kind_keyed` - body wrapped under a key derived from a kind field
//!   (`{"policyException": {...}}`), the wrapped root form
//!   (`{"requestError": {...}}`) being accepted on parse as well.
//!
//! Invariants kept by every expansion: the wire strings are exactly the table
//! literals, `parse` never panics, and a catch-all variant keeps the original
//! input byte for byte (no case folding, no backslash stripping).

// ==== Normalizers (passed to `wire_enum!` as `normalize:`) ====

/// Identity normalizer: the table literals are compared exactly as written.
pub(crate) fn identity(s: &str) -> &str {
    s
}

/// Strips leading backslashes, so that `\\Seen` (extracted spec text) and
/// `\Seen` (REST-NMS Appendix H) map to the same flag.
pub(crate) fn strip_leading_backslashes(s: &str) -> &str {
    s.trim_start_matches('\\')
}

// ==== WireParse — contract of the typed attribute accessors ====

/// A wire-mapped type that rebuilds itself from a raw attribute value.
///
/// The contract lets one generic accessor (`AttributeList::typed`) serve every
/// typed accessor of REST-NMS Appendix I: the accessor names the attribute and
/// the target type, this trait owns the parse. Total by construction - an input
/// outside the table lands in the catch-all variant (`wire_enum!`) or in the
/// documented default variant (hand-written enums) - so `parse_wire` never
/// panics.
pub(crate) trait WireParse {
    /// Parses a wire string into the domain value.
    fn parse_wire(s: &str) -> Self;
}

// ==== wire_enum! ====

/// String-mapped enumeration generated from a `Variant => "wire"` table.
///
/// Open form (`catch_all:`) - unknown input keeps its original string:
///
/// ```ignore
/// wire_enum! {
///     /// Doc of the enumeration.
///     pub enum Level {
///         /// Doc of the variant.
///         High => "high",
///     }
///     derives: [],
///     normalize: identity,
///     catch_all: pub Other(String),
/// }
/// ```
///
/// Total form (`unknown:`) - unknown input falls back to one variant:
///
/// ```ignore
/// wire_enum! {
///     pub enum Level { High => "high" }
///     derives: [],
///     normalize: identity,
///     unknown: Self::High,
/// }
/// ```
///
/// `normalize` is a `fn(&str) -> &str` applied to BOTH sides of the comparison,
/// so it must be idempotent on the table literals (see `strip_leading_backslashes`
/// and `identity`). `derives: []` adds the caller's extra derives after the
/// fixed `Debug, Clone, PartialEq, Eq, Hash`.
macro_rules! wire_enum {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident => $wire:literal ),* $(,)?
        }
        derives: [ $($extra:ident),* ],
        normalize: $norm:expr,
        catch_all: $(#[$cmeta:meta])* $cvis:vis $catch:ident ( String ) $(,)?
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash $(, $extra)*)]
        $vis enum $name {
            $( $(#[$vmeta])* $variant, )*
            $(#[$cmeta])* $catch(String),
        }

        impl $name {
            /// Wire form of the value: the table literal, or the original
            /// string for the catch-all variant.
            $vis fn as_str(&self) -> ::std::borrow::Cow<'_, str> {
                match self {
                    $( Self::$variant => ::std::borrow::Cow::Borrowed($wire), )*
                    Self::$catch(s) => ::std::borrow::Cow::Borrowed(s.as_str()),
                }
            }

            /// Case-insensitive parse of a wire string. A value outside the
            /// table keeps its original string in the catch-all variant, so
            /// this function is total over every input.
            $vis fn parse(s: &str) -> Self {
                let key: &str = ($norm)(s);
                $(
                    if ($norm)($wire).eq_ignore_ascii_case(key) {
                        return Self::$variant;
                    }
                )*
                Self::$catch(s.to_owned())
            }
        }

        impl super::wire::WireParse for $name {
            fn parse_wire(s: &str) -> Self {
                Self::parse(s)
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.write_str(&self.as_str())
            }
        }

        impl ::serde::Serialize for $name {
            fn serialize<S: ::serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::std::result::Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.as_str())
            }
        }

        impl<'de> ::serde::Deserialize<'de> for $name {
            fn deserialize<D: ::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::std::result::Result<Self, D::Error> {
                let s: String = ::serde::Deserialize::deserialize(deserializer)?;
                ::std::result::Result::Ok(Self::parse(&s))
            }
        }
    };
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident => $wire:literal ),* $(,)?
        }
        derives: [ $($extra:ident),* ],
        normalize: $norm:expr,
        unknown: $fallback:expr $(,)?
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash $(, $extra)*)]
        $vis enum $name {
            $( $(#[$vmeta])* $variant, )*
        }

        impl $name {
            /// Wire form of the value: the table literal.
            $vis fn as_str(&self) -> ::std::borrow::Cow<'_, str> {
                match self {
                    $( Self::$variant => ::std::borrow::Cow::Borrowed($wire), )*
                }
            }

            /// Case-insensitive parse of a wire string. Total: a value outside
            /// the table falls back to the documented default variant.
            $vis fn parse(s: &str) -> Self {
                let key: &str = ($norm)(s);
                $(
                    if ($norm)($wire).eq_ignore_ascii_case(key) {
                        return Self::$variant;
                    }
                )*
                $fallback
            }
        }

        impl super::wire::WireParse for $name {
            fn parse_wire(s: &str) -> Self {
                Self::parse(s)
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.write_str(&self.as_str())
            }
        }

        impl ::serde::Serialize for $name {
            fn serialize<S: ::serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::std::result::Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.as_str())
            }
        }

        impl<'de> ::serde::Deserialize<'de> for $name {
            fn deserialize<D: ::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::std::result::Result<Self, D::Error> {
                let s: String = ::serde::Deserialize::deserialize(deserializer)?;
                ::std::result::Result::Ok(Self::parse(&s))
            }
        }
    };
}

pub(crate) use wire_enum;

// ==== wire_sorted_map! ====

/// Single-key map serialized in wire-name order.
///
/// `sort_key` receives a `&&Elem` (the key of an entry of the `Vec<&Elem>`) and
/// returns an `Ord` value: sorting by wire name instead of by the `Ord` order of
/// the variants is a transformation no serde attribute can express.
macro_rules! wire_sorted_map {
    (
        $ty:ident { field: $field:ident, elem: $elem:ty, key: $json_key:literal },
        sort_key: $sort_key:expr $(,)?
    ) => {
        impl ::serde::Serialize for $ty {
            fn serialize<S: ::serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::std::result::Result<S::Ok, S::Error> {
                use ::serde::ser::SerializeMap;

                let mut items: ::std::vec::Vec<&$elem> = self.$field.iter().collect();
                items.sort_by_key($sort_key);
                let mut map = serializer.serialize_map(::std::option::Option::Some(1))?;
                map.serialize_entry($json_key, &items)?;
                map.end()
            }
        }
    };
}

pub(crate) use wire_sorted_map;

// ==== wire_kind_keyed! ====

/// Body wrapped under a key derived from a kind field.
///
/// The type provides the two inherent functions named by the invocation:
/// `wire_ref(&self)`, returning the borrowed body to serialize, and
/// `from_owned(kind, body)`, turning the raw JSON body found under a kind key
/// into the value (returning a `serde_json::Error` on a malformed body).
macro_rules! wire_kind_keyed {
    (
        $ty:ident, kind $kind_ty:ident select $sel:ident,
        table { $( $variant:ident => $key:literal ),* $(,)? },
        unwrap_root: $root:literal,
        wire_ref: $ref_fn:ident,
        from_owned: $from_fn:ident,
        error: $msg:literal $(,)?
    ) => {
        impl ::serde::Serialize for $ty {
            fn serialize<S: ::serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::std::result::Result<S::Ok, S::Error> {
                use ::serde::ser::SerializeMap;

                let mut map = serializer.serialize_map(::std::option::Option::Some(1))?;
                let key: &'static str = match self.$sel {
                    $( $kind_ty::$variant => $key, )*
                };
                map.serialize_entry(key, &self.$ref_fn())?;
                map.end()
            }
        }

        impl<'de> ::serde::Deserialize<'de> for $ty {
            fn deserialize<D: ::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::std::result::Result<Self, D::Error> {
                use ::serde::de::Error as _;

                let value =
                    <::serde_json::Value as ::serde::Deserialize>::deserialize(deserializer)?;
                // Both wire forms are accepted: embedded under the kind key, or
                // wrapped once under the root element of the resource.
                let inner = value.get($root).cloned().unwrap_or(value);
                $(
                    if let ::std::option::Option::Some(body) = inner.get($key) {
                        return $ty::$from_fn($kind_ty::$variant, body.clone())
                            .map_err(D::Error::custom);
                    }
                )*
                ::std::result::Result::Err(D::Error::custom($msg))
            }
        }
    };
}

pub(crate) use wire_kind_keyed;

// ==== Tests ====

// `wire_enum!` emits `impl super::wire::WireParse`, written for the sibling
// modules of `model/`; the tests below invoke it from a child module of this
// file, where `super` is this very module. Re-importing it here gives that path
// a `wire` to resolve to, and stays test-only so a normal build sees no unused
// import.
#[cfg(test)]
use crate::model::wire;

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;

    // ---- Local enumerations: one per shape the macros must keep ----

    wire_enum! {
        /// Open enumeration with a catch-all variant (profile-extensible).
        enum Open {
            /// Upper value.
            High => "high",
            /// Lower value.
            Low => "low",
        }
        derives: [PartialOrd, Ord],
        normalize: identity,
        catch_all: /// Anything outside the table, kept verbatim.
        pub Other(String),
    }

    wire_enum! {
        /// Total enumeration: no catch-all, an unknown input falls back.
        enum Total {
            /// Upper value.
            High => "high",
            /// Lower value.
            Low => "low",
        }
        derives: [],
        normalize: identity,
        unknown: Self::Low,
    }

    wire_enum! {
        /// Open enumeration whose wire strings carry a leading backslash.
        enum Flagged {
            /// Seen flag.
            Seen => "\\Seen",
        }
        derives: [],
        normalize: strip_leading_backslashes,
        catch_all: pub Keyword(String),
    }

    // ==== wire_enum! ====

    #[test]
    fn open_enum_round_trips_on_the_wire() {
        for (wire, value) in [("high", Open::High), ("low", Open::Low)] {
            assert_eq!(value.as_str(), wire);
            assert_eq!(Open::parse(wire), value);
            let json = serde_json::to_string(&value).unwrap();
            assert_eq!(json, serde_json::to_string(wire).unwrap());
            assert_eq!(serde_json::from_str::<Open>(&json).unwrap(), value);
            assert_eq!(value.to_string(), wire);
        }
    }

    #[test]
    fn open_enum_parse_is_case_insensitive() {
        assert_eq!(Open::parse("HIGH"), Open::High);
        assert_eq!(Open::parse("Low"), Open::Low);
    }

    #[test]
    fn open_enum_catch_all_keeps_the_original_string() {
        assert_eq!(Open::parse("Custom"), Open::Other("Custom".to_owned()));
        assert_eq!(Open::Other("MixedCase".to_owned()).as_str(), "MixedCase");
        let json = serde_json::to_string(&Open::Other("Odd".to_owned())).unwrap();
        let back: Open = serde_json::from_str(&json).unwrap();
        assert_eq!(back, Open::Other("Odd".to_owned()));
    }

    #[test]
    fn open_enum_normalize_strips_the_leading_backslash() {
        assert_eq!(Flagged::parse("\\Seen"), Flagged::Seen);
        assert_eq!(Flagged::parse("Seen"), Flagged::Seen);
        assert_eq!(Flagged::Seen.as_str(), "\\Seen");
        // The catch-all keeps the input verbatim, normalization included.
        assert_eq!(
            Flagged::parse("\\Custom"),
            Flagged::Keyword("\\Custom".to_owned())
        );
    }

    #[test]
    fn total_enum_falls_back_on_an_unknown_value() {
        assert_eq!(Total::parse("high"), Total::High);
        assert_eq!(Total::parse("unknown"), Total::Low);
        assert_eq!(Total::parse(""), Total::Low);
    }

    // ==== wire_kind_keyed! ====

    /// Kind of the local test value of `wire_kind_keyed!`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Kind {
        Policy,
        Service,
    }

    /// Value wrapped by the local test of `wire_kind_keyed!`.
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Wrapped {
        kind: Kind,
        code: u16,
    }

    /// Borrowed wire body of [`Wrapped`].
    #[derive(Serialize)]
    struct WrappedBodyRef<'a> {
        code: &'a u16,
    }

    /// Owned wire body of [`Wrapped`], for parsing.
    #[derive(Deserialize)]
    struct WrappedBody {
        code: u16,
    }

    impl Wrapped {
        fn wire_ref(&self) -> WrappedBodyRef<'_> {
            WrappedBodyRef { code: &self.code }
        }

        fn from_owned(kind: Kind, body: serde_json::Value) -> Result<Self, serde_json::Error> {
            let body: WrappedBody = serde_json::from_value(body)?;
            Ok(Self {
                kind,
                code: body.code,
            })
        }
    }

    wire_kind_keyed! {
        Wrapped, kind Kind select kind,
        table {
            Policy => "policyException",
            Service => "serviceException",
        },
        unwrap_root: "requestError",
        wire_ref: wire_ref,
        from_owned: from_owned,
        error: "expected policyException or serviceException"
    }

    #[test]
    fn kind_keyed_wraps_under_the_kind_key() {
        let value = Wrapped {
            kind: Kind::Policy,
            code: 7,
        };
        let json = serde_json::to_value(&value).unwrap();
        assert_eq!(json, serde_json::json!({"policyException": {"code": 7}}));
        let back: Wrapped = serde_json::from_value(json).unwrap();
        assert_eq!(back, value);
    }

    #[test]
    fn kind_keyed_accepts_the_wrapped_root_form() {
        let json = serde_json::json!({"requestError": {"serviceException": {"code": 3}}});
        let back: Wrapped = serde_json::from_value(json).unwrap();
        assert_eq!(
            back,
            Wrapped {
                kind: Kind::Service,
                code: 3
            }
        );
    }

    #[test]
    fn kind_keyed_rejects_a_body_without_a_kind_key() {
        let json = serde_json::json!({"code": 3});
        let err = serde_json::from_value::<Wrapped>(json).unwrap_err();
        assert!(err.to_string().contains("expected policyException"));
    }
}
