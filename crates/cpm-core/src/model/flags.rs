//! Metadata flags.
//!
//! Flags per spec §5.6 ([CPM-REST] "Metadata Structure"); the flag name strings
//! are defined by REST-NMS Appendix H "Flag Names Table" (normative) and §5.3.2.3
//! "Type: Flag". Flag names are **case-insensitive** (REST-NMS §5.3.2.4) and
//! deployments MAY support additional strings (REST-NMS Appendix H note), e.g.
//! the non-CPM object flags following the `$CPM_*` template of spec §5.3.9.2.

use std::collections::BTreeSet;
use std::ops::{Deref, DerefMut};

use rest_json::rest_json;
use serde::Deserialize;

use super::wire::strip_leading_backslashes;
use super::{cpm_wire, wire_enum, wire_sorted_map};

// ==== 1. MetadataFlag — REST-NMS Appendix H "Flag Names Table" ====

wire_enum! {
    /// A metadata flag associated with an object or folder (spec §5.6).
    pub enum MetadataFlag {
        /// `\\Seen` — message has been read (spec §5.6).
        Seen => "\\Seen",
        /// `\\Answered` — message has been answered (spec §5.6).
        Answered => "\\Answered",
        /// `\\Flagged` — message is flagged for urgent/special attention (spec §5.6).
        Flagged => "\\Flagged",
        /// `\\Deleted` — marked for removal by a later EXPUNGE (spec §5.6).
        Deleted => "\\Deleted",
        /// `\\Draft` — composition not completed (spec §5.6).
        Draft => "\\Draft",
        /// `\\Recent` — recently arrived in this mailbox (spec §5.6).
        Recent => "\\Recent",
        /// `$MDNSent` — a disposition notification has been sent (REST-NMS Appendix H).
        MdnSent => "$MDNSent",
        /// `$Forwarded` — message has been forwarded (spec §5.6).
        Forwarded => "$Forwarded",
        /// `\\read-report-sent` — a read receipt has been sent (spec §5.6).
        ReadReportSent => "\\read-report-sent",
        /// `Archived` — message is archived (spec §5.6).
        Archived => "Archived",
    }
    // `Ord`/`PartialOrd` are kept: the flags are a set key (REST-NMS §5.3.2.4).
    derives: [PartialOrd, Ord],
    // Leading backslashes are ignored, so a name carrying them (`\\Seen` in
    // extracted spec text) still maps to `Seen`.
    normalize: strip_leading_backslashes,
    catch_all:
    /// Any other flag string, e.g. `$CPM_VVM` or `$CPM_CallLog_EnCall`
    /// (non-CPM object flag template, spec §5.3.9.2), kept verbatim.
    pub Keyword(String),
}

// ==== 2. FlagList — REST-NMS §5.3.2.4 "Type: FlagList" ====

cpm_wire! {
    /// `FlagList` — REST-NMS §5.3.2.4 "Type: FlagList".
    ///
    /// JSON shape: `{"flag": ["\\Seen", "\\Flagged"]}`. Duplicates are ignored and
    /// order is not preserved (REST-NMS §5.3.2.4), hence the `BTreeSet`.
    ///
    /// Named struct (not a newtype): the field name is already the wire key
    /// (`flag`), so the policy renames nothing; its `BTreeSet<` rule covers the
    /// single-element form on parse. `Deref`/`DerefMut<Target = BTreeSet<MetadataFlag>>`
    /// generate `contains/insert/remove/len/iter/is_empty/...` — no insertion
    /// invariant to protect here (unlike `AttributeList`, REST-NMS §5.3.2.6), so
    /// DerefMut is safe: the BTreeSet itself preserves uniqueness.
    #[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
    pub struct FlagList {
        flag: BTreeSet<MetadataFlag>,
    }
}

// ---- Construction: From (idiomatic conversion, .into()) + new (explicit call) ----

impl From<BTreeSet<MetadataFlag>> for FlagList {
    fn from(flag: BTreeSet<MetadataFlag>) -> Self {
        Self { flag }
    }
}

impl FlagList {
    pub fn new() -> Self {
        Self::default()
    }
}

impl FromIterator<MetadataFlag> for FlagList {
    fn from_iter<I: IntoIterator<Item = MetadataFlag>>(iter: I) -> Self {
        Self {
            flag: iter.into_iter().collect(),
        }
    }
}

// ---- Set access via Deref/DerefMut (generated API, no manual delegations) ----

impl Deref for FlagList {
    type Target = BTreeSet<MetadataFlag>;
    fn deref(&self) -> &Self::Target {
        &self.flag
    }
}

impl DerefMut for FlagList {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.flag
    }
}

// ---- Business logic ----

