//! Manifest types of Appendix C: what a participant submits with `register`,
//! the automation manifest, requests, grants and what a participant sees of them.
//!
//! The manifest types reject unknown fields (Appendix C). Rules beyond the
//! shape (lengths, grammars, defaults) are checked by `bkbus-manifest`.

use std::collections::BTreeMap;

use bkbus_json::{Hash, canonical_hash};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A participant manifest (Appendix C `Manifest`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub manifest_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub components: Option<BTreeMap<String, ComponentDeclaration>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<Launch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topics: Option<Vec<TopicDeclaration>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listeners: Option<Vec<ListenerDeclaration>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake_entries: Option<Vec<WakeEntry>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests: Option<Vec<Request>>,
}

/// An additional component (§5.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ComponentDeclaration {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macos_signing_identifier: Option<String>,
}

/// A launch target (§10.1, §10.2). Accepted inertly in the slice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Launch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macos: Option<MacLaunch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linux: Option<LinuxLaunch>,
}

/// Exactly one of the single-key objects of Appendix C.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum MacLaunch {
    #[serde(rename_all = "camelCase")]
    BundleId { bundle_id: String },
    #[serde(rename_all = "camelCase")]
    LaunchdLabel { launchd_label: String },
    Command { command: Vec<String> },
}

/// Exactly one of the single-key objects of Appendix C.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum LinuxLaunch {
    Flatpak { flatpak: String },
    #[serde(rename_all = "camelCase")]
    DbusName { dbus_name: String },
    #[serde(rename_all = "camelCase")]
    SystemdUnit { systemd_unit: String },
    Command { command: Vec<String> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TopicMode {
    Dispatch,
    Collect,
    Pipe,
}

impl TopicMode {
    pub fn as_str(self) -> &'static str {
        match self {
            TopicMode::Dispatch => "dispatch",
            TopicMode::Collect => "collect",
            TopicMode::Pipe => "pipe",
        }
    }
}

/// A topic as declared in a manifest (§6.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TopicDeclaration {
    pub name: String,
    pub mode: TopicMode,
    pub schema_version: u32,
    pub schema: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_schema: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub views: Option<BTreeMap<String, Vec<String>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<PartialTopicPolicy>,
    pub doc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub examples: Option<Vec<Value>>,
}

/// Capabilities of §11.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Capability {
    Observe,
    Respond,
    Transform,
    Trigger,
    Wake,
    Notify,
    Export,
    Import,
}

