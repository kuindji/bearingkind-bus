//! Topic policy (§6.3): checks a declared `PartialTopicPolicy` against its
//! topic, and fills in the defaults, keeping the bus-dependent ones symbolic
//! (§6.5) so that a bus-wide setting never invalidates a grant.

use std::collections::{BTreeMap, BTreeSet};

use bkbus_proto::{
    Band, BusError, Capability, ErrorCode, OnStepFailure, PartialTopicPolicy, Strategy, TopicMode, TriggerableBy,
};
use bkbus_schema::CompiledSchema;
use serde::{Serialize, Serializer};
use serde_json::{Map, Value, json};

/// The bus maximum for one listener invocation (§8.5), the default the owner may change.
pub const BUS_MAX_LISTENER_TIMEOUT_MS: u64 = 5_000;
/// The bus maximum for a whole collect or pipe (§8.5), the default the owner may change.
pub const BUS_MAX_TOTAL_TIMEOUT_MS: u64 = 10_000;
/// The largest collect answer (§8.3).
pub const MAX_ANSWER_BYTES: u32 = 65_536;

/// A policy value as declared, or a default recorded symbolically (§6.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sym<T> {
    Declared(T),
    /// The bus maximum for the mode (§8.5), recorded as `"bus-max"`.
    BusMax,
    /// Every strategy compatible with the result schema (§8.3), recorded as `"all-compatible"`.
    AllCompatible,
}

/// How `declared_form` records a fixed default the publisher left out.
pub const DEFAULT_SYMBOL: &str = "default";

impl<T: Serialize> Serialize for Sym<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Sym::Declared(v) => v.serialize(s),
            Sym::BusMax => s.serialize_str("bus-max"),
            Sym::AllCompatible => s.serialize_str("all-compatible"),
        }
    }
}

/// A topic's policy with every default applied (for running and for the
/// catalogue), and the declaration it came from (for `declared_form`). The
/// mode-specific fields are `None` for the other modes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectivePolicy {
    pub triggerable_by: TriggerableBy,
    pub grantable_views: BTreeMap<Capability, Vec<String>>,
    /// Collect and pipe only; empty for dispatch.
    pub bands: Vec<Band>,
    /// Collect only (other modes carry `AllCompatible`, left out of `declared_form`).
    pub strategies: Sym<Vec<Strategy>>,
    pub max_listener_timeout_ms: Sym<u64>,
    /// Collect and pipe only (`BusMax` for dispatch, left out of `declared_form`).
    pub max_total_timeout_ms: Sym<u64>,
    pub pipe_on_step_failure: Option<OnStepFailure>,
    pub pipe_allow_abort: Option<bool>,
    pub pipe_return_view: Option<String>,
    pub collect_max_answer_bytes: Option<u32>,
    pub exportable: bool,
    pub mode: TopicMode,
    /// The policy as written in the manifest (empty when absent).
    pub declared: PartialTopicPolicy,
}

impl EffectivePolicy {
    /// The snapshot grants record and the topic contract hash covers (§6.5):
    /// every field that applies to the topic's mode, under its manifest key,
    /// "as declared". A field the publisher left out is recorded symbolically:
    /// `"bus-max"` for the timeouts, `"all-compatible"` for `strategies`, and
    /// `"default"` for the fixed defaults of §6.3. So writing a default out
    /// explicitly is a policy change, like any other edit.
    pub fn declared_form(&self) -> Value {
        let d = &self.declared;
        let or_default = |v: Option<Value>| v.unwrap_or_else(|| json!(DEFAULT_SYMBOL));
        let mut m = Map::new();
        let mut put = |k: &str, v: Value| {
            m.insert(k.to_owned(), v);
        };
        put("triggerableBy", or_default(d.triggerable_by.map(|v| json!(v))));
        put("grantableViews", or_default(d.grantable_views.as_ref().map(|v| json!(v))));
        put("maxListenerTimeoutMs", json!(self.max_listener_timeout_ms));
        put("exportable", or_default(d.exportable.map(|v| json!(v))));
        if self.mode != TopicMode::Dispatch {
            put("bands", or_default(d.bands.as_ref().map(|v| json!(v))));
            put("maxTotalTimeoutMs", json!(self.max_total_timeout_ms));
        }
        if self.mode == TopicMode::Collect {
            put("strategies", json!(self.strategies));
            put("collect.maxAnswerBytes", or_default(d.collect_max_answer_bytes.map(|v| json!(v))));
        }
        if self.mode == TopicMode::Pipe {
            put("pipe.onStepFailure", or_default(d.pipe_on_step_failure.map(|v| json!(v))));
            put("pipe.allowAbort", or_default(d.pipe_allow_abort.map(|v| json!(v))));
            put("pipe.returnView", or_default(d.pipe_return_view.as_ref().map(|v| json!(v))));
        }
        Value::Object(m)
    }
}

