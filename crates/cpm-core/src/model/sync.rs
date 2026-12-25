//! Synchronization state blob (ADR D3).
//!
//! The library stores nothing itself: the host persists this single
//! serializable blob under **one key** via the
//! [`SyncStateStore`](crate::ports::SyncStateStore) port. It carries the
//! strict-synchronization tokens of spec §5.5/§6.3.2 (REST-NMS §5.1.4.3–§5.1.4.5):
//! the box-wide `restartToken`, the highest `lastModSeq` seen, and listing
//! cursors (REST-NMS §5.1.11). Sync is server-authoritative (ADR D8): on
//! conflict the server wins (last `lastModSeq`).

use std::collections::BTreeMap;

use rest_json::rest_json;
use serde::{Deserialize, Serialize};

use super::blob_json;

/// Serializable synchronization state (strict sync, spec §6.3.2).
///
/// JSON field names are camelCase per the [REST_NetAPI_Common] conventions.
// Opt-out of the `cpm_wire!` alias on purpose: this struct is the blob the
// host persists under one key (ADR D3), not a REST wire type, so the typed
// `de_with` relaxations of the XML-to-JSON conversions must not apply — in
// particular `last_mod_seq` stays a plain `Option<u64>` (a string form would
// be accepted nowhere else). Only the container policy (camelCase +
// container `default`) is kept, hand-written.
#[rest_json(default)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncState {
    /// Box-wide restart token identifying the point in time at which the
    /// client last checked for changes (REST-NMS §5.1.4.3, spec §5.5).
    pub restart_token: Option<String>,
    /// Highest `lastModSeq` processed; used to detect reordering and
    /// duplication of notifications (REST-NMS §5.1.4.4, spec §5.4).
    pub last_mod_seq: Option<u64>,
    /// Listing cursors (REST-NMS §5.1.11), keyed by the listing resource
    /// (e.g. a folder resource URL or a search scope).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub cursors: BTreeMap<String, String>,
}

// ---- JSON blob persisted by the host under one key (ADR D3) ----

// `to_json` / `from_json` are generated: same `Result` mapping around
// `serde_json`, so one definition serves both.
blob_json!("SyncState" for SyncState);

impl SyncState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records progress reported by the server (server-authoritative, ADR D8):
    /// the restart token is replaced when provided, and `lastModSeq` only
    /// ever moves forward.
    pub fn record_progress(&mut self, restart_token: Option<String>, last_mod_seq: Option<u64>) {
        if restart_token.is_some() {
            self.restart_token = restart_token;
        }
        if let Some(seq) = last_mod_seq {
            self.last_mod_seq = Some(self.last_mod_seq.map_or(seq, |cur: u64| cur.max(seq)));
        }
    }

    /// Stores the cursor of a paged listing under `key`; `None` clears it
    /// (listing complete, REST-NMS §5.1.11).
    pub fn set_cursor(&mut self, key: impl Into<String>, cursor: Option<String>) {
        match cursor {
            Some(c) => {
                self.cursors.insert(key.into(), c);
            }
            None => {
                self.cursors.remove(&key.into());
            }
        }
    }

    /// Cursor of a paged listing (REST-NMS §5.1.11), if one is stored under
    /// `key`. Total: no panics, an unknown key (including a listing that is
    /// complete, since its cursor was cleared) is reported as `None`.
    pub fn cursor(&self, key: &str) -> Option<&str> {
        self.cursors.get(key).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::CpmError;

    #[test]
    fn sync_state_json_round_trip() {
        let mut state = SyncState::new();
        state.record_progress(Some("rt-1".to_owned()), Some(41));
        state.set_cursor("http://s/folders/f1", Some("cur-9".to_owned()));
        let json = state.to_json().unwrap();
        let back = SyncState::from_json(&json).unwrap();
        assert_eq!(back, state);
        assert_eq!(back.restart_token.as_deref(), Some("rt-1"));
        assert_eq!(back.last_mod_seq, Some(41));
        assert_eq!(back.cursor("http://s/folders/f1"), Some("cur-9"));
    }

    #[test]
    fn last_mod_seq_only_moves_forward() {
        let mut state = SyncState::new();
        state.record_progress(None, Some(50));
        state.record_progress(Some("rt-2".to_owned()), Some(48));
        assert_eq!(state.last_mod_seq, Some(50));
        assert_eq!(state.restart_token.as_deref(), Some("rt-2"));
    }

    #[test]
    fn from_json_rejects_garbage() {
        let err = SyncState::from_json("{not json").unwrap_err();
        assert!(matches!(err, CpmError::Parse(_)));
    }

    #[test]
    fn empty_state_serializes_compact() {
        let state = SyncState::new();
        assert_eq!(state.to_json().unwrap(), "{}");
    }
}