impl Capability {
    pub fn as_str(self) -> &'static str {
        match self {
            Capability::Observe => "observe",
            Capability::Respond => "respond",
            Capability::Transform => "transform",
            Capability::Trigger => "trigger",
            Capability::Wake => "wake",
            Capability::Notify => "notify",
            Capability::Export => "export",
            Capability::Import => "import",
        }
    }

    /// The capability a subscription to a topic of this mode needs:
    /// observe (dispatch), respond (collect), transform (pipe).
    pub fn for_mode(mode: TopicMode) -> Capability {
        match mode {
            TopicMode::Dispatch => Capability::Observe,
            TopicMode::Collect => Capability::Respond,
            TopicMode::Pipe => Capability::Transform,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TriggerableBy {
    PublisherOnly,
    Granted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Band {
    First,
    Normal,
    Last,
}

/// Collect strategies (§8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Strategy {
    All,
    First,
    Last,
    FirstNonEmpty,
    Merge,
    Concat,
}

impl Strategy {
    pub const ALL: [Strategy; 6] =
        [Strategy::All, Strategy::First, Strategy::Last, Strategy::FirstNonEmpty, Strategy::Merge, Strategy::Concat];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OnStepFailure {
    Skip,
    Abort,
}

/// `TopicPolicy` as written in a manifest: every field optional, the dotted
/// keys literal (§6.3, Appendix A).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PartialTopicPolicy {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triggerable_by: Option<TriggerableBy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grantable_views: Option<BTreeMap<Capability, Vec<String>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bands: Option<Vec<Band>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategies: Option<Vec<Strategy>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_listener_timeout_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_total_timeout_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exportable: Option<bool>,
    #[serde(rename = "pipe.onStepFailure", default, skip_serializing_if = "Option::is_none")]
    pub pipe_on_step_failure: Option<OnStepFailure>,
    #[serde(rename = "pipe.allowAbort", default, skip_serializing_if = "Option::is_none")]
    pub pipe_allow_abort: Option<bool>,
    #[serde(rename = "pipe.returnView", default, skip_serializing_if = "Option::is_none")]
    pub pipe_return_view: Option<String>,
    #[serde(rename = "collect.maxAnswerBytes", default, skip_serializing_if = "Option::is_none")]
    pub collect_max_answer_bytes: Option<u32>,
}

/// `TopicPolicy` with its defaults filled in, as the catalogue shows it
/// (Appendix E). The mode-specific fields are present only for their modes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TopicPolicy {
    pub triggerable_by: TriggerableBy,
    pub grantable_views: BTreeMap<Capability, Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bands: Option<Vec<Band>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategies: Option<Vec<Strategy>>,
    pub max_listener_timeout_ms: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_total_timeout_ms: Option<u32>,
    pub exportable: bool,
    #[serde(rename = "pipe.onStepFailure", default, skip_serializing_if = "Option::is_none")]
    pub pipe_on_step_failure: Option<OnStepFailure>,
    #[serde(rename = "pipe.allowAbort", default, skip_serializing_if = "Option::is_none")]
    pub pipe_allow_abort: Option<bool>,
    #[serde(rename = "pipe.returnView", default, skip_serializing_if = "Option::is_none")]
    pub pipe_return_view: Option<String>,
    #[serde(rename = "collect.maxAnswerBytes", default, skip_serializing_if = "Option::is_none")]
    pub collect_max_answer_bytes: Option<u32>,
}

/// A hosted listener (§9.2). Participant manifests with listeners are
/// rejected in the M1 slice (§20); the type exists for the wire shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListenerDeclaration {
    pub id: String,
    pub module: String,
    pub subscribe: Vec<Subscription>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry: Option<Retry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Retry {
    pub max: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Subscription {
    pub topic: String,
    pub view: String,
    pub schema_versions: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<Band>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<String>>,
}

/// `automation.json` (§9.6, Appendix C).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutomationManifest {
    pub manifest_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub module: String,
    pub subscribe: Vec<Subscription>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests: Option<Vec<Request>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topics: Option<Vec<TopicDeclaration>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry: Option<Retry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WakeableBy {
    #[serde(rename = "self")]
    SelfOnly,
    Automations,
    Granted,
}

/// A wake entry (§10.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WakeEntry {
    pub name: String,
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wakeable_by: Option<WakeableBy>,
    pub schema: Value,
    pub doc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub examples: Option<Vec<Value>>,
    pub max_per_hour: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activates: Option<bool>,
}

/// A request (§11.3), tagged by `capability`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "capability", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Request {
    Observe {
        topic: String,
        view: String,
        reason: String,
    },
    Respond {
        topic: String,
        view: String,
        reason: String,
    },
    Transform {
        topic: String,
        view: String,
        reason: String,
    },
    Trigger {
        topic: String,
        reason: String,
    },
    Wake {
        target: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entry_versions: Option<Vec<u32>>,
        reason: String,
    },
    Notify {
        reason: String,
    },
    Export {
        topic: String,
        view: String,
        reason: String,
    },
    Import {
        remote_topic: String,
        view: String,
        reason: String,
    },
}

