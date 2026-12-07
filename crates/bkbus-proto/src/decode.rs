//! Decoding typed values from JSON at the bus's boundaries (JSON-RPC params,
//! manifests, owner CLI inputs).
//!
//! Serde reads a struct, and an internally tagged enum, from an array of its
//! fields in order as readily as from an object, so `[1, "com.example", …]`
//! would decode as a `Manifest`. Every type the bus decodes from outside
//! implements `Inbound`, which lists the positions where the spec has an
//! object; `decode` checks them before deserializing. Arbitrary JSON values
//! (payloads, schemas, examples, `data`) are not searched.

use serde::de::DeserializeOwned;
use serde_json::Value;

/// A type decoded from outside the bus.
pub trait Inbound: DeserializeOwned {
    /// JSON pointer patterns of the members that must be objects; `""` is the
    /// root, `*` any array element or object member. A leading `?` allows
    /// `null` there too (a required member that may be `null`).
    const OBJECTS: &'static [&'static str];
}

/// Where decoding failed (a JSON pointer, `""` at the root) and why.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}{message}", if path.is_empty() { String::new() } else { format!("{path}: ") })]
pub struct DecodeError {
    pub path: String,
    pub message: String,
}

fn require(v: &Value, pattern: &[&str], nullable: bool, at: &str) -> Result<(), DecodeError> {
    let Some((first, rest)) = pattern.split_first() else {
        return if v.is_object() || (nullable && v.is_null()) {
            Ok(())
        } else {
            Err(DecodeError { path: at.to_owned(), message: "must be an object".to_owned() })
        };
    };
    let children: Vec<(String, &Value)> = match (v, *first) {
        (Value::Array(a), "*") => a.iter().enumerate().map(|(i, x)| (i.to_string(), x)).collect(),
        (Value::Object(m), "*") => m.iter().map(|(k, x)| (escape(k), x)).collect(),
        (Value::Object(m), key) => m.get(key).map(|x| vec![(escape(key), x)]).unwrap_or_default(),
        _ => Vec::new(), // a wrong container is reported by the deserializer
    };
    for (k, x) in children {
        require(x, rest, nullable, &format!("{at}/{k}"))?;
    }
    Ok(())
}

/// Checks the object positions of `T`.
pub fn require_objects<T: Inbound>(v: &Value) -> Result<(), DecodeError> {
    for pattern in T::OBJECTS {
        let (nullable, pattern) = match pattern.strip_prefix('?') {
            Some(p) => (true, p),
            None => (false, *pattern),
        };
        let segments: Vec<&str> = pattern.split('/').skip(1).collect();
        require(v, &segments, nullable, "")?;
    }
    Ok(())
}

/// Decodes `T` from `v`: the object positions first, then serde, with the
/// failing member's path in the error.
pub fn decode<T: Inbound>(v: &Value) -> Result<T, DecodeError> {
    require_objects::<T>(v)?;
    serde_path_to_error::deserialize(v).map_err(|e| DecodeError { path: pointer(e.path()), message: e.into_inner().to_string() })
}

/// One JSON pointer reference token (RFC 6901): `~` is `~0`, `/` is `~1`.
pub fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// The serde path as a JSON pointer (RFC 6901), the form `require` reports.
fn pointer(path: &serde_path_to_error::Path) -> String {
    use serde_path_to_error::Segment;
    let mut out = String::new();
    for seg in path.iter() {
        match seg {
            Segment::Seq { index } => out.push_str(&format!("/{index}")),
            Segment::Map { key } => {
                out.push('/');
                out.push_str(&escape(key));
            }
            Segment::Enum { .. } | Segment::Unknown => {}
        }
    }
    out
}

macro_rules! inbound {
    ($($t:ty => [$($p:expr),* $(,)?];)*) => { $(impl Inbound for $t { const OBJECTS: &'static [&'static str] = &[$($p),*]; })* };
}

use crate::catalogue::{DryRunInput, DryRunResult};
use crate::envelope::{Envelope, Notification};
use crate::manifest::{AutomationManifest, Manifest};
use crate::wire::*;

inbound! {
    Manifest => ["", "/components/*", "/launch", "/launch/macos", "/launch/linux", "/topics/*", "/topics/*/policy",
                 "/listeners/*", "/listeners/*/subscribe/*", "/listeners/*/retry", "/wakeEntries/*", "/requests/*"];
    AutomationManifest => ["", "/subscribe/*", "/requests/*", "/topics/*", "/topics/*/policy", "/retry"];
    HelloParams => [""];
    PairParams => ["", "/launch", "/launch/macos", "/launch/linux"];
    PairCommitParams => [""];
    PairRevealParams => [""];
    PairConfirmParams => [""];
    LaunchChallengeParams => [""];
    PairChallengeParams => [""];
    RegisterParams => [""];
    SetEnabledParams => [""];
    ServeParams => ["", "/wakeEntries/*"];
    PublishParams => [""];
    CollectParams => [""];
    PipeParams => [""];
    WakeParams => [""];
    NotifyParams => ["", "/notification", "/notification/actions/*"];
    // Hosted code's `notify` (07b decodes the host call's JSON text with `decode`).
    Notification => ["", "/actions/*"];
    // From a bridge (§14.2, M2).
    Envelope => ["", "/source", "/trace", "/trace/chain/*", "?/signature"];
    AckParams => [""];
    KvKeyParams => [""];
    KvSetParams => [""];
    KvListParams => [""];
    KvCompareAndSetParams => ["", "/expected"];
    Empty => [""];
    DryRunInput => ["", "/source"];
    // `/calls/*/result` is a `CallJudgement`: the string "would-accept" or `{refused}`.
    DryRunResult => ["", "/result", "/calls/*", "/calls/*/notification", "/calls/*/notification/actions/*", "/log/*"];
}
