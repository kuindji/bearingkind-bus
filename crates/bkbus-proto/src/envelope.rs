//! Events, notifications and notification actions (Appendix A, §7.1, §10.4).

use bkbus_json::JsonError;
use bkbus_types::{NotificationAction, TraceInfo};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::present;
use crate::trace::ChainEntry;

/// An event as the bus holds it (§7.1, Appendix A). Listeners receive the
/// projection, `DeliveredEnvelope` (§7.2: trace reduced to `{traceId, hops}`,
/// no `signature`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Envelope {
    pub id: String,
    pub topic: String,
    pub schema_version: u32,
    pub mode: String,
    pub source: EnvelopeSource,
    pub time: String,
    pub expires_at: String,
    pub trace: EnvelopeTrace,
    pub payload: Value,
    /// Present only on events that crossed a bridge (§14.2); `null` otherwise.
    /// Required and written in both cases.
    #[serde(deserialize_with = "present::nullable")]
    pub signature: Option<EventSignature>,
}

/// The origin node's signature over the export envelope (§14.2). The export
/// envelope itself (`view`, `viewSchemaHash`, `trace.chainLength`) is a
/// different type, added with bridges (M2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventSignature {
    /// The origin's node ID.
    pub key_id: String,
    pub alg: SignatureAlg,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignatureAlg {
    #[serde(rename = "ES256")]
    Es256,
}

/// The full trace context of §7.1 and §12.1. `chain` names the listeners
/// (grantee, listener ID); trace tokens carry `ChainKey`s instead (§12.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnvelopeTrace {
    pub trace_id: String,
    pub generation: String,
    /// `null` for a node with no cause; required and always written.
    #[serde(deserialize_with = "present::nullable")]
    pub caused_by: Option<String>,
    pub hops: u32,
    pub chain: Vec<ChainEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnvelopeSource {
    pub node: String,
    pub participant: String,
    pub verified: bool,
}

/// A notification (§10.4, Appendix A).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Notification {
    pub title: String,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<NotificationButton>>,
    #[serde(default, deserialize_with = "present::value", skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NotificationButton {
    pub id: String,
    pub label: String,
}

/// The wire form of `bkbus_types::NotificationAction`: `data` is a JSON
/// value here, JSON text there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireNotificationAction {
    pub notification_id: String,
    pub action_id: String,
    #[serde(default, deserialize_with = "present::value", skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    pub trace: TraceInfo,
}

impl TryFrom<&NotificationAction> for WireNotificationAction {
    type Error = JsonError;

    fn try_from(a: &NotificationAction) -> Result<Self, JsonError> {
        Ok(WireNotificationAction {
            notification_id: a.notification_id.clone(),
            action_id: a.action_id.clone(),
            data: a.data.as_deref().map(bkbus_json::parse).transpose()?,
            trace: a.trace.clone(),
        })
    }
}