impl FlagList {
    /// True when the flag starts with the non-CPM object template prefix
    /// `$CPM_` (spec §5.3.9.2).
    pub fn has_cpm_prefixed_flag(&self) -> bool {
        self.flag
            .iter()
            .any(|f: &MetadataFlag| matches!(f, MetadataFlag::Keyword(k) if k.starts_with("$CPM_")))
    }
}

// ---- Serialization: one key, entries sorted by wire name ----

// The order is not preserved on the wire (REST-NMS §5.3.2.4), so the flags are
// written sorted by flag name rather than in the `Ord` order of the variants.
wire_sorted_map!(
    FlagList { field: flag, elem: MetadataFlag, key: "flag" },
    sort_key: |f: &&MetadataFlag| f.as_str().into_owned()
);

// ==== 3. Tests ====

#[cfg(test)]
mod tests {
    use super::*;

    /// Every flag that spec §5.6 SHALL support must round-trip through its
    /// wire string (covers the "supported Flags" SCR of docs/conformance.md).
    #[test]
    fn all_spec_flags_round_trip() {
        let expected = [
            ("\\Seen", MetadataFlag::Seen),
            ("\\Answered", MetadataFlag::Answered),
            ("\\Flagged", MetadataFlag::Flagged),
            ("\\Deleted", MetadataFlag::Deleted),
            ("\\Draft", MetadataFlag::Draft),
            ("\\Recent", MetadataFlag::Recent),
            ("$Forwarded", MetadataFlag::Forwarded),
            ("\\read-report-sent", MetadataFlag::ReadReportSent),
            ("Archived", MetadataFlag::Archived),
            ("$MDNSent", MetadataFlag::MdnSent),
        ];
        for (wire, flag) in expected {
            assert_eq!(MetadataFlag::parse(wire), flag, "parse {wire}");
            assert_eq!(flag.as_str(), wire, "as_str {wire}");
            let json = serde_json::to_string(&flag).unwrap();
            assert_eq!(json, serde_json::to_string(wire).unwrap());
            let back: MetadataFlag = serde_json::from_str(&json).unwrap();
            assert_eq!(back, flag);
        }
    }

    #[test]
    fn flag_names_are_case_insensitive() {
        // Flag names are case-insensitive (REST-NMS §5.3.2.4).
        assert_eq!(MetadataFlag::parse("\\SEEN"), MetadataFlag::Seen);
        assert_eq!(MetadataFlag::parse("$forwarded"), MetadataFlag::Forwarded);
        assert_eq!(MetadataFlag::parse("ARCHIVED"), MetadataFlag::Archived);
    }

    #[test]
    fn non_cpm_template_flags_become_keywords() {
        // Non-CPM object flags follow the "$CPM_*" template (spec §5.3.9.2).
        assert_eq!(
            MetadataFlag::parse("$CPM_CallLog_EnCall"),
            MetadataFlag::Keyword("$CPM_CallLog_EnCall".to_owned())
        );
        let mut set = FlagList::new();
        set.insert(MetadataFlag::parse("$CPM_VVM"));
        assert!(set.has_cpm_prefixed_flag());
    }

    #[test]
    fn flag_list_json_shape() {
        // JSON shape of REST-NMS §5.3.2.4: {"flag": [...]}.
        let mut set = FlagList::new();
        set.insert(MetadataFlag::Seen);
        set.insert(MetadataFlag::Flagged);
        let v = serde_json::to_value(&set).unwrap();
        assert_eq!(v, serde_json::json!({"flag": ["\\Flagged", "\\Seen"]}));
        let back: FlagList = serde_json::from_value(v).unwrap();
        assert!(back.contains(&MetadataFlag::Seen));
        assert!(back.contains(&MetadataFlag::Flagged));
    }

    #[test]
    fn flag_list_accepts_a_bare_element() {
        // The `BTreeSet<` rule of the `cpm_wire!` policy (formerly a manual
        // `one_or_many_set` on the field): a single flag may arrive as a bare
        // string instead of an array (XML-to-JSON rules of
        // [REST_NetAPI_Common]).
        let back: FlagList = serde_json::from_value(serde_json::json!({"flag": "\\Seen"})).unwrap();
        assert_eq!(back.len(), 1);
        assert!(back.contains(&MetadataFlag::Seen));

        // An absent `flag` key still parses to an empty list (emitted default).
        let back: FlagList = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(back.is_empty());
    }

    #[test]
    fn deref_generates_set_api() {
        let mut set = FlagList::from_iter([
            MetadataFlag::Seen,
            MetadataFlag::Flagged,
            MetadataFlag::Seen,
        ]);
        // BTreeSet methods available without writing them by hand:
        assert_eq!(set.len(), 2); // duplicate ignored (REST-NMS §5.3.2.4)
        assert!(!set.is_empty());
        assert!(set.contains(&MetadataFlag::Seen));
        assert!(set.remove(&MetadataFlag::Seen));
        assert!(!set.contains(&MetadataFlag::Seen));
        assert_eq!(set.iter().count(), 1);
    }
}
