//! Storage change notifications (strict synchronization).
//!
//! `NmsEvent` / `NmsEventList` per REST-NMS §5.3.2 "Type: NmsEvent" / §5.3.2 "Type: NmsEventList", used by the
//! subscription/notification mechanism that strict synchronization relies on
//! (spec §5.5, §6.3.2). The `restartToken` applies to the box as a whole
//! (REST-NMS §5.1.4.3); `lastModSeq` handles reordering/duplication
//! (REST-NMS §5.1.4.4); `index` handles loss (REST-NMS §5.1.4.5).

use rest_json::rest_json;
use serde::{Deserialize, Serialize};

use super::attribute::AttributeList;
use super::flags::FlagList;
use super::imdn::ImdnList;

// ==== Event types (REST-NMS §5.3.2 "Type: NmsEvent"–§5.3.2 "Type: ResetBox") ====
/// `Link` — `common:Link` ([REST_NetAPI_Common]); `rel` values "folder" and
/// "nmsSubscription" are defined by REST-NMS §5.3.4.
#[rest_json]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub href: String,
    #[serde(default)]
    pub rel: Option<String>,
}

// ==== Shared change-event core (REST-NMS §5.3.2.27–§5.3.2.30) ====
/// Wire-level core of the four change events: REST-NMS §5.3.2.27
/// `DeletedObject`, §5.3.2.28 `DeletedFolder`, §5.3.2.29 `ChangedObject` and
/// §5.3.2.30 `ChangedFolder` define these two elements identically, so they are
/// written once here and composed into each payload instead of being re-stamped.
///
/// - `resourceURL` (xsd:anyURI, mandatory): URL of the changed resource;
/// - `lastModSeq` (xsd:unsignedLong, optional): last mod-sequence value
///   associated with the resource, i.e. the ordering key of REST-NMS §5.1.4.4
///   (a server supporting strict synchronization MUST provide it).
///
/// The core is held as `#[serde(flatten)] pub core: ChangeCore`, which is
/// wire-transparent: no `core` key ever reaches the JSON, the payload serializes
/// as one flat object (`resourceURL` / `lastModSeq` next to its own elements)
/// exactly as §5.3.2.27–§5.3.2.30 describe it.
#[rest_json(acronyms("URL"))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeCore {
    /// URL of the changed, deleted or expired resource (`resourceURL`,
    /// mandatory in §5.3.2.27–§5.3.2.30).
    pub resource_url: String,
    /// Last mod-sequence value of the resource (`lastModSeq`, optional in
    /// §5.3.2.27–§5.3.2.30), the ordering key of REST-NMS §5.1.4.4.
    #[serde(default, deserialize_with = "super::de_u64_or_str")]
    pub last_mod_seq: Option<u64>,
}

// ---- event_with_core! ----

