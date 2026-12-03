//! CPM object kinds and the typed attribute enumerations they derive from.
//!
//! - `MessageContext` is the `Message-Context` attribute enumeration of
//!   REST-NMS Appendix I (at least "voice-message", "video-message",
//!   "fax-message", "pager-message", "multimedia-message", "text-message",
//!   "none"; case-insensitive; profiles may define others). [CPM-REST] adds
//!   "chat-message" (Appendices D/F), "file-message" (§5.3.2), "group-state-message"
//!   (annex G) and "imdn-message" (§5.3.10).
//! - `CpmObjectKind` classifies an [`NmsObject`](super::object::NmsObject) per
//!   the object kinds of spec §5.3.1–§5.3.10 and the non-CPM flag template of
//!   §5.3.9.2.

use serde::{Deserialize, Serialize};

use super::attribute::AttributeList;
use super::flags::{FlagList, MetadataFlag};
use super::object::NmsObject;
use super::wire::identity;
use super::wire_enum;

// ==== MessageContext — REST-NMS Appendix I ====
wire_enum! {
    /// Value of the `Message-Context` attribute (REST-NMS Appendix I; CPM-REST
    /// §5.3.2/§5.3.10 and Appendices C–H). Case-insensitive.
    pub enum MessageContext {
        VoiceMessage => "voice-message",
        VideoMessage => "video-message",
        FaxMessage => "fax-message",
        /// SMS (REST-NMS Appendix I).
        PagerMessage => "pager-message",
        /// MMS (REST-NMS Appendix I).
        MultimediaMessage => "multimedia-message",
        /// Email (REST-NMS Appendix I).
        TextMessage => "text-message",
        /// CPM chat message (CPM-REST Appendices D/F).
        ChatMessage => "chat-message",
        /// File transfer history object — MUST be "file-message" (spec §5.3.2).
        FileMessage => "file-message",
        /// Group state object (spec annex G).
        GroupStateMessage => "group-state-message",
        /// IMDN object — MUST be "imdn-message" (spec §5.3.10).
        ImdnMessage => "imdn-message",
        None => "none",
    }
    // No extra derive: the enumeration is only compared and hashed.
    derives: [],
    normalize: identity,
    catch_all:
    /// Profile-defined value (REST-NMS Appendix I: "Other values may be
    /// defined by profiles or other standards"), kept verbatim.
    pub Other(String),
}

// ==== Direction — REST-NMS Appendix I ====
/// Value of the `Direction` attribute (REST-NMS Appendix I: "In" for incoming
/// traffic, "Out" for traffic outgoing from the CPM User — mapping table of
/// spec §5.3.1.2). Case-insensitive in practice.
///
/// Wire mapping: serde attributes only (scope S). The derive serializes the
/// variant name, which is the wire spelling (`In` / `Out`), and
/// `#[serde(from = "String")]` routes the parse through [`Direction::parse`] so
/// the case-insensitive acceptance of the attribute is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String")]
pub enum Direction {
    In,
    Out,
}

// ---- Wire conversions (scope S): serde route + typed accessor contract ----

impl From<String> for Direction {
    fn from(s: String) -> Self {
        Self::parse(&s)
    }
}

impl Direction {
    /// Wire form of the value (REST-NMS Appendix I: `"In"` / `"Out"`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::In => "In",
            Self::Out => "Out",
        }
    }

    /// Total parse of a wire value: `"out"` in any case is [`Direction::Out`],
    /// every other input is [`Direction::In`], the default direction of the
    /// attribute (REST-NMS Appendix I, mapping table of spec §5.3.1.2).
    pub fn parse(s: &str) -> Self {
        if s.eq_ignore_ascii_case("out") {
            Self::Out
        } else {
            Self::In
        }
    }
}

// Scope S type, so no `wire_enum!` to generate it: the accessor contract is
// implemented by hand next to the type it serves.
impl super::wire::WireParse for Direction {
    fn parse_wire(s: &str) -> Self {
        Self::parse(s)
    }
}

// ==== CpmObjectKind — classification des objets (spec §5.3) ====
/// The kind of a CPM storage object — spec §5.3.1 (message object), §5.3.2
/// (file transfer history), §5.3.3 (session info), §5.3.4 (group state),
/// §5.3.5 (stand-alone media), §5.3.9 (non-CPM objects, call log), §5.3.10
/// (IMDN).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CpmObjectKind {
    /// Message object (spec §5.3.1) — the default kind.
    Message,
    /// File transfer history object (spec §5.3.2).
    FileTransferHistory,
    /// Session info object (spec §5.3.3).
    SessionInfo,
    /// Group state object (spec §5.3.4).
    GroupState,
    /// Stand-alone media object (spec §5.3.5).
    StandaloneMedia,
    /// IMDN object, i.e. a disposition notification stored as a message object
    /// with no payload (spec §5.3.10).
    Imdn,
    /// Call log object (spec §5.3.9.3, flag `$CPM_CallLog_*` per §5.3.9.2).
    CallLog,
    /// Other non-CPM object (spec §5.3.9.2, any other `$CPM_*` flag).
    NonCpm,
    /// No normative marker over the REST binding.
    Unknown,
}

