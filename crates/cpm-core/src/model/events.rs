//! Storage change notifications (strict synchronization).
//!
//! `NmsEvent` / `NmsEventList` per REST-NMS §5.3.2 "Type: NmsEvent" / §5.3.2 "Type: NmsEventList", used by the
//! subscription/notification mechanism that strict synchronization relies on
//! (spec §5.5, §6.3.2). The `restartToken` applies to the box as a whole
//! (REST-NMS §5.1.4.3); `lastModSeq` handles reordering/duplication
//! (REST-NMS §5.1.4.4); `index` handles loss (REST-NMS §5.1.4.5).
//!
//! The four change payloads (§5.3.2.27–§5.3.2.30) are composed from three
//! wire bricks: [`ChangeCore`], [`ObjectDelta`] and [`ParentFolder`]. Each brick
//! is one struct holding the elements the spec sections define identically, and
//! each payload holds its bricks under `#[serde(flatten)]`, so the JSON stays
//! the single flat object the spec describes.

use rest_json::rest_json;
use serde::{Deserialize, Serialize};

use super::attribute::AttributeList;
use super::cpm_wire;
use super::flags::FlagList;
use super::imdn::ImdnList;

// ==== Event types (REST-NMS §5.3.2 "Type: NmsEvent"–§5.3.2 "Type: ResetBox") ====
cpm_wire! {
    /// `Link` — `common:Link` ([REST_NetAPI_Common]); `rel` values "folder" and
    /// "nmsSubscription" are defined by REST-NMS §5.3.4.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Link {
        pub href: String,
        pub rel: Option<String>,
    }
}

// ==== Wire bricks of the change events (REST-NMS §5.3.2.27–§5.3.2.30) ====
cpm_wire! {
    /// `resourceURL` + `lastModSeq`, the two elements REST-NMS §5.3.2.27
    /// `DeletedObject`, §5.3.2.28 `DeletedFolder`, §5.3.2.29 `ChangedObject` and
    /// §5.3.2.30 `ChangedFolder` define identically. Written once here and
    /// composed into each payload instead of being re-stamped.
    ///
    /// - `resourceURL` (xsd:anyURI, mandatory): URL of the changed resource;
    /// - `lastModSeq` (xsd:unsignedLong, optional): last mod-sequence value
    ///   associated with the resource, i.e. the ordering key of REST-NMS §5.1.4.4
    ///   (a server supporting strict synchronization MUST provide it).
    ///
    /// The wire policy lives on this struct (the `cpm_wire!` alias: `URL`
    /// acronym + the `de_u64_or_str` rule of the extracted examples), so it
    /// applies to every payload that flattens it.
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ChangeCore {
        /// URL of the changed, deleted or expired resource (`resourceURL`,
        /// mandatory in §5.3.2.27–§5.3.2.30).
        pub resource_url: String,
        /// Last mod-sequence value of the resource (`lastModSeq`, optional in
        /// §5.3.2.27–§5.3.2.30), the ordering key of REST-NMS §5.1.4.4.
        pub last_mod_seq: Option<u64>,
    }
}

cpm_wire! {
    /// `attributes` + `correlationId` + `correlationTag`, the object-level elements
    /// REST-NMS §5.3.2.27 `DeletedObject` and §5.3.2.29 `ChangedObject` define
    /// identically: the delta between the stored object and the notification.
    ///
    /// All three are optional in both sections, hence `Option`: an absent key
    /// parses to `None` implicitly (serde 1.0.229), even under `flatten`; a
    /// `de_with` rule emits its own `default` when the container has none.
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ObjectDelta {
        /// NMS attributes of the object (`attributes`, REST-NMS §5.3.2.6).
        pub attributes: Option<AttributeList>,
        /// Correlation identifier of the change (`correlationId`, optional in
        /// §5.3.2.27/§5.3.2.29).
        pub correlation_id: Option<String>,
        /// Correlation tag of the change (`correlationTag`, optional in
        /// §5.3.2.27/§5.3.2.29).
        pub correlation_tag: Option<String>,
    }
}