impl Request {
    pub fn capability(&self) -> Capability {
        match self {
            Request::Observe { .. } => Capability::Observe,
            Request::Respond { .. } => Capability::Respond,
            Request::Transform { .. } => Capability::Transform,
            Request::Trigger { .. } => Capability::Trigger,
            Request::Wake { .. } => Capability::Wake,
            Request::Notify { .. } => Capability::Notify,
            Request::Export { .. } => Capability::Export,
            Request::Import { .. } => Capability::Import,
        }
    }

    pub fn reason(&self) -> &str {
        match self {
            Request::Observe { reason, .. }
            | Request::Respond { reason, .. }
            | Request::Transform { reason, .. }
            | Request::Trigger { reason, .. }
            | Request::Wake { reason, .. }
            | Request::Notify { reason }
            | Request::Export { reason, .. }
            | Request::Import { reason, .. } => reason,
        }
    }
}

/// What a participant sees of a pending request (Appendix C).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Pending {
    Subscription {
        listener_id: String,
        topic: String,
        view: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fields: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        band: Option<Band>,
    },
    Request {
        request: Request,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ListenerState {
    Active,
    Inactive,
    Suspended,
    LoadFailed,
}

/// The participant's own listeners (Appendix C).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListenerStatus {
    pub listener_id: String,
    pub state: ListenerState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub subscriptions: Vec<SubscriptionStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionStatus {
    pub topic: String,
    pub active: bool,
}

/// The entry contract a `wake` grant records (§10.1, Appendix C
/// `Grant.entryContract`); hashes as 64 lowercase hex characters (amendment 0008).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EntryContract {
    pub version: u32,
    pub schema_hash: Hash,
    /// `sha256(doc as UTF-8 bytes)`.
    pub doc_hash: Hash,
    pub max_per_hour: u32,
    pub activates: bool,
    pub wakeable_by: WakeableBy,
}

/// How an entry contract changed between two manifest versions (§10.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContractChange {
    Same,
    /// Only `maxPerHour` went down and/or `activates` went from true to false.
    Narrowing,
    Changed,
}

impl EntryContract {
    /// `canonical_hash` of the contract's JSON (the six Appendix C keys).
    pub fn contract_hash(&self) -> Hash {
        let v = serde_json::to_value(self).expect("an entry contract serializes");
        canonical_hash(&v)
    }

    /// The one classification of an entry contract change (§10.1). Only the
    /// two named narrowings are allowed without a new version; narrowing
    /// `wakeableBy` is `Changed`.
    pub fn change_from(&self, old: &EntryContract) -> ContractChange {
        if self == old {
            return ContractChange::Same;
        }
        let fixed_equal = self.version == old.version
            && self.schema_hash == old.schema_hash
            && self.doc_hash == old.doc_hash
            && self.wakeable_by == old.wakeable_by;
        let max_ok = self.max_per_hour <= old.max_per_hour;
        let activates_ok = self.activates == old.activates || (old.activates && !self.activates);
        if fixed_equal && max_ok && activates_ok {
            ContractChange::Narrowing
        } else {
            ContractChange::Changed
        }
    }
}

/// The target's verification status at approval (§5.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetStatus {
    pub verified: bool,
    pub provenance: String,
}

/// A grant (§11.2, Appendix C): the request it answers plus what was approved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    #[serde(flatten)]
    pub request: Request,
    pub grantee: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_version: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_fields: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field_schema_hashes: Option<BTreeMap<String, Hash>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload_schema_hash: Option<Hash>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_schema_hash: Option<Hash>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_contract: Option<EntryContract>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_view_fields: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake_limit_per_hour: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_status: Option<TargetStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_view_field_schema_hashes: Option<BTreeMap<String, Hash>>,
    /// The relevant policy fields as declared, defaults symbolic (§6.5): the
    /// value of `bkbus_manifest::EffectivePolicy::declared_form()`, restricted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_snapshot: Option<Value>,
    pub revision: u32,
    pub original_approval_id: String,
    pub approved_for_version: String,
    pub approved_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    pub suspended: bool,
}
