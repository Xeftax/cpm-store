//! Subscriptions to storage change notifications.
//!
//! `NmsSubscription` per REST-NMS §5.3.2.22, `NmsSubscriptionList` §5.3.2 "Type: NmsSubscriptionList",
//! `NmsSubscriptionUpdate` §5.3.2.24; `callbackReference` is
//! `common:CallbackReference` ([REST_NetAPI_Common], `notifyURL` +
//! optional `callbackData`). Subscriptions are part of strict synchronization
//! (spec §5.5, §6.2.1, §7.3.1.1).

use rest_json::rest_json;
use serde::{Deserialize, Serialize};

use super::cpm_wire;
use super::search::SearchCriteria;

// ==== Subscription and callback reference (REST-NMS §5.3.2.22) ====

cpm_wire! {
    /// `common:CallbackReference` — client's notification endpoint and optional
    /// callback data ([REST_NetAPI_Common]).
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct CallbackReference {
        pub notify_url: String,
        pub callback_data: Option<String>,
    }
}

cpm_wire! {
    /// `NmsSubscription` — REST-NMS §5.3.2.22 (JSON root element `nmsSubscription`).
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct NmsSubscription {
        pub callback_reference: CallbackReference,
        /// Seconds notifications are provided for; "0"/absent = server policy.
        pub duration: Option<u32>,
        /// Filter on the storage changes to be notified about.
        pub filter: Option<SearchCriteria>,
        pub client_correlator: Option<String>,
        pub resource_url: Option<String>,
        /// Index of the next notification, meaningful only within this
        /// subscription (REST-NMS §5.3.2.22).
        pub index: Option<u64>,
        /// Box-wide restart token (REST-NMS §5.1.4.3).
        pub restart_token: Option<String>,
        pub max_events: Option<u32>,
        pub object_attribute_names: Option<Vec<String>>,
        pub inline_imdn: Option<bool>,
    }
}

// ==== Subscription lists and updates (REST-NMS §5.3.2 "Type: NmsSubscriptionList", §5.3.2.24) ====

cpm_wire! {
    default
    /// `NmsSubscriptionList` — REST-NMS §5.3.2 "Type: NmsSubscriptionList".
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct NmsSubscriptionList {
        pub subscription: Vec<NmsSubscription>,
        pub resource_url: Option<String>,
    }
}

cpm_wire! {
    /// Root element `nmsSubscriptionList` wrapping an [`NmsSubscriptionList`].
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct NmsSubscriptionListEnvelope {
        pub nms_subscription_list: NmsSubscriptionList,
    }
}

cpm_wire! {
    default
    /// `NmsSubscriptionUpdate` — REST-NMS §5.3.2.24: extend the duration and/or
    /// restart the notification stream from a known `restartToken`.
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct NmsSubscriptionUpdate {
        pub duration: Option<u32>,
        pub restart_token: Option<String>,
    }
}

// ==== Client-side creation request (spec §7.3.1.1) ====

cpm_wire! {
    /// Client-side subscription creation request (POST /subscriptions, spec
    /// §7.3.1.1): an [`NmsSubscription`] without the server-assigned fields.
    /// Setting `restart_token` on creation asks the server to replay past
    /// notifications from that point (REST-NMS §5.1.4.3).
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SubscriptionRequest {
        pub callback_reference: CallbackReference,
        pub duration: Option<u32>,
        pub filter: Option<SearchCriteria>,
        pub client_correlator: Option<String>,
        pub restart_token: Option<String>,
        pub max_events: Option<u32>,
        pub object_attribute_names: Option<Vec<String>>,
        pub inline_imdn: Option<bool>,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscription_json_round_trip() {
        let v = serde_json::json!({"nmsSubscription": {
            "callbackReference": {"notifyURL": "http://client.example.com/nms/notifications/77777",
                                  "callbackData": "abcd"},
            "duration": 3600,
            "clientCorrelator": "corr-1",
            "resourceURL": "http://server/nms/v1/base/tel:+1/subscriptions/sub1",
            "index": 1,
            "restartToken": "rt-0",
            "maxEvents": 100
        }});
        let sub: NmsSubscription = serde_json::from_value(v["nmsSubscription"].clone()).unwrap();
        assert_eq!(
            sub.callback_reference.notify_url,
            "http://client.example.com/nms/notifications/77777"
        );
        assert_eq!(sub.restart_token.as_deref(), Some("rt-0"));
        let v1 = serde_json::to_value(&sub).unwrap();
        let sub2: NmsSubscription = serde_json::from_value(v1.clone()).unwrap();
        assert_eq!(serde_json::to_value(&sub2).unwrap(), v1);
    }

    #[test]
    fn subscription_absent_relaxed_fields_parse_to_none() {
        // `NmsSubscription` has no container default: the de_with rules of the
        // `cpm_wire!` policy emit their own `default` on the relaxed fields, so
        // an absent key parses to `None` for them too.
        let sub: NmsSubscription = serde_json::from_value(serde_json::json!({
            "callbackReference": {"notifyURL": "http://client.example.com/nms/notifications/1"}
        }))
        .unwrap();
        assert!(sub.index.is_none());
        assert!(sub.inline_imdn.is_none());
        assert!(sub.object_attribute_names.is_none());
    }
}