/// Declares a change event as the composition of the shared [`ChangeCore`] and
/// the payload's own elements: the struct (core held under `#[serde(flatten)]`),
/// the `new(core, ...)` constructor, and `Deref<Target = ChangeCore>` so that
/// `event.resource_url` / `event.last_mod_seq` read without `.core.`.
///
/// The macro stamps the per-payload boilerplate only: the extras stay literal
/// fields of the event, while the wire rule of the shared elements
/// (`resourceURL` acronym, `lastModSeq` optionality and `de_u64_or_str`) is
/// declared once, on [`ChangeCore`].
macro_rules! event_with_core {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident {
            $( $(#[$fmeta:meta])* $fname:ident : $fty:ty ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[rest_json(acronyms("URL"))]
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        $vis struct $name {
            $( $(#[$fmeta])* $fname: $fty, )*
            /// Elements shared by the four change events (REST-NMS §5.3.2.27–§5.3.2.30),
            /// merged into this payload's JSON object.
            #[serde(flatten)]
            pub core: ChangeCore,
        }

        impl $name {
            /// Builds the payload from the shared [`ChangeCore`] and its own elements.
            $vis fn new(core: ChangeCore $(, $fname: $fty)*) -> Self {
                Self { core $(, $fname)* }
            }
        }

        impl ::std::ops::Deref for $name {
            type Target = ChangeCore;

            fn deref(&self) -> &ChangeCore {
                &self.core
            }
        }
    };
}

// ==== Change events (REST-NMS §5.3.2.27–§5.3.2.30) ====
event_with_core! {
    /// An object that has been deleted or expired — REST-NMS §5.3.2.27.
    pub struct DeletedObject {
        #[serde(default)]
        attributes: Option<AttributeList>,
        correlation_id: Option<String>,
        correlation_tag: Option<String>,
    }
}

event_with_core! {
    /// A folder that has been deleted or expired — REST-NMS §5.3.2.28.
    pub struct DeletedFolder {}
}

event_with_core! {
    /// A new or changed object — REST-NMS §5.3.2.29. Object creation is reported
    /// with a `changedObject` event (REST-NMS §5.3.2 "Type: NmsEvent").
    pub struct ChangedObject {
        parent_folder: String,
        flags: FlagList,
        imdns: Option<ImdnList>,
        attributes: Option<AttributeList>,
        correlation_id: Option<String>,
        correlation_tag: Option<String>,
    }
}

event_with_core! {
    /// A new or changed folder — REST-NMS §5.3.2.30.
    pub struct ChangedFolder {
        parent_folder: String,
        name: String,
    }
}

/// Box reset — REST-NMS §5.3.2 "Type: ResetBox" (empty type; the client MUST re-run a
/// first-time sync, REST-NMS §5.1.4.2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetBox;

/// `NmsEvent` — REST-NMS §5.3.2 "Type: NmsEvent". XSD "choice": exactly one variant.
/// Serialized as an externally tagged object, e.g. `{"changedObject": {...}}`.
#[rest_json]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NmsEvent {
    DeletedObject(DeletedObject),
    DeletedFolder(DeletedFolder),
    ExpiredObject(DeletedObject),
    ExpiredFolder(DeletedFolder),
    ChangedObject(ChangedObject),
    ChangedFolder(ChangedFolder),
    ResetBox(ResetBox),
}

// ==== Event list (REST-NMS §5.3.2 "Type: NmsEventList") ====
/// `NmsEventList` — REST-NMS §5.3.2 "Type: NmsEventList" (JSON root element `nmsEventList`),
/// body of notification requests (spec §7.3.1.2).
#[rest_json(default)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NmsEventList {
    #[serde(deserialize_with = "super::one_or_many")]
    pub nms_event: Vec<NmsEvent>,
    pub callback_data: Option<String>,
    /// Index of this notification list in the subscription (REST-NMS §5.1.4.5).
    #[serde(deserialize_with = "super::de_u64_or_str")]
    pub index: Option<u64>,
    /// Restart token representing the point after the notified change(s)
    /// (REST-NMS §5.1.4.3).
    pub restart_token: Option<String>,
    pub link: Option<Vec<Link>>,
}

/// Root element `nmsEventList` wrapping an [`NmsEventList`].
#[rest_json]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NmsEventListEnvelope {
    pub nms_event_list: NmsEventList,
}

// ==== Tests ====
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nms_event_choice_serializes_as_external_tag() {
        // REST-NMS §5.3.2 "Type: NmsEvent" XSD choice -> {"changedObject": {...}}.
        let ev = NmsEvent::ChangedObject(ChangedObject::new(
            ChangeCore {
                resource_url: "http://s/objects/o1".into(),
                last_mod_seq: Some(9),
            },
            "http://s/folders/f1".into(),
            FlagList::new(),
            None,
            None,
            None,
            None,
        ));
        let v = serde_json::to_value(&ev).unwrap();
        assert!(v.get("changedObject").is_some());
        let back: NmsEvent = serde_json::from_value(v).unwrap();
        assert_eq!(back, ev);
    }

    #[test]
    fn nms_event_list_json_round_trip() {
        let v = serde_json::json!({"nmsEventList": {
            "nmsEvent": [
                {"changedObject": {
                    "parentFolder": "http://s/folders/f1",
                    "flags": {"flag": ["\\Seen"]},
                    "resourceURL": "http://s/objects/o1",
                    "lastModSeq": 9
                }},
                {"deletedFolder": {"resourceURL": "http://s/folders/f2", "lastModSeq": 10}}
            ],
            "index": 3,
            "restartToken": "rt-abc"
        }});
        let env: NmsEventListEnvelope = serde_json::from_value(v).unwrap();
        assert_eq!(env.nms_event_list.nms_event.len(), 2);
        assert_eq!(env.nms_event_list.index, Some(3));
        assert_eq!(env.nms_event_list.restart_token.as_deref(), Some("rt-abc"));
        let v1 = serde_json::to_value(&env).unwrap();
        let env2: NmsEventListEnvelope = serde_json::from_value(v1.clone()).unwrap();
        assert_eq!(serde_json::to_value(&env2).unwrap(), v1);
    }

    #[test]
    fn shared_core_is_wire_transparent() {
        // REST-NMS §5.3.2.30: the payload is ONE flat object -- `parentFolder`,
        // `resourceURL` and `name` side by side -- so `#[serde(flatten)]` must
        // leave no `core` key on the wire and must read the same object back.
        let ev = ChangedFolder::new(
            ChangeCore {
                resource_url: "http://s/folders/f2".into(),
                last_mod_seq: Some(11),
            },
            "http://s/folders/f1".into(),
            "archive".into(),
        );
        let v = serde_json::to_value(&ev).unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "parentFolder": "http://s/folders/f1",
                "resourceURL": "http://s/folders/f2",
                "name": "archive",
                "lastModSeq": 11
            })
        );
        assert!(v.get("core").is_none());
        // Deref: the core is read through the payload, without `.core.`.
        assert_eq!(ev.resource_url, "http://s/folders/f2");
        assert_eq!(ev.last_mod_seq, Some(11));
        let back: ChangedFolder = serde_json::from_value(v).unwrap();
        assert_eq!(back, ev);
    }

    #[test]
    fn optional_payload_elements_are_still_omitted() {
        // `#[rest_json]` policy of a composed payload: the policy must reach the
        // fields generated by `event_with_core!` too, so an element the spec marks
        // optional (REST-NMS §5.3.2.27) is omitted when `None`, never `null`.
        let v = serde_json::to_value(DeletedObject::new(
            ChangeCore {
                resource_url: "http://s/objects/o2".into(),
                last_mod_seq: None,
            },
            None,
            None,
            None,
        ))
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({ "resourceURL": "http://s/objects/o2" })
        );
    }
}
