//! Trace context (§12.1, §12.2). `ChainKey` and `TraceContext` are encoded
//! with postcard inside trace tokens (07c) and never appear in a JSON-RPC
//! message, so they use no serde attribute postcard cannot honour.

use serde::{Deserialize, Serialize};

/// A keyed hash of (grantee, listener ID), the node-local chain entry of §12.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ChainKey(pub [u8; 8]);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceContext {
    pub trace_id: String,
    pub generation: String,
    pub caused_by: Option<String>,
    pub hops: u32,
    pub chain: Vec<ChainKey>,
}

/// Names, for the trace log and for computing a `ChainKey`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChainEntry {
    pub grantee: String,
    pub listener_id: String,
}

/// The only wire value is `"invalid-trace-token"` (§12.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TraceWarning {
    InvalidTraceToken,
}
