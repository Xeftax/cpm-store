//! Search / selection / sort criteria and bulk operation payloads.
//!
//! Types per REST-NMS §5.3.2.15–§5.3.2 "Type: SortCriterion" and enumerations §5.3.3.1–§5.3.3.5.
//! Used by the object/folder search and bulk operations of spec §6.4.1, §7.3.3.

use rest_json::rest_json;
use serde::{Deserialize, Serialize};

use super::cpm_wire;
use super::flags::FlagList;
use super::folder::{ObjectReferenceList, Reference};
use super::imdn::ImdnInfo;
use super::wire_kind_keyed;

// ==== Enumerations (REST-NMS §5.3.3) ====

/// `SearchTypeEnum` — REST-NMS §5.3.3.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SearchType {
    Date,
    Attribute,
    AllTextAttributes,
    Flag,
    WholeWord,
    VanishedObjects,
    CreatedObjects,
    PresetSearch,
    FileName,
}

/// `LogicalOperatorEnum` — REST-NMS §5.3.3 "Enumeration: LogicalOperatorEnum" (default AND when absent,
/// REST-NMS §5.3.2.18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LogicalOperator {
    And,
    Or,
    Not,
}

/// `SortTypeEnum` — REST-NMS §5.3.3 "Enumeration: SortTypeEnum".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SortType {
    Date,
    Attribute,
}

/// `SortOrderEnum` — REST-NMS §5.3.3 "Enumeration: SortOrderEnum" (default Descending, §5.3.2 "Type: SortCriterion").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SortOrder {
    Ascending,
    Descending,
}

/// `OperationEnum` — REST-NMS §5.3.3.5, flag operation of a bulk update
/// (REST-NMS §5.3.2.15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Operation {
    AddFlag,
    RemoveFlag,
}

// ==== Search / sort / selection criteria (REST-NMS §5.3.2.17–§5.3.2 "Type: SortCriterion") ====

cpm_wire! {
    rename(search_type = "type")
    /// `SearchCriterion` — REST-NMS §5.3.2.19.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SearchCriterion {
        pub search_type: SearchType,
        pub name: Option<String>,
        pub value: Option<String>,
    }
}

cpm_wire! {
    default
    /// `SearchCriteria` — REST-NMS §5.3.2.18 (JSON root element `searchCriteria`).
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SearchCriteria {
        pub criterion: Vec<SearchCriterion>,
        pub operator: Option<LogicalOperator>,
    }
}

cpm_wire! {
    rename(sort_type = "type")
    /// `SortCriterion` — REST-NMS §5.3.2 "Type: SortCriterion".
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SortCriterion {
        pub sort_type: SortType,
        pub name: Option<String>,
        pub order: Option<SortOrder>,
    }
}

cpm_wire! {
    default
    /// `SortCriteria` — REST-NMS §5.3.2 "Type: SortCriteria".
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SortCriteria {
        pub criterion: Vec<SortCriterion>,
    }
}

cpm_wire! {
    default
    /// `SelectionCriteria` — REST-NMS §5.3.2.17 (JSON root element
    /// `selectionCriteria`); body of search/list requests (spec §7.3.2.1,
    /// §7.3.3.3).
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SelectionCriteria {
        pub from_cursor: Option<String>,
        /// Maximum number of entries to return (mandatory, REST-NMS §5.3.2.17).
        pub max_entries: u32,
        pub search_criteria: Option<SearchCriteria>,
        /// Folder at which the search starts (scope = subtree).
        pub search_scope: Option<Reference>,
        pub non_recursive_scope: Option<bool>,
        pub sort_criteria: Option<SortCriteria>,
        pub inline_imdn: Option<bool>,
    }
}

// ==== Bulk operations (REST-NMS §5.3.2.15–§5.3.2.16, §5.3.2 "Type: Response"–§5.3.2.34) ====

cpm_wire! {
    /// `BulkUpdate` — REST-NMS §5.3.2.15 (JSON root element `bulkUpdate`); body of
    /// the bulk update operation (spec §7.3.3.7, §6.6.2).
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct BulkUpdate {
        /// Choice with `selection_criteria` (REST-NMS §5.3.2.15).
        pub objects: Option<ObjectReferenceList>,
        pub selection_criteria: Option<SelectionCriteria>,
        pub operation: Operation,
        /// MUST be present when `operation` is AddFlag/RemoveFlag (§5.3.2.15).
        pub flags: Option<FlagList>,
        pub imdns: Option<Vec<ImdnInfo>>,
    }
}

