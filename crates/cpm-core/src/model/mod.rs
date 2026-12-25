//! Domain model for OMA CPM / NMS message storage.
//!
//! Normative references:
//! - [CPM-REST] `OMA-TS-CPM_Message_Storage_Using_RESTFul_API-V1_0-20200907-C`
//!   (resources §5.3, identification §5.4, subscriptions/sync §5.5, metadata §5.6,
//!   client procedures §6, server resources §7.3, examples Appendices C–H);
//! - [REST-NMS] `OMA-TS-REST_NetAPI_NMS-V1_0-20190528-C` (data types §5.3.2,
//!   enumerations §5.3.3, flag names Appendix H, RCS object attributes Appendix I).
//!
//! JSON field names follow the XML-to-JSON serialization rules of
//! [REST_NetAPI_Common] (camelCase element names), as used by the JSON examples
//! of the spec appendices.

// ==== Modules ====

pub mod attribute;
pub mod events;
pub mod flags;
pub mod folder;
pub mod imdn;
pub mod kind;
pub mod mapping;
pub mod object;
pub mod search;
pub mod subscription;
pub mod sync;
mod wire;

// ==== Wire macros (scope M: shapes serde attributes cannot express) ====

pub(crate) use wire::{wire_enum, wire_kind_keyed, wire_sorted_map};

// ==== Public re-exports ====

pub use attribute::{Attribute, AttributeList};
pub use events::{
    ChangeCore, ChangedFolder, ChangedObject, DeletedFolder, DeletedObject, Link, NmsEvent,
    NmsEventList, NmsEventListEnvelope, ObjectDelta, ParentFolder, ResetBox,
};
pub use flags::{FlagList, MetadataFlag};
pub use folder::{
    Folder, FolderEnvelope, FolderList, FolderListEnvelope, FolderReferenceList,
    ObjectReferenceList, PathList, Reference, ReferenceList, TargetSourceRef,
};
pub use imdn::{Imdn, ImdnInfo, ImdnList};
pub use kind::{CpmObjectKind, Direction, MessageContext};
pub use mapping::{LocalId, ObjectId, ObjectMapping};
pub use object::{
    DraftPayloadPart, NmsObject, ObjectDraft, ObjectEnvelope, ObjectList, ObjectListEnvelope,
    ObjectUpdate, ParentRef, PayloadPartInfo,
};
pub use search::{
    BulkDelete, BulkResponse, BulkResponseList, BulkUpdate, LogicalOperator, Operation,
    RequestError, RequestErrorKind, SearchCriteria, SearchCriterion, SearchType, SelectionCriteria,
    SortCriteria, SortCriterion, SortOrder, SortType,
};
pub use subscription::{
    CallbackReference, NmsSubscription, NmsSubscriptionList, NmsSubscriptionListEnvelope,
    NmsSubscriptionUpdate, SubscriptionRequest,
};
pub use sync::SyncState;

// ==== serde helpers (XML-to-JSON conversions of [REST_NetAPI_Common]) ====

use std::collections::BTreeSet;
use std::marker::PhantomData;

use serde::Deserialize;
use serde::de::{MapAccess, SeqAccess, Visitor};

// ---- single_element_hook! ----

