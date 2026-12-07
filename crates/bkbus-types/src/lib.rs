//! Plain host-boundary data (00, "bkbus-types"): the types the component
//! runtime, the worker channel, the wire protocol and the core share.
//!
//! Every type is `postcard`-compatible: JSON crosses as text (never a
//! `serde_json::Value`), and no type uses `untagged`, `flatten` or
//! `skip_serializing_if`, since postcard is not self-describing.

use serde::{Deserialize, Serialize};

/// A topic schema version or wake-entry contract version. Appendix D.1's
/// WIT types `schema-version` as `u32`, so a version above `u32::MAX` could
/// never reach hosted code; manifests refuse one (spec-gaps #72, Sol 03
/// rounds 35 #4 and 36 #5).
pub type ContractVersion = u32;

/// A version a caller names in a request (`publish`, `collect`, `pipe`,
/// `wake`): any integer of the JSON profile, so an out-of-range one decodes
/// and reaches authorization, where it is `schema-version-conflict` after the
/// grant check (§8.2), never an invalid-params refusal (Sol 03 round 37 #3).
pub type RequestedVersion = i64;

/// A component's compiled code (§9.2); `compile_component` refuses more.
pub const MAX_CODE_BYTES: u64 = 16 << 20;
/// A grantee's compiled code in total (§9.2).
pub const MAX_GRANTEE_CODE_BYTES: u64 = 32 << 20;
/// Worker-channel framing allowance (06): a frame holds at most
/// `MAX_GRANTEE_CODE_BYTES + FRAME_OVERHEAD` bytes.
pub const FRAME_OVERHEAD: u64 = 1 << 20;

/// The one grantee code-size check (§9.2: a grantee's compiled code is
/// limited to 32 MiB in total). Callers: 05b's `compile_js`, 07a's
/// `check_grantee_code`, 07b's `WorkerSpec` sum.
pub fn check_grantee_code_size(total: u64) -> Result<(), LoadError> {
    if total > MAX_GRANTEE_CODE_BYTES {
        Err(LoadError::CodeTooLarge(total))
    } else {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BusErrorWire {
    pub code: String,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModuleKind {
    Component,
    JavaScript,
}

/// The handler interfaces a module exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandlerSet {
    pub dispatch: bool,
    pub collect: bool,
    pub pipe: bool,
    pub action: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HandlerMode {
    Dispatch,
    Action,
    Collect,
    Pipe,
}

impl HandlerMode {
    /// Whether a handler in this mode may act (KV writes, wakes, publishes,
    /// notifications). Collect and pipe handlers are compute-only (§9.3).
    pub fn may_act(self) -> bool {
        matches!(self, HandlerMode::Dispatch | HandlerMode::Action)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceInfo {
    pub trace_id: String,
    pub hops: u32,
}

/// A topic's delivery mode (§6.2) and an envelope's `mode` (Appendix A).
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

/// Who woke an entry (B.3 `wake`): no node, the waker is local.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventSource {
    pub participant: String,
    pub verified: bool,
}

/// An event's `source` (§7.1, Appendix A, D.1 `event-source`): the node it
/// was published on, and who published it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnvelopeSource {
    pub node: String,
    pub participant: String,
    pub verified: bool,
}

/// An event as a listener receives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveredEnvelope {
    pub id: String,
    pub topic: String,
    pub schema_version: ContractVersion,
    pub mode: TopicMode,
    pub source: EnvelopeSource,
    pub time: String,
    pub expires_at: String,
    pub trace: TraceInfo,
    /// JSON text, projected to the listener's view.
    pub payload: String,
}

/// A notification action the owner chose, delivered to the action handler.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationAction {
    pub notification_id: String,
    pub action_id: String,
    /// JSON text.
    pub data: Option<String>,
    pub trace: TraceInfo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Handler {
    Dispatch(DeliveredEnvelope),
    Action(NotificationAction),
    Collect(DeliveredEnvelope),
    Pipe(DeliveredEnvelope),
}

impl Handler {
    pub fn mode(&self) -> HandlerMode {
        match self {
            Handler::Dispatch(_) => HandlerMode::Dispatch,
            Handler::Action(_) => HandlerMode::Action,
            Handler::Collect(_) => HandlerMode::Collect,
            Handler::Pipe(_) => HandlerMode::Pipe,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HandlerResult {
    None,
    /// A collect answer (JSON text), or an abstention.
    Answer(Option<String>),
    Step(StepOutput),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepOutput {
    /// `set` is JSON text of the members to set.
    Patch {
        set: String,
        remove: Vec<String>,
    },
    Unchanged,
    Abort(Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InvocationOutcome {
    Ok(HandlerResult),
    Error(String),
    Trap(String),
    Timeout,
}

/// Why a module cannot be loaded. `Display` is the reason text `register`
/// and proposals report (§9.2: "naming the module and the reason").
#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoadError {
    #[error("not a valid component: {0}")]
    InvalidComponent(String),
    #[error("imports {0}, which is not permitted")]
    ForbiddenImport(String),
    #[error("exports no handler interface")]
    NoHandler,
    #[error("has {0} functions (limit 10000)")]
    TooManyFunctions(u32),
    #[error("function {index} has a body of {bytes} bytes (limit 262144)")]
    FunctionTooLarge { index: u32, bytes: u32 },
    /// One text for both limits: the variant carries only the size.
    #[error(
        "compiles to {0} bytes of code (limit {component} for a component, {grantee} for a grantee's code in total)",
        component = MAX_CODE_BYTES,
        grantee = MAX_GRANTEE_CODE_BYTES
    )]
    CodeTooLarge(u64),
    #[error("syntax error: {0}")]
    JsSyntax(String),
    #[error("import error: {0}")]
    JsImport(String),
    /// A module that throws while its top level is evaluated.
    #[error("top-level evaluation failed: {0}")]
    JsEvaluation(String),
    #[error("compile fuel budget exhausted")]
    FuelExhausted,
    #[error("engine error: {0}")]
    Engine(String),
}

/// A compiled module as the worker receives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledModule {
    pub kind: ModuleKind,
    /// A `cwasm`, or for JavaScript a postcard map from path to bytecode.
    pub code: Vec<u8>,
    /// `None` for a component. For JavaScript, the entry path's index among
    /// the bytecode map's keys in sorted order, so a frame carries no path
    /// outside `code`.
    pub entry: Option<u32>,
    pub handlers: HandlerSet,
    pub engine_build: String,
}

/// A host call that acts. Only dispatch and action handlers may make one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActCall {
    KvSet {
        key: String,
        value: String,
    },
    KvDelete {
        key: String,
    },
    KvCompareAndSet {
        key: String,
        expected: Option<String>,
        next: String,
    },
    Wake {
        participant: String,
        entry: String,
        payload: String,
        idempotency_key: Option<String>,
    },
    Publish {
        topic: String,
        schema_version: ContractVersion,
        payload: String,
        /// Any positive JSON integer; the bus clamps it to 24 hours (§7.1).
        expires_in_ms: Option<u64>,
    },
    /// JSON text of a `Notification`.
    Notify {
        notification: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActReply {
    Unit,
    Bool(bool),
    Id(String),
}

/// A call from a module to the host. Logs travel as `FromWorker::Log`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HostCall {
    KvGet {
        key: String,
    },
    KvList {
        prefix: Option<String>,
        cursor: Option<String>,
        limit: Option<u32>,
    },
    Act(ActCall),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HostReply {
    KvGet(Option<String>),
    KvList {
        keys: Vec<String>,
        cursor: Option<String>,
    },
    Act(ActReply),
}
