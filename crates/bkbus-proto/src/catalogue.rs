//! Owner CLI formats of Appendix E: catalogue, dry run, automation status,
//! check and propose results.

use std::collections::BTreeMap;

use bkbus_json::Hash;
use bkbus_types::{ContractVersion, EventSource, LogLevel};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::envelope::Notification;
use crate::manifest::{AutomationManifest, Grant, Pending, Request, TopicMode, TopicPolicy, WakeableBy};
use crate::present;

/// A schema with everything it references (§6.4, Appendix E): `root` is the
/// root's `bundle:` key (or a `view:` key), `resources` the whole resources.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportedSchema {
    pub root: String,
    pub resources: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalogue {
    pub catalogue_version: u32,
    pub node: String,
    pub participants: Vec<CatalogueParticipant>,
    pub automations: Vec<CatalogueAutomation>,
    pub grants: Vec<Grant>,
    pub pending: Vec<CataloguePending>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueParticipant {
    pub id: String,
    pub name: String,
    pub verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<String>,
    pub active: bool,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs_url: Option<String>,
    pub topics: Vec<CatalogueTopic>,
    pub wake_entries: Vec<CatalogueWakeEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueTopic {
    /// The full topic name.
    pub name: String,
    pub mode: TopicMode,
    pub schema_version: ContractVersion,
    pub schema: ExportedSchema,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_schema: Option<ExportedSchema>,
    /// Includes `"full"`.
    pub views: BTreeMap<String, Vec<String>>,
    pub policy: TopicPolicy,
    pub doc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub examples: Option<Vec<Value>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueWakeEntry {
    /// `"<participant>/<entry>"`.
    pub target: String,
    pub version: ContractVersion,
    pub wakeable_by: WakeableBy,
    pub schema: ExportedSchema,
    pub doc: String,
    pub max_per_hour: u32,
    pub activates: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub examples: Option<Vec<Value>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueAutomation {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub content_hash: Hash,
    pub manifest: AutomationManifest,
    pub topics: Vec<CatalogueTopic>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CataloguePending {
    pub grantee: String,
    pub pending: Pending,
}

/// The input of a dry run (Appendix E), tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum DryRunInput {
    Event {
        topic: String,
        /// The full payload, valid against the active schema.
        payload: Value,
        /// Default: the topic's publisher.
        #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
        source: Option<DryRunSource>,
    },
    Action {
        action_id: String,
        #[serde(default, deserialize_with = "present::value", skip_serializing_if = "Option::is_none")]
        data: Option<Value>,
    },
}

/// The `source` a dry-run event claims (Appendix E), a closed object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DryRunSource {
    pub participant: String,
    pub verified: bool,
}

impl From<DryRunSource> for EventSource {
    fn from(s: DryRunSource) -> EventSource {
        EventSource { participant: s.participant, verified: s.verified }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunOutcome {
    Ok,
    Error,
    Trap,
    Timeout,
    RefusedDownstream,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DryRunResult {
    pub dry_run_version: u32,
    pub outcome: RunOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    pub result: Option<DryRunHandlerResult>,
    pub calls: Vec<DryRunCall>,
    pub log: Vec<DryRunLog>,
    pub kv_after: BTreeMap<String, Value>,
    pub duration_ms: u64,
}

/// The handler's own result, by mode (Appendix E): `{ mode: "collect", answer }`
/// (`null` is an answer), `{ mode: "collect", abstain: true }`, or the pipe step.
#[derive(Debug, Clone, PartialEq)]
pub enum DryRunHandlerResult {
    CollectAnswer(Value),
    CollectAbstain,
    Pipe {
        step: DryRunPipeStep,
        patch: Option<Map<String, Value>>,
        remove: Option<Vec<String>>,
        abort_reason: Option<String>,
        /// The merged payload, validated against the topic schema.
        payload: Value,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum ResultMode {
    Collect,
    Pipe,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HandlerResultRepr {
    mode: ResultMode,
    #[serde(default, deserialize_with = "present::value", skip_serializing_if = "Option::is_none")]
    answer: Option<Value>,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    abstain: Option<bool>,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    step: Option<DryRunPipeStep>,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    patch: Option<Map<String, Value>>,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    remove: Option<Vec<String>>,
    #[serde(default, deserialize_with = "present::some", skip_serializing_if = "Option::is_none")]
    abort_reason: Option<String>,
    #[serde(default, deserialize_with = "present::value", skip_serializing_if = "Option::is_none")]
    payload: Option<Value>,
}

impl HandlerResultRepr {
    fn collect() -> Self {
        HandlerResultRepr {
            mode: ResultMode::Collect,
            answer: None,
            abstain: None,
            step: None,
            patch: None,
            remove: None,
            abort_reason: None,
            payload: None,
        }
    }
}

impl Serialize for DryRunHandlerResult {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let repr = match self {
            DryRunHandlerResult::CollectAnswer(v) => HandlerResultRepr { answer: Some(v.clone()), ..HandlerResultRepr::collect() },
            DryRunHandlerResult::CollectAbstain => HandlerResultRepr { abstain: Some(true), ..HandlerResultRepr::collect() },
            DryRunHandlerResult::Pipe { step, patch, remove, abort_reason, payload } => HandlerResultRepr {
                mode: ResultMode::Pipe,
                step: Some(*step),
                patch: patch.clone(),
                remove: remove.clone(),
                abort_reason: abort_reason.clone(),
                payload: Some(payload.clone()),
                ..HandlerResultRepr::collect()
            },
        };
        repr.serialize(s)
    }
}

impl<'de> Deserialize<'de> for DryRunHandlerResult {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let r = HandlerResultRepr::deserialize(d)?;
        let pipe_only = r.step.is_some() || r.patch.is_some() || r.remove.is_some() || r.abort_reason.is_some() || r.payload.is_some();
        match r.mode {
            ResultMode::Collect if pipe_only => Err(D::Error::custom("a collect result has no pipe members")),
            ResultMode::Collect => match (r.answer, r.abstain) {
                (Some(v), None) => Ok(DryRunHandlerResult::CollectAnswer(v)),
                (None, Some(true)) => Ok(DryRunHandlerResult::CollectAbstain),
                _ => Err(D::Error::custom("a collect result has either `answer` or `abstain: true`")),
            },
            ResultMode::Pipe => {
                if r.answer.is_some() || r.abstain.is_some() {
                    return Err(D::Error::custom("a pipe result has no collect members"));
                }
                Ok(DryRunHandlerResult::Pipe {
                    step: r.step.ok_or_else(|| D::Error::missing_field("step"))?,
                    patch: r.patch,
                    remove: r.remove,
                    abort_reason: r.abort_reason,
                    payload: r.payload.ok_or_else(|| D::Error::missing_field("payload"))?,
                })
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DryRunPipeStep {
    Modified,
    Unchanged,
    SkippedInvalid,
    Aborted,
}

/// One call the handler made, tagged by `call`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "call", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum DryRunCall {
    Wake { target: String, payload: Value, result: CallJudgement },
    Publish { topic: String, schema_version: ContractVersion, payload: Value, result: CallJudgement },
    Notify { notification: Notification, result: CallJudgement },
    Kv {
        op: KvOpName,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KvOpName {
    Get,
    List,
    Set,
    Delete,
    CompareAndSet,
}

/// `"would-accept"` or `{ "refused": <error code> }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallJudgement {
    WouldAccept,
    Refused(String),
}

const WOULD_ACCEPT: &str = "would-accept";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RefusedRepr {
    refused: String,
}


impl Serialize for CallJudgement {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            CallJudgement::WouldAccept => s.serialize_str(WOULD_ACCEPT),
            CallJudgement::Refused(code) => RefusedRepr { refused: code.clone() }.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for CallJudgement {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // The string "would-accept" or the object `{refused}`; never an array.
        match Value::deserialize(d)? {
            Value::String(s) if s == WOULD_ACCEPT => Ok(CallJudgement::WouldAccept),
            v @ Value::Object(_) => {
                let r: RefusedRepr = serde_json::from_value(v).map_err(D::Error::custom)?;
                Ok(CallJudgement::Refused(r.refused))
            }
            v => Err(D::Error::custom(format!("not a judgement: {v}"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DryRunLog {
    pub level: LogLevel,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutomationState {
    Proposed,
    Approved,
    Declined,
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RowState {
    Approved,
    Declined,
    Pending,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationStatus {
    pub id: String,
    pub state: AutomationState,
    pub content_hash: Hash,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<StatusRow>>,
    pub subscriptions: Vec<SubscriptionActivity>,
    pub requests: Vec<RequestActivity>,
    pub refused_downstream: RefusedDownstreamCounts,
    pub recent: Vec<RecentOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusRow {
    pub request: Request,
    pub state: RowState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SubscriptionInactiveReason {
    Version,
    GrantSuspended,
    NotGranted,
    PublisherInactive,
}

/// Appendix E gives requests their own closed set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RequestInactiveReason {
    Version,
    GrantSuspended,
    TargetInactive,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionActivity {
    pub topic: String,
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<SubscriptionInactiveReason>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestActivity {
    pub request: Request,
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<RequestInactiveReason>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefusedDownstreamCounts {
    #[serde(rename = "last24h")]
    pub last_24h: u32,
    #[serde(rename = "sinceApproval")]
    pub since_approval: u32,
}

/// Metadata only: error codes, never texts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentOutcome {
    pub at: String,
    pub outcome: RunOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckResult {
    pub ok: bool,
    pub problems: Vec<CheckProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckProblem {
    pub path: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposeResult {
    pub proposals: Vec<Proposal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub id: String,
    pub content_hash: Hash,
    /// The content hash the revision was based on (`--replaces <id>=<hash>`, §13.6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<Hash>,
    pub stale: bool,
}