/// Generates one `Visitor` hook that deserializes its single element and wraps
/// it in a one-element `Vec` (the XML-to-JSON rules of [REST_NetAPI_Common] emit
/// a bare value for a single repeated element).
///
/// The hooks differ only by their accessor (`MapAccess` / `&str`), the
/// deserializer wrapper built around it and the error type they surface; both
/// bodies are the same one-element collection, so they are generated from one
/// definition.
macro_rules! single_element_hook {
    (
        $(#[$meta:meta])*
        $method:ident,
        generic $param:ident: $bound:path,
        arg $arg:ty,
        wrap $wrap:path,
        error $error:ty $(,)?
    ) => {
        $(#[$meta])*
        fn $method<$param: $bound>(self, input: $arg) -> Result<Vec<T>, $error> {
            let x = T::deserialize($wrap(input))?;
            Ok(vec![x])
        }
    };
}

// ---- blob_json! ----

/// Generates the `to_json` / `from_json` pair of a type persisted by the host
/// as one opaque JSON blob (ADR D3): the two bodies are the same `Result`
/// mapping around `serde_json`, so they are generated from one definition and
/// share the `"{what} ... failed: {e}"` error shape.
macro_rules! blob_json {
    ($what:literal for $ty:ty) => {
        impl $ty {
            /// Serializes the blob to JSON (the single host key holds this string).
            pub fn to_json(&self) -> Result<String, $crate::error::CpmError> {
                serde_json::to_string(self).map_err(|e: serde_json::Error| {
                    $crate::error::CpmError::Parse(format!(
                        concat!($what, " serialization failed: {}"),
                        e
                    ))
                })
            }

            /// Parses a blob previously stored by the host.
            pub fn from_json(json: &str) -> Result<Self, $crate::error::CpmError> {
                serde_json::from_str(json).map_err(|e: serde_json::Error| {
                    $crate::error::CpmError::Parse(format!(
                        concat!($what, " deserialization failed: {}"),
                        e
                    ))
                })
            }
        }
    };
}

// Path imports of the two helpers above, so the model modules use them as
// `use super::blob_json;` instead of relying on textual scoping.
pub(crate) use blob_json;

// ---- cpm_wire! ----

/// Stamps the wire policy of the model on one item: the `#[rest_json]`
/// container policy (camelCase `rename_all` + the `URL` acronym dictionary)
/// plus the typed `de_with` rule table of the XML-to-JSON conversions of
/// [REST_NetAPI_Common], written once here instead of on every container.
///
/// Arms (the item, with its doc comments and derives, is written inside the
/// invocation, like the other wire macros of this module):
///
/// - `cpm_wire! { item }` — policy without a container `default`: a field
///   matching a rule gets its `deserialize_with` plus the `default` that
///   compensates the implicit Option handling a custom deserializer
///   suppresses;
/// - `cpm_wire! { default item }` — forwards `default` to the container, so
///   a matching field gets only its `deserialize_with` (the container
///   default fills absent keys);
/// - `cpm_wire! { rename(member = "wire") item }` — passthrough arm for the
///   one-off per-member wire renames.
///
/// The rules relax parse only, never serialization: a repeated element may
/// arrive as a bare value (`one_or_many*`), an xsd:unsignedLong / xsd:boolean
/// as a JSON string (`de_u64_or_str` / `de_bool_or_str`). `Vec<u8>` and
/// `Option<Vec<u8>>` are excluded (binary payloads are base64 strings, not
/// element lists). A field with a manual `deserialize_with` keeps its exact
/// hand-managed behavior; a manual `default` or `skip_serializing_if` only
/// suppresses the emission of the same key. Containers whose wire name would
/// change under the acronym dictionary (e.g. the `ParentRef` variants) stay
/// on a manual `#[rest_json]` instead of this alias.
macro_rules! cpm_wire {
    // Internal arm: the one place the rule table is written. `$extra` carries
    // the forwarded container arguments (`default`, `rename(...)`).
    (@emit [$($extra:tt)*] $item:item) => {
        #[rest_json(
            acronyms("URL"),
            de_with(
                "Option<Vec<" => "super::one_or_many_opt",
                "Vec<" => "super::one_or_many",
                "BTreeSet<" => "super::one_or_many_set",
                "Option<u64>" => "super::de_u64_or_str",
                "Option<bool>" => "super::de_bool_or_str",
                "!Vec<u8>",
                "!Option<Vec<u8>>"
            )
            $($extra)*
        )]
        $item
    };
    (rename($($rename:tt)*) $item:item) => {
        cpm_wire! { @emit [, rename($($rename)*)] $item }
    };
    (default $item:item) => {
        cpm_wire! { @emit [, default] $item }
    };
    ($item:item) => {
        cpm_wire! { @emit [] $item }
    };
}

// Path import, so the model modules use `use super::cpm_wire;` like the
// helpers above. The emitted `#[rest_json(...)]` attribute still resolves in
// the invoking module, which keeps its own `use rest_json::rest_json;`.
pub(crate) use cpm_wire;

// ---- OneOrMany ----

/// Visitor behind [`one_or_many`]: accepts a single element or an array.
struct OneOrMany<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for OneOrMany<T> {
    type Value = Vec<T>;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a single element or an array of elements")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
        let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
        while let Some(x) = seq.next_element()? {
            out.push(x);
        }
        Ok(out)
    }

    single_element_hook! {
        /// A single element arrives as a map: deserialize it, wrap it.
        visit_map,
        generic A: MapAccess<'de>,
        arg A,
        wrap serde::de::value::MapAccessDeserializer::new,
        error A::Error,
    }

    single_element_hook! {
        /// A single element arrives as a string: deserialize it, wrap it.
        visit_str,
        generic E: serde::de::Error,
        arg &str,
        wrap serde::de::value::StrDeserializer::new,
        error E,
    }

    fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Vec<T>, E> {
        self.visit_str(&v)
    }
}