/// Whether a result schema is compatible with a strategy (§8.3): `merge`
/// needs a root of `"type": "object"`, `concat` of `"type": "array"`; a type
/// array or a root combinator makes it compatible with neither.
pub(crate) fn compatible(strategy: Strategy, result: &CompiledSchema) -> bool {
    let needs = match strategy {
        Strategy::Merge => "object",
        Strategy::Concat => "array",
        _ => return true,
    };
    let root = result.resolved_root();
    let combinator = ["allOf", "anyOf", "oneOf", "not", "if"].iter().any(|k| root.get(*k).is_some());
    !combinator && result.root_type() == Some(needs)
}

fn bad(at: &str, msg: impl std::fmt::Display) -> BusError {
    BusError::new(ErrorCode::InvalidManifest, format!("{at}: {msg}"))
}

fn no_duplicates<T: Ord + std::fmt::Debug>(at: &str, items: &[T]) -> Result<(), BusError> {
    let mut seen = BTreeSet::new();
    for i in items {
        if !seen.insert(i) {
            return Err(bad(at, format!("{i:?} is listed twice")));
        }
    }
    Ok(())
}

/// Checks the declared policy of a topic and applies the defaults of §6.3.
/// `at` is the JSON path of the `policy` member, for messages. `views` holds
/// every view of the topic, `"full"` included.
pub(crate) fn resolve(
    at: &str,
    mode: TopicMode,
    declared: Option<&PartialTopicPolicy>,
    views: &BTreeMap<String, Vec<String>>,
    result_schema: Option<&CompiledSchema>,
) -> Result<EffectivePolicy, BusError> {
    let empty = PartialTopicPolicy::default();
    let p = declared.unwrap_or(&empty);
    let own = Capability::for_mode(mode);

    // Keys outside their mode (gap #6).
    let not_for = |key: &str, modes: &str| bad(at, format!("`{key}` applies to {modes} topics only"));
    if mode == TopicMode::Dispatch {
        if p.bands.is_some() {
            return Err(not_for("bands", "collect and pipe"));
        }
        if p.max_total_timeout_ms.is_some() {
            return Err(not_for("maxTotalTimeoutMs", "collect and pipe"));
        }
    }
    if mode != TopicMode::Collect {
        if p.strategies.is_some() {
            return Err(not_for("strategies", "collect"));
        }
        if p.collect_max_answer_bytes.is_some() {
            return Err(not_for("collect.maxAnswerBytes", "collect"));
        }
    }
    if mode != TopicMode::Pipe {
        for (key, present) in [
            ("pipe.onStepFailure", p.pipe_on_step_failure.is_some()),
            ("pipe.allowAbort", p.pipe_allow_abort.is_some()),
            ("pipe.returnView", p.pipe_return_view.is_some()),
        ] {
            if present {
                return Err(not_for(key, "pipe"));
            }
        }
    }

    let grantable_views = match &p.grantable_views {
        Some(g) => {
            for (cap, list) in g {
                let gat = format!("{at}/grantableViews/{}", cap.as_str());
                if *cap != own && *cap != Capability::Export {
                    return Err(bad(&gat, format!("a {} topic grants only {} and export", mode.as_str(), own.as_str())));
                }
                no_duplicates(&gat, list)?;
                if let Some(v) = list.iter().find(|v| !views.contains_key(*v)) {
                    return Err(bad(&gat, format!("no view named {v:?}")));
                }
            }
            g.clone()
        }
        // `["full"]` plus every declared view, for the topic's own capability only.
        None => BTreeMap::from([(
            own,
            std::iter::once("full".to_owned()).chain(views.keys().filter(|v| *v != "full").cloned()).collect(),
        )]),
    };

    let bands = match (&p.bands, mode) {
        (_, TopicMode::Dispatch) => Vec::new(),
        (Some(b), _) => {
            no_duplicates(&format!("{at}/bands"), b)?;
            b.clone()
        }
        (None, _) => vec![Band::Normal],
    };

    let strategies = match &p.strategies {
        Some(list) => {
            let sat = format!("{at}/strategies");
            no_duplicates(&sat, list)?;
            let result = result_schema.expect("a collect topic has a result schema");
            if let Some(s) = list.iter().find(|s| !compatible(**s, result)) {
                return Err(bad(&sat, format!("{} is not compatible with the result schema (§8.3)", json!(s))));
            }
            Sym::Declared(list.clone())
        }
        None => Sym::AllCompatible,
    };

    // Declared timeouts are caps: the deadline is the smallest of the
    // listener's timeoutMs, this, and the bus maximum for the mode, which the
    // owner may change (§8.5). So any positive value is valid here.
    let cap = |key: &str, v: Option<u64>| match v {
        Some(0) => Err(bad(&format!("{at}/{key}"), "must be at least 1")),
        Some(ms) => Ok(Sym::Declared(ms)),
        None => Ok(Sym::BusMax),
    };
    let max_listener_timeout_ms = cap("maxListenerTimeoutMs", p.max_listener_timeout_ms)?;
    let max_total_timeout_ms = cap("maxTotalTimeoutMs", p.max_total_timeout_ms)?;

    let (mut pipe_on_step_failure, mut pipe_allow_abort, mut pipe_return_view) = (None, None, None);
    if mode == TopicMode::Pipe {
        let failure = p.pipe_on_step_failure.unwrap_or(OnStepFailure::Skip);
        let allow = p.pipe_allow_abort.unwrap_or(false);
        if failure == OnStepFailure::Abort && !allow {
            return Err(bad(at, "`pipe.onStepFailure: abort` requires `pipe.allowAbort: true` (§6.3)"));
        }
        let view = p.pipe_return_view.clone().unwrap_or_else(|| "full".to_owned());
        if !views.contains_key(&view) {
            return Err(bad(&format!("{at}/pipe.returnView"), format!("no view named {view:?}")));
        }
        (pipe_on_step_failure, pipe_allow_abort, pipe_return_view) = (Some(failure), Some(allow), Some(view));
    }

    let collect_max_answer_bytes = match (mode, p.collect_max_answer_bytes) {
        // §6.3 sets only the upper bound: 0 is valid (every answer fails,
        // abstentions still count).
        (TopicMode::Collect, Some(n)) if n <= MAX_ANSWER_BYTES => Some(n),
        (TopicMode::Collect, Some(n)) => {
            return Err(bad(&format!("{at}/collect.maxAnswerBytes"), format!("{n} is over {MAX_ANSWER_BYTES}")));
        }
        (TopicMode::Collect, None) => Some(MAX_ANSWER_BYTES),
        _ => None,
    };

    Ok(EffectivePolicy {
        triggerable_by: p.triggerable_by.unwrap_or(TriggerableBy::PublisherOnly),
        grantable_views,
        bands,
        strategies,
        max_listener_timeout_ms,
        max_total_timeout_ms,
        pipe_on_step_failure,
        pipe_allow_abort,
        pipe_return_view,
        collect_max_answer_bytes,
        exportable: p.exportable.unwrap_or(false),
        mode,
        declared: p.clone(),
    })
}