impl NmsObject {
    /// Classifies the object per spec §5.3.
    ///
    /// Normative markers available over the REST binding: the `Message-Context`
    /// attribute (file-message §5.3.2, imdn-message §5.3.10, group-state-message
    /// annex G) and the `$CPM_*` non-CPM flags (§5.3.9.2). Session info (§5.3.3)
    /// and stand-alone media (§5.3.5) objects carry no machine-readable marker
    /// in the REST binding and are reported as [`CpmObjectKind::Message`].
    pub fn cpm_kind(&self) -> CpmObjectKind {
        cpm_kind(&self.attributes, &self.flags)
    }
}

/// Classification logic shared by [`NmsObject::cpm_kind`].
pub(crate) fn cpm_kind(attributes: &AttributeList, flags: &FlagList) -> CpmObjectKind {
    // Non-CPM object flags take precedence: they identify the object without
    // opening it (spec §5.3.9.2).
    if flags.iter().any(|f: &MetadataFlag| match f {
        MetadataFlag::Keyword(k) => k.to_ascii_lowercase().starts_with("$cpm_calllog"),
        _ => false,
    }) {
        return CpmObjectKind::CallLog;
    }
    if flags.has_cpm_prefixed_flag() {
        return CpmObjectKind::NonCpm;
    }
    // Arms follow the declaration order of `CpmObjectKind`, and the default
    // `Message` kind (spec §5.3.1) is spelled out over every context without a
    // normative marker: a new `MessageContext` then fails to compile instead of
    // silently landing in the default.
    match attributes.message_context() {
        Some(
            MessageContext::VoiceMessage
            | MessageContext::VideoMessage
            | MessageContext::FaxMessage
            | MessageContext::PagerMessage
            | MessageContext::MultimediaMessage
            | MessageContext::TextMessage
            | MessageContext::ChatMessage
            | MessageContext::None
            | MessageContext::Other(_),
        )
        | None => CpmObjectKind::Message,
        Some(MessageContext::FileMessage) => CpmObjectKind::FileTransferHistory,
        Some(MessageContext::GroupStateMessage) => CpmObjectKind::GroupState,
        Some(MessageContext::ImdnMessage) => CpmObjectKind::Imdn,
    }
}

// ==== Tests ====
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::attribute::Attribute;

    fn attrs(pairs: &[(&str, &str)]) -> AttributeList {
        AttributeList::from(
            pairs
                .iter()
                .map(|(n, v): &(&str, &str)| Attribute::new(*n, vec![(*v).to_owned()]))
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn message_context_round_trip() {
        for wire in [
            "voice-message",
            "video-message",
            "fax-message",
            "pager-message",
            "multimedia-message",
            "text-message",
            "none",
            "chat-message",
            "file-message",
            "group-state-message",
            "imdn-message",
        ] {
            let mc = MessageContext::parse(wire);
            assert_eq!(mc.as_str(), wire);
            let json = serde_json::to_string(&mc).unwrap();
            assert_eq!(serde_json::from_str::<MessageContext>(&json).unwrap(), mc);
        }
        // Case-insensitive (REST-NMS Appendix I).
        assert_eq!(
            MessageContext::parse("Multimedia-Message"),
            MessageContext::MultimediaMessage
        );
        // Profile-defined value.
        assert_eq!(
            MessageContext::parse("custom-thing"),
            MessageContext::Other("custom-thing".to_owned())
        );
    }

    #[test]
    fn direction_wire_mapping_keeps_its_spelling() {
        // Scope S: the derive serializes the variant name, which is the wire
        // spelling, and `serde(from = "String")` keeps the parse
        // case-insensitive with `In` as the default (REST-NMS Appendix I).
        assert_eq!(Direction::In.as_str(), "In");
        assert_eq!(serde_json::to_string(&Direction::Out).unwrap(), "\"Out\"");
        assert_eq!(
            serde_json::from_str::<Direction>("\"in\"").unwrap(),
            Direction::In
        );
        assert_eq!(
            serde_json::from_str::<Direction>("\"OUT\"").unwrap(),
            Direction::Out
        );
        assert_eq!(
            serde_json::from_str::<Direction>("\"sideways\"").unwrap(),
            Direction::In
        );
    }

    #[test]
    fn kind_from_message_context() {
        let empty = FlagList::new();
        assert_eq!(
            cpm_kind(&attrs(&[("Message-Context", "file-message")]), &empty),
            CpmObjectKind::FileTransferHistory
        );
        assert_eq!(
            cpm_kind(&attrs(&[("Message-Context", "imdn-message")]), &empty),
            CpmObjectKind::Imdn
        );
        assert_eq!(
            cpm_kind(
                &attrs(&[("Message-Context", "group-state-message")]),
                &empty
            ),
            CpmObjectKind::GroupState
        );
        assert_eq!(
            cpm_kind(&attrs(&[("Message-Context", "multimedia-message")]), &empty),
            CpmObjectKind::Message
        );
        assert_eq!(
            cpm_kind(&AttributeList::default(), &empty),
            CpmObjectKind::Message
        );
    }

    #[test]
    fn kind_from_non_cpm_flags() {
        // Non-CPM flag template "$CPM_*" (spec §5.3.9.2).
        let mut call_log = FlagList::new();
        call_log.insert(MetadataFlag::parse("$CPM_CallLog_EnCall"));
        assert_eq!(
            cpm_kind(&attrs(&[("Message-Context", "chat-message")]), &call_log),
            CpmObjectKind::CallLog
        );
        let mut vvm = FlagList::new();
        vvm.insert(MetadataFlag::parse("$CPM_VVM"));
        assert_eq!(
            cpm_kind(&AttributeList::default(), &vvm),
            CpmObjectKind::NonCpm
        );
    }
}
