//! JSON-RPC params and results of Appendix B: B.1 (version negotiation),
//! B.2 (component → bus) and B.3 (bus → component notifications).
//!
//! Binary protocol values (commitments, nonces, proofs) are standard padded
//! base64 strings; decoding them is the caller's job (`bkbus_json::b64`).

use bkbus_types::{ContractVersion, EventSource, RequestedVersion};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::envelope::{Notification, WireNotificationAction};
use crate::manifest::{Grant, Launch, ListenerStatus, Pending, Strategy};
use crate::present;
use crate::trace::TraceWarning;

/// The largest WebSocket message, either direction, on the API and owner
/// sockets (§13.7 "WebSocket message"). Fixed in the slice; the Owner UI
/// plan makes it a setting.
pub const WS_MESSAGE_BYTES: usize = 8 * 1024 * 1024;

// ---- B.1

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloParams {
    /// Offered protocol versions: any JSON-profile integers, so an unknown
    /// large one cannot hide a supported one (B.1; Sol 03 round 41 #2).
    pub versions: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloResult {
    pub version: u32,
    pub paired: bool,
}

// ---- B.2: pairing

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairParams {
    pub participant_id: String,
    pub name: String,
    /// `"primary"` or a `components` key.
    pub component: String,
    pub component_name: String,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub launch: Option<Launch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairResult {
    pub pairing_id: String,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub bus_proofs: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairCommitParams {
    pub pairing_id: String,
    /// `SHA-256(nonceC)`, base64.
    pub commitment: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairCommitResult {
    pub nonce_b: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairRevealParams {
    pub pairing_id: String,
    pub nonce_c: String,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub join_proof: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairRevealResult {
    pub challenge_required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairConfirmParams {
    pub pairing_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchChallengeParams {
    pub verification_id: String,
    pub proof: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueJoinTokenResult {
    pub token: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairChallengeParams {
    pub pairing_id: String,
    pub proof: String,
}

// ---- B.2: management

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterParams {
    /// Kept as a value: the content hash is over its canonical form, and
    /// `bkbus_manifest::validate_manifest` reads it.
    pub manifest: Value,
    /// A zip archive, standard base64.
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub bundle: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterResult {
    pub grants: Vec<Grant>,
    pub pending: Vec<Pending>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetEnabledParams {
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServeParams {
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub wake_entries: Option<Vec<ServeEntry>>,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub notification_actions: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServeEntry {
    pub name: String,
    /// Entry contract versions this component handles (§10.1).
    pub versions: Vec<ContractVersion>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrantsResult {
    pub grants: Vec<Grant>,
    pub pending: Vec<Pending>,
    pub listeners: Vec<ListenerStatus>,
}

/// B.3 `grantsChanged` carries the same members as the `grants` result.
pub type GrantsChangedParams = GrantsResult;

// ---- B.2: operations

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishParams {
    pub topic: String,
    pub schema_version: RequestedVersion,
    pub payload: Value,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    /// Any positive JSON integer; the bus clamps it to 24 hours (§7.1).
    pub expires_in_ms: Option<u64>,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub trace_token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishResult {
    pub event_id: String,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub trace_warning: Option<TraceWarning>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectParams {
    pub topic: String,
    pub schema_version: RequestedVersion,
    pub payload: Value,
    pub strategy: Strategy,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    /// The caller's overall timeout, any positive JSON integer; the bus takes the minimum with the policy (§8.5).
    pub timeout_ms: Option<u64>,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub trace_token: Option<String>,
}

/// §8.3. `value` is absent when the strategy yields nothing; `null` is an answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectResult {
    #[serde(default, deserialize_with = "present::value", skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    pub responses: Vec<CollectResponse>,
    pub responses_truncated: bool,
    pub eligible: u32,
    pub answered: u32,
    pub abstained: u32,
    pub timed_out: u32,
    pub failed: u32,
    pub cancelled: u32,
    pub dropped_from_value: u32,
    pub complete: bool,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub trace_warning: Option<TraceWarning>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectResponse {
    pub index: u32,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PipeParams {
    pub topic: String,
    pub schema_version: RequestedVersion,
    pub payload: Value,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    /// The caller's overall timeout, any positive JSON integer; the bus takes the minimum with the policy (§8.5).
    pub timeout_ms: Option<u64>,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub trace_token: Option<String>,
}

/// §8.4. `aborted` is always present (`null` when the pipe was not aborted).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PipeResult {
    pub value: Value,
    pub aborted: Option<PipeAborted>,
    pub steps: Vec<PipeStepStatus>,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub trace_warning: Option<TraceWarning>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PipeAborted {
    pub at_index: u32,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PipeStepStatus {
    Modified,
    Unchanged,
    SkippedTimeout,
    SkippedError,
    SkippedInvalid,
    SkippedRefused,
    Aborted,
    NotRun,
}

/// The `wake` request a waker sends (B.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WakeParams {
    pub participant: String,
    pub entry: String,
    pub entry_version: RequestedVersion,
    pub payload: Value,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub trace_token: Option<String>,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WakeResult {
    pub wake_id: String,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub trace_warning: Option<TraceWarning>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyParams {
    pub notification: Notification,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub trace_token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyResult {
    pub notification_id: String,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub trace_warning: Option<TraceWarning>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AckOutcome {
    Ok,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AckParams {
    /// A `wakeDeliveryId` or an `actionDeliveryId`.
    pub id: String,
    pub outcome: AckOutcome,
    /// At most 1 KiB.
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

// ---- B.2: KV (§9.4)

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KvKeyParams {
    pub key: String,
}

pub type KvGetParams = KvKeyParams;
pub type KvDeleteParams = KvKeyParams;

/// `{ found: false } | { found: true; value }`: the `kv.get` result and the
/// `expected` member of `kv.compareAndSet`. A stored `null` is `Found(Null)`.
#[derive(Debug, Clone, PartialEq)]
pub enum KvExpected {
    NotFound,
    Found(Value),
}

pub type KvGetResult = KvExpected;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct KvFoundRepr {
    found: bool,
    #[serde(default, deserialize_with = "present::value", skip_serializing_if = "Option::is_none")]
    value: Option<Value>,
}

impl Serialize for KvExpected {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            KvExpected::NotFound => KvFoundRepr { found: false, value: None }.serialize(s),
            KvExpected::Found(v) => KvFoundRepr { found: true, value: Some(v.clone()) }.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for KvExpected {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match KvFoundRepr::deserialize(d)? {
            KvFoundRepr { found: false, value: None } => Ok(KvExpected::NotFound),
            KvFoundRepr { found: true, value: Some(v) } => Ok(KvExpected::Found(v)),
            KvFoundRepr { found: false, value: Some(_) } => Err(D::Error::custom("`value` with `found: false`")),
            KvFoundRepr { found: true, value: None } => Err(D::Error::missing_field("value")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KvSetParams {
    pub key: String,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KvListParams {
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KvListResult {
    pub keys: Vec<String>,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KvCompareAndSetParams {
    pub key: String,
    pub expected: KvExpected,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KvCompareAndSetResult {
    pub ok: bool,
}

// ---- B.3

/// The `action(...)` notification (B.3); answered with `ack(actionDeliveryId)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionDeliveryParams {
    pub action_delivery_id: String,
    pub action: WireNotificationAction,
    pub timeout_ms: u32,
    pub trace_token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelParams {
    /// A `wakeDeliveryId` or an `actionDeliveryId`.
    pub id: String,
}

/// The delivered `wake(...)` notification (B.3); answered with `ack(wakeDeliveryId)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WakeDeliveryParams {
    pub wake_delivery_id: String,
    pub wake_id: String,
    pub entry: String,
    pub entry_version: ContractVersion,
    pub payload: Value,
    pub source: EventSource,
    pub timeout_ms: u32,
    pub trace_token: String,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedParams {
    pub pairing_id: String,
    pub approved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchChallengePendingParams {
    pub verification_id: String,
}

/// An empty params or result object (`{}`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Empty {}