/// Deserializes a JSON value that may be a single element or an array into a
/// `Vec` (XML-to-JSON rules of [REST_NetAPI_Common] produce a bare value for a
/// single repeated element).
pub(crate) fn one_or_many<'de, T, D>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    deserializer.deserialize_any(OneOrMany(PhantomData))
}

/// Same as [`one_or_many`] but collects into a `BTreeSet` (deduplicated and
/// ordered) — used by `FlagList` (REST-NMS §5.3.2.4: duplicates are ignored).
pub(crate) fn one_or_many_set<'de, T, D>(deserializer: D) -> Result<BTreeSet<T>, D::Error>
where
    T: Deserialize<'de> + Ord,
    D: serde::Deserializer<'de>,
{
    Ok(one_or_many(deserializer)?.into_iter().collect())
}

/// Same as [`one_or_many`] but for an optional repeated element.
pub(crate) fn one_or_many_opt<'de, T, D>(deserializer: D) -> Result<Option<Vec<T>>, D::Error>
where
    T: serde::de::DeserializeOwned,
    D: serde::Deserializer<'de>,
    D::Error: serde::de::Error,
{
    use serde::de::Error as _;

    let opt = Option::<serde_json::Value>::deserialize(deserializer)?;
    match opt {
        None => Ok(None),
        Some(serde_json::Value::Array(a)) => {
            let mut out = Vec::with_capacity(a.len());
            for x in a {
                out.push(serde_json::from_value(x).map_err(D::Error::custom)?);
            }
            Ok(Some(out))
        }
        Some(other) => Ok(Some(vec![
            serde_json::from_value(other).map_err(D::Error::custom)?,
        ])),
    }
}

/// Lexical form of an xsd:boolean: `"true"` / `"false"` in any case
/// (REST-NMS Appendix D renders them as JSON strings). The error carries the
/// rejected value, lowercased as it is compared.
fn xsd_bool_str(s: &str) -> Result<bool, String> {
    let lowered = s.to_ascii_lowercase();
    match lowered.as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("invalid boolean: {lowered}")),
    }
}

/// Deserializes an xsd:boolean that XML-to-JSON conversions may render as the
/// string "true"/"false" (seen in the REST-NMS Appendix D examples).
pub(crate) fn de_bool_or_str<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
    D::Error: serde::de::Error,
{
    use serde::de::Error as _;
    match Option::<serde_json::Value>::deserialize(deserializer)? {
        None => Ok(None),
        Some(serde_json::Value::Bool(b)) => Ok(Some(b)),
        Some(serde_json::Value::String(s)) => xsd_bool_str(&s).map(Some).map_err(D::Error::custom),
        Some(_) => Err(D::Error::custom("invalid boolean")),
    }
}

/// Deserializes an xsd:unsignedLong that XML-to-JSON conversions may render as
/// a string (seen in the REST-NMS Appendix D examples).
pub(crate) fn de_u64_or_str<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: serde::Deserializer<'de>,
    D::Error: serde::de::Error,
{
    use serde::de::Error as _;
    match Option::<serde_json::Value>::deserialize(deserializer)? {
        None => Ok(None),
        Some(serde_json::Value::Number(n)) => n
            .as_u64()
            .map(Some)
            .ok_or_else(|| D::Error::custom("invalid unsignedLong")),
        Some(serde_json::Value::String(s)) => s
            .parse::<u64>()
            .map(Some)
            .map_err(|_| D::Error::custom(format!("invalid unsignedLong: {s}"))),
        Some(_) => Err(D::Error::custom("invalid unsignedLong")),
    }
}

/// Same as [`de_u64_or_str`] for an xsd:unsignedShort.
pub(crate) fn de_u16_or_str<'de, D>(deserializer: D) -> Result<u16, D::Error>
where
    D: serde::Deserializer<'de>,
    D::Error: serde::de::Error,
{
    use serde::de::Error as _;
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Number(n) => n
            .as_u64()
            .and_then(|v: u64| u16::try_from(v).ok())
            .ok_or_else(|| D::Error::custom("invalid unsignedShort")),
        serde_json::Value::String(s) => s
            .parse::<u16>()
            .map_err(|_| D::Error::custom(format!("invalid unsignedShort: {s}"))),
        _ => Err(D::Error::custom("invalid unsignedShort")),
    }
}