cpm_wire! {
    /// `parentFolder` — the single element REST-NMS §5.3.2.29 `ChangedObject` and
    /// §5.3.2.30 `ChangedFolder` define identically: the URL (xsd:anyURI,
    /// mandatory) of the parent folder of the changed resource.
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ParentFolder {
        /// URL of the parent folder (`parentFolder`, mandatory in §5.3.2.29/§5.3.2.30).
        pub parent_folder: String,
    }
}

// ==== Change events (REST-NMS §5.3.2.27–§5.3.2.30) ====
cpm_wire! {
    /// An object that has been deleted or expired — REST-NMS §5.3.2.27.
    ///
    /// Composed of [`ChangeCore`] and [`ObjectDelta`], both flattened: the JSON is
    /// one flat object (`resourceURL`, `lastModSeq`, `attributes`, `correlationId`,
    /// `correlationTag`), never `{"core": ...}` / `{"delta": ...}`.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct DeletedObject {
        /// Elements shared by the four change events (REST-NMS §5.3.2.27–§5.3.2.30).
        #[serde(flatten)]
        pub core: ChangeCore,
        /// Object-level change elements (REST-NMS §5.3.2.27/§5.3.2.29).
        #[serde(flatten)]
        pub delta: ObjectDelta,
    }
}

cpm_wire! {
    /// A folder that has been deleted or expired — REST-NMS §5.3.2.28.
    ///
    /// Composed of [`ChangeCore`] only, flattened: `{"resourceURL": ..., "lastModSeq": ...}`.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct DeletedFolder {
        /// Elements shared by the four change events (REST-NMS §5.3.2.27–§5.3.2.30).
        #[serde(flatten)]
        pub core: ChangeCore,
    }
}

cpm_wire! {
    /// A new or changed object — REST-NMS §5.3.2.29. Object creation is reported
    /// with a `changedObject` event (REST-NMS §5.3.2 "Type: NmsEvent").
    ///
    /// Composed of [`ChangeCore`], [`ObjectDelta`] and [`ParentFolder`], all
    /// flattened, plus the payload's own `flags` and `imdns`: the JSON is one flat
    /// object, with no `core` / `delta` / `folder` key.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ChangedObject {
        /// Elements shared by the four change events (REST-NMS §5.3.2.27–§5.3.2.30).
        #[serde(flatten)]
        pub core: ChangeCore,
        /// Object-level change elements (REST-NMS §5.3.2.27/§5.3.2.29).
        #[serde(flatten)]
        pub delta: ObjectDelta,
        /// Parent folder of the changed object (REST-NMS §5.3.2.29/§5.3.2.30).
        #[serde(flatten)]
        pub folder: ParentFolder,
        /// Flags of the object (REST-NMS §5.3.2.4), mandatory in §5.3.2.29.
        pub flags: FlagList,
        /// IMDNs attached to the object (REST-NMS §5.3.2.37), optional in §5.3.2.29.
        pub imdns: Option<ImdnList>,
    }
}

cpm_wire! {
    /// A new or changed folder — REST-NMS §5.3.2.30.
    ///
    /// Composed of [`ChangeCore`] and [`ParentFolder`], both flattened, plus the
    /// payload's own `name`: the JSON is one flat object, with no `core` / `folder` key.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ChangedFolder {
        /// Elements shared by the four change events (REST-NMS §5.3.2.27–§5.3.2.30).
        #[serde(flatten)]
        pub core: ChangeCore,
        /// Parent folder of the changed folder (REST-NMS §5.3.2.29/§5.3.2.30).
        #[serde(flatten)]
        pub folder: ParentFolder,
        /// Display name of the folder (`name`, mandatory in §5.3.2.30).
        pub name: String,
    }
}

/// Box reset — REST-NMS §5.3.2 "Type: ResetBox" (empty type; the client MUST re-run a
/// first-time sync, REST-NMS §5.1.4.2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetBox;

cpm_wire! {
    /// `NmsEvent` — REST-NMS §5.3.2 "Type: NmsEvent". XSD "choice": exactly one variant.
    /// Serialized as an externally tagged object, e.g. `{"changedObject": {...}}`.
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
}