cpm_wire! {
    default
    /// `BulkDelete` — REST-NMS §5.3.2.16 (JSON root element `bulkDelete`); body of
    /// the bulk delete operation (spec §7.3.3.6).
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct BulkDelete {
        pub objects: Option<ObjectReferenceList>,
        pub selection_criteria: Option<SelectionCriteria>,
    }
}

cpm_wire! {
    /// `Response` — REST-NMS §5.3.2 "Type: Response": status of a single operation in a bulk
    /// operation. XSD "choice" of `success` (Reference) or `failure` (RequestError).
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct BulkResponse {
        /// HTTP status code (e.g. 200, 400, 404).
        // Manual `deserialize_with` kept on purpose: `code` is a scalar, so no
        // `de_with` rule of the alias covers it, and a hand-written attribute
        // also blocks the emission of a silent `default` (an absent key must
        // stay a hard error, not parse to 0).
        #[serde(deserialize_with = "super::de_u16_or_str")]
        pub code: u16,
        /// HTTP status string (e.g. "OK", "Not Found").
        pub reason: String,
        pub success: Option<Reference>,
        pub failure: Option<RequestError>,
    }
}

// ==== RequestError ([REST_NetAPI_Common]) ====

// wire exception kinds are camelCase with a suffix: declared in the policy
// rename map below (REST_NetAPI_Common).
cpm_wire! {
    rename(Policy = "policyException", Service = "serviceException")
    /// Kind of a `common:RequestError` exception ([REST_NetAPI_Common]):
    /// `policyException` or `serviceException`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub enum RequestErrorKind {
        Policy,
        Service,
    }
}

/// `common:RequestError` exception content ([REST_NetAPI_Common]):
/// `messageId`, human-readable `text` and optional `variables`.
///
/// JSON appears either embedded (`{"policyException": {...}}`) or as the
/// standalone root element (`{"requestError": {"policyException": {...}}}`);
/// both forms are accepted on parse (see the REST-NMS Appendix D examples).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestError {
    pub kind: RequestErrorKind,
    pub message_id: String,
    pub text: Option<String>,
    pub variables: Option<Vec<String>>,
}

cpm_wire! {
    /// Borrowed wire form of the `RequestError` body (camelCase,
    /// [REST_NetAPI_Common]); the exception is wrapped under its kind key.
    /// Serialize-only: the `de_with` rules of the alias emit nothing on it.
    #[derive(Serialize)]
    struct RequestErrorBodyRef<'a> {
        message_id: &'a str,
        text: &'a Option<String>,
        variables: &'a Option<Vec<String>>,
    }
}

cpm_wire! {
    /// Owned wire form of the `RequestError` body, for parsing.
    #[derive(Deserialize)]
    struct RequestErrorBody {
        message_id: String,
        text: Option<String>,
        variables: Option<Vec<String>>,
    }
}

impl RequestError {
    /// Borrowed wire body, wrapped by the generated `Serialize` under the key
    /// derived from [`RequestError::kind`].
    fn wire_ref(&self) -> RequestErrorBodyRef<'_> {
        RequestErrorBodyRef {
            message_id: &self.message_id,
            text: &self.text,
            variables: &self.variables,
        }
    }

    /// Builds the exception from its kind and the raw body found under that
    /// kind key (the shape differs from the internal one: a `Helper` is
    /// justified here).
    fn from_owned(
        kind: RequestErrorKind,
        body: serde_json::Value,
    ) -> Result<Self, serde_json::Error> {
        let body: RequestErrorBody = serde_json::from_value(body)?;
        Ok(Self {
            kind,
            message_id: body.message_id,
            text: body.text,
            variables: body.variables,
        })
    }
}

