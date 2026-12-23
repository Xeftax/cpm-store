//! NMS folder and references.
//!
//! `Folder` per REST-NMS §5.3.2.8 "Type: Folder"; `Reference` per §5.3.2 "Type: Reference".
//! CPM folder kinds (conversation history folder §5.3.6, session history
//! folder §5.3.7, user folder §5.3.8) are realized via the NMS folder concept
//! and carry no machine-readable marker over the REST binding — classification
//! by path/name is left to the host.

use rest_json::rest_json;
use serde::{Deserialize, Serialize};

use super::attribute::AttributeList;
use super::cpm_wire;

// ==== References (REST-NMS §5.3.2 "Type: FolderReferenceList"–§5.3.2 "Type: ReferenceList") ====
cpm_wire! {
    /// Reference to a stored object or folder — REST-NMS §5.3.2 "Type: Reference"
    /// (JSON root element `reference`).
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Reference {
        /// The resource URL (mandatory, REST-NMS §5.3.2 "Type: Reference").
        pub resource_url: String,
        /// Location in the hierarchical storage.
        pub path: Option<String>,
    }
}

impl Reference {
    pub fn new(resource_url: impl Into<String>) -> Self {
        Reference {
            resource_url: resource_url.into(),
            path: None,
        }
    }
}

cpm_wire! {
    default
    /// `FolderReferenceList` — REST-NMS §5.3.2 "Type: FolderReferenceList"
    /// (JSON shape `{"folderReference": [...]}`).
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct FolderReferenceList {
        pub folder_reference: Vec<Reference>,
    }
}

cpm_wire! {
    default
    /// `ObjectReferenceList` — REST-NMS §5.3.2 "Type: ObjectReferenceList"
    /// (JSON shape `{"objectReference": [...]}`).
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ObjectReferenceList {
        pub object_reference: Vec<Reference>,
    }
}

/// `ReferenceList` — REST-NMS §5.3.2 "Type: ReferenceList" (folders and/or objects).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReferenceList {
    pub folders: FolderReferenceList,
    pub objects: ObjectReferenceList,
}

cpm_wire! {
    /// `TargetSourceRef` — REST-NMS §5.3.2 "Type: TargetSourceRef", body of move/copy operations
    /// (spec §7.3.2.4/§7.3.2.5, §7.3.3.4).
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct TargetSourceRef {
        /// Reference to the target folder.
        pub target_ref: Reference,
        /// References to the source object(s)/folder(s).
        pub source_refs: ReferenceList,
    }
}

// ==== Folder (REST-NMS §5.3.2.8) ====
cpm_wire! {
    default
    /// `Folder` — REST-NMS §5.3.2.8 "Type: Folder" (JSON root element `folder`).
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    pub struct Folder {
        /// Choice with `parent_folder_path` (REST-NMS §5.3.2.8).
        pub parent_folder: Option<String>,
        pub parent_folder_path: Option<String>,
        /// Folder attributes; standard names in REST-NMS Appendix J ("Root",
        /// "Name", ...), RCS names in Appendix K ("MsgCount", ...).
        pub attributes: AttributeList,
        pub resource_url: Option<String>,
        pub path: Option<String>,
        /// Folder name; MUST NOT contain "/" (U+002F), the hierarchy delimiter
        /// (REST-NMS §5.3.2.8).
        pub name: Option<String>,
        /// Last mod-sequence value (strict sync, REST-NMS §5.1.4.4).
        pub last_mod_seq: Option<u64>,
        /// Present when more sub-folders/objects are available (REST-NMS §5.1.11).
        pub cursor: Option<String>,
        pub sub_folders: Option<FolderReferenceList>,
        pub objects: Option<ObjectReferenceList>,
    }
}

// ==== Folder lists (REST-NMS §5.3.2 "Type: FolderList", §5.3.2 "Type: PathList") ====
/// Root element `folder` wrapping a [`Folder`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderEnvelope {
    pub folder: Folder,
}

cpm_wire! {
    default
    /// `FolderList` — REST-NMS §5.3.2 "Type: FolderList" (JSON root element `folderList`).
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    pub struct FolderList {
        pub folder: Vec<Folder>,
        pub cursor: Option<String>,
    }
}

cpm_wire! {
    default
    /// `PathList` — REST-NMS §5.3.2 "Type: PathList" (JSON root element `pathList`).
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct PathList {
        pub path: Vec<String>,
    }
}

cpm_wire! {
    /// Root element `folderList` wrapping a [`FolderList`].
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    pub struct FolderListEnvelope {
        pub folder_list: FolderList,
    }
}

// ==== Tests ====
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::attribute::Attribute;

    #[test]
    fn folder_json_round_trip() {
        // Shape of a folder resource (REST-NMS §5.3.2.8).
        let v = serde_json::json!({"folder": {
            "parentFolder": "http://server/nms/v1/base/tel:+1/folders/root",
            "attributes": {"attribute": [
                {"name": "Name", "value": ["conversation5"]},
                {"name": "MsgCount", "value": ["3"]}
            ]},
            "resourceURL": "http://server/nms/v1/base/tel:+1/folders/conv5",
            "path": "/main/conversation5",
            "name": "conversation5",
            "lastModSeq": 7,
            "objects": {"objectReference": [
                {"resourceURL": "http://server/nms/v1/base/tel:+1/objects/obj542",
                 "path": "/main/conversation5/obj542"}
            ]}
        }});
        let env: FolderEnvelope = serde_json::from_value(v).unwrap();
        assert_eq!(env.folder.name.as_deref(), Some("conversation5"));
        assert_eq!(env.folder.last_mod_seq, Some(7));
        let objs = env.folder.objects.as_ref().unwrap();
        assert_eq!(objs.object_reference.len(), 1);
        assert_eq!(env.folder.attributes.first_value("msgcount"), Some("3"));
        let v1 = serde_json::to_value(&env).unwrap();
        let env2: FolderEnvelope = serde_json::from_value(v1.clone()).unwrap();
        assert_eq!(serde_json::to_value(&env2).unwrap(), v1);
    }

    #[test]
    fn folder_list_envelope() {
        let v = serde_json::json!({"folderList": {
            "folder": [{"name": "a", "attributes": {"attribute": []}}],
            "cursor": "cur1"
        }});
        let env: FolderListEnvelope = serde_json::from_value(v).unwrap();
        assert_eq!(env.folder_list.folder.len(), 1);
        assert_eq!(env.folder_list.cursor.as_deref(), Some("cur1"));
    }

    #[test]
    fn attribute_list_is_shared() {
        let f = Folder {
            attributes: AttributeList::from(vec![Attribute::new("Root", vec!["Yes".to_owned()])]),
            ..Default::default()
        };
        assert_eq!(f.attributes.first_value("root"), Some("Yes"));
    }
}