// ==== Event list (REST-NMS §5.3.2 "Type: NmsEventList") ====
cpm_wire! {
    default
    /// `NmsEventList` — REST-NMS §5.3.2 "Type: NmsEventList" (JSON root element `nmsEventList`),
    /// body of notification requests (spec §7.3.1.2).
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct NmsEventList {
        pub nms_event: Vec<NmsEvent>,
        pub callback_data: Option<String>,
        /// Index of this notification list in the subscription (REST-NMS §5.1.4.5).
        pub index: Option<u64>,
        /// Restart token representing the point after the notified change(s)
        /// (REST-NMS §5.1.4.3).
        pub restart_token: Option<String>,
        pub link: Option<Vec<Link>>,
    }
}

cpm_wire! {
    /// Root element `nmsEventList` wrapping an [`NmsEventList`].
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct NmsEventListEnvelope {
        pub nms_event_list: NmsEventList,
    }
}

// ==== Tests ====
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Attribute, MetadataFlag};

    /// Asserts that a composed payload reached the wire as ONE flat object equal
    /// to `expected` (all elements at the top level, no brick key), and that the
    /// same object parses back to the same value.
    fn assert_flat_and_round_trips<T>(value: T, expected: serde_json::Value)
    where
        T: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    {
        let wire = serde_json::to_value(&value).unwrap();
        assert_eq!(wire, expected);
        for brick in ["core", "delta", "folder"] {
            assert!(
                wire.get(brick).is_none(),
                "flattened brick leaked a `{brick}` key: {wire}"
            );
        }
        let back: T = serde_json::from_value(wire).unwrap();
        assert_eq!(back, value);
    }

    /// One object-level delta, used by the cases that need `attributes` /
    /// `correlationId` / `correlationTag`.
    fn delta() -> ObjectDelta {
        ObjectDelta {
            attributes: Some(AttributeList::new(vec![Attribute::new(
                "Subject",
                vec!["hello".to_string()],
            )])),
            correlation_id: Some("cid-1".to_string()),
            correlation_tag: Some("ctag-1".to_string()),
        }
    }

    #[test]
    fn nms_event_choice_serializes_as_external_tag() {
        // REST-NMS §5.3.2 "Type: NmsEvent" XSD choice -> {"changedObject": {...}}.
        let ev = NmsEvent::ChangedObject(ChangedObject {
            core: ChangeCore {
                resource_url: "http://s/objects/o1".to_string(),
                last_mod_seq: Some(9),
            },
            delta: ObjectDelta::default(),
            folder: ParentFolder {
                parent_folder: "http://s/folders/f1".to_string(),
            },
            flags: FlagList::new(),
            imdns: None,
        });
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
    fn every_change_event_serializes_as_one_flat_object() {
        // REST-NMS §5.3.2.27–§5.3.2.30 describe each payload as a single object:
        // composing it from bricks must leave the wire byte-for-byte flat, with
        // the bricks' elements next to the payload's own (no `core` / `delta` /
        // `folder` key). Covers a single-brick payload (DeletedFolder), a
        // core+delta payload (DeletedObject) and the three-brick ones
        // (ChangedObject, ChangedFolder).
        let core = ChangeCore {
            resource_url: "http://s/objects/o1".to_string(),
            last_mod_seq: Some(9),
        };

        assert_flat_and_round_trips(
            DeletedFolder { core: core.clone() },
            serde_json::json!({
                "resourceURL": "http://s/objects/o1",
                "lastModSeq": 9
            }),
        );

        assert_flat_and_round_trips(
            DeletedObject {
                core: core.clone(),
                delta: delta(),
            },
            serde_json::json!({
                "resourceURL": "http://s/objects/o1",
                "lastModSeq": 9,
                "attributes": {"attribute": [{"name": "Subject", "value": ["hello"]}]},
                "correlationId": "cid-1",
                "correlationTag": "ctag-1"
            }),
        );

        let mut flags = FlagList::new();
        flags.insert(MetadataFlag::Seen);
        assert_flat_and_round_trips(
            ChangedObject {
                core: core.clone(),
                delta: delta(),
                folder: ParentFolder {
                    parent_folder: "http://s/folders/f1".to_string(),
                },
                flags,
                imdns: None,
            },
            serde_json::json!({
                "resourceURL": "http://s/objects/o1",
                "lastModSeq": 9,
                "attributes": {"attribute": [{"name": "Subject", "value": ["hello"]}]},
                "correlationId": "cid-1",
                "correlationTag": "ctag-1",
                "parentFolder": "http://s/folders/f1",
                "flags": {"flag": ["\\Seen"]}
            }),
        );

        assert_flat_and_round_trips(
            ChangedFolder {
                core,
                folder: ParentFolder {
                    parent_folder: "http://s/folders/f1".to_string(),
                },
                name: "archive".to_string(),
            },
            serde_json::json!({
                "resourceURL": "http://s/objects/o1",
                "lastModSeq": 9,
                "parentFolder": "http://s/folders/f1",
                "name": "archive"
            }),
        );
    }

    #[test]
    fn flattened_core_keeps_the_last_mod_seq_relaxation() {
        // The `de_u64_or_str` relaxation is declared on `ChangeCore`; a flattened
        // member must still receive it (REST-NMS Appendix D renders xsd:unsignedLong
        // as a JSON string), for every payload that flattens the brick.
        let folder: DeletedFolder = serde_json::from_value(serde_json::json!({
            "resourceURL": "http://s/folders/f2",
            "lastModSeq": "11"
        }))
        .unwrap();
        assert_eq!(folder.core.last_mod_seq, Some(11));

        let changed: ChangedObject = serde_json::from_value(serde_json::json!({
            "resourceURL": "http://s/objects/o1",
            "lastModSeq": "9",
            "parentFolder": "http://s/folders/f1",
            "flags": {"flag": []}
        }))
        .unwrap();
        assert_eq!(changed.core.last_mod_seq, Some(9));
        assert_eq!(changed.folder.parent_folder, "http://s/folders/f1");
        assert_eq!(changed.delta, ObjectDelta::default());
    }

    #[test]
    fn optional_payload_elements_are_still_omitted() {
        // The wire policy of a composed payload: an element the spec marks
        // optional (REST-NMS §5.3.2.27/§5.3.2.29) is omitted when `None`,
        // never written as `null`.
        assert_flat_and_round_trips(
            DeletedObject {
                core: ChangeCore {
                    resource_url: "http://s/objects/o2".to_string(),
                    last_mod_seq: None,
                },
                delta: ObjectDelta::default(),
            },
            serde_json::json!({ "resourceURL": "http://s/objects/o2" }),
        );

        assert_flat_and_round_trips(
            ChangedObject {
                core: ChangeCore {
                    resource_url: "http://s/objects/o2".to_string(),
                    last_mod_seq: None,
                },
                delta: ObjectDelta::default(),
                folder: ParentFolder {
                    parent_folder: "http://s/folders/f1".to_string(),
                },
                flags: FlagList::new(),
                imdns: None,
            },
            serde_json::json!({
                "resourceURL": "http://s/objects/o2",
                "parentFolder": "http://s/folders/f1",
                "flags": {"flag": []}
            }),
        );
    }

    #[test]
    fn event_list_link_accepts_a_bare_element() {
        // The `Option<Vec<` rule of the `cpm_wire!` policy: a repeated element
        // may arrive as one bare object instead of an array (XML-to-JSON rules
        // of [REST_NetAPI_Common]).
        let list: NmsEventList = serde_json::from_value(serde_json::json!({
            "nmsEvent": [],
            "link": {"href": "http://s/folders/f1", "rel": "folder"}
        }))
        .unwrap();
        let links = list.link.unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].href, "http://s/folders/f1");
        assert_eq!(links[0].rel.as_deref(), Some("folder"));

        // An absent `link` key still parses to `None` (container default).
        let list: NmsEventList = serde_json::from_value(serde_json::json!({
            "nmsEvent": []
        }))
        .unwrap();
        assert!(list.link.is_none());
    }

    #[test]
    fn flattened_delta_absent_keys_parse_to_none() {
        // The `Option` fields of the flattened `ObjectDelta` brick need no
        // field-level `default`: serde 1.0.229 parses an absent key to `None`
        // implicitly, even under `flatten`.
        let deleted: DeletedObject = serde_json::from_value(serde_json::json!({
            "resourceURL": "http://s/objects/o3"
        }))
        .unwrap();
        assert_eq!(deleted.delta, ObjectDelta::default());
        assert!(deleted.delta.attributes.is_none());
        assert!(deleted.delta.correlation_id.is_none());
        assert!(deleted.delta.correlation_tag.is_none());
    }
}