// The exception is wrapped under its kind key (policyException /
// serviceException), and the wrapped {"requestError": {...}} root form of the
// REST-NMS Appendix D examples is accepted on parse as well.
wire_kind_keyed! {
    RequestError, kind RequestErrorKind select kind,
    table {
        Policy => "policyException",
        Service => "serviceException",
    },
    unwrap_root: "requestError",
    wire_ref: wire_ref,
    from_owned: from_owned,
    error: "requestError: expected policyException or serviceException"
}

cpm_wire! {
    default
    /// `BulkResponseList` — REST-NMS §5.3.2.34 (JSON root element
    /// `bulkResponseList`).
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct BulkResponseList {
        pub all_success: Option<bool>,
        pub response: Vec<BulkResponse>,
        pub cursor: Option<String>,
    }
}

// ==== Tests ====

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_criteria_json_round_trip() {
        let v = serde_json::json!({"searchCriteria": {
            "criterion": [
                {"type": "Flag", "name": "\\Seen", "value": "false"},
                {"type": "Attribute", "name": "Message-Context", "value": "chat-message"}
            ],
            "operator": "And"
        }});
        let crit: SearchCriteria = serde_json::from_value(
            serde_json::json!({"criterion": v["searchCriteria"]["criterion"], "operator": "And"}),
        )
        .unwrap();
        assert_eq!(crit.criterion.len(), 2);
        assert_eq!(crit.criterion[0].search_type, SearchType::Flag);
        assert_eq!(crit.operator, Some(LogicalOperator::And));
    }

    #[test]
    fn bulk_update_json_shape() {
        let v = serde_json::json!({"bulkUpdate": {
            "objects": {"objectReference": [
                {"resourceURL": "http://server/nms/v1/base/tel:+1/objects/obj1"}
            ]},
            "operation": "AddFlag",
            "flags": {"flag": ["\\Flagged"]}
        }});
        let upd: BulkUpdate = serde_json::from_value(v["bulkUpdate"].clone()).unwrap();
        assert_eq!(upd.operation, Operation::AddFlag);
        assert!(
            upd.flags
                .as_ref()
                .unwrap()
                .contains(&crate::model::flags::MetadataFlag::Flagged)
        );
        let v1 = serde_json::to_value(&upd).unwrap();
        let upd2: BulkUpdate = serde_json::from_value(v1.clone()).unwrap();
        assert_eq!(serde_json::to_value(&upd2).unwrap(), v1);
    }

    #[test]
    fn bulk_update_imdns_accepts_a_bare_element() {
        // The `Option<Vec<` rule of the `cpm_wire!` policy: a repeated element
        // may arrive as one bare object instead of an array (XML-to-JSON rules
        // of [REST_NetAPI_Common]).
        let upd: BulkUpdate = serde_json::from_value(serde_json::json!({
            "operation": "AddFlag",
            "imdns": {"type": "displayed", "date": "2012-06-13T16:39:57-05:00"}
        }))
        .unwrap();
        let imdns = upd.imdns.unwrap();
        assert_eq!(imdns.len(), 1);
        assert_eq!(imdns[0].disposition_type, "displayed");

        // An absent `imdns` key still parses to `None` (emitted default).
        let upd: BulkUpdate = serde_json::from_value(serde_json::json!({
            "operation": "AddFlag"
        }))
        .unwrap();
        assert!(upd.imdns.is_none());
    }

    #[test]
    fn request_error_variables_accepts_a_bare_element() {
        // The `Option<Vec<` rule of the `cpm_wire!` policy on the owned wire
        // body of `RequestError`: `variables` may arrive as one bare string.
        let err: RequestError = serde_json::from_value(serde_json::json!({
            "policyException": {"messageId": "m1", "variables": "var1"}
        }))
        .unwrap();
        assert_eq!(err.kind, RequestErrorKind::Policy);
        assert_eq!(err.variables, Some(vec!["var1".to_string()]));

        // The wrapped root form is accepted as well, with an array.
        let err: RequestError = serde_json::from_value(serde_json::json!({
            "requestError": {
                "serviceException": {"messageId": "m2", "variables": ["a", "b"]}
            }
        }))
        .unwrap();
        assert_eq!(err.kind, RequestErrorKind::Service);
        assert_eq!(err.variables, Some(vec!["a".to_string(), "b".to_string()]));
    }
}
