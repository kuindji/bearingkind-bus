//! Error codes of Appendix B.4 and the bus error value.

use std::fmt;
use std::str::FromStr;

use bkbus_types::BusErrorWire;
use serde_json::{Map, Value};

/// The string and integer codes of Appendix B.4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ErrorCode {
    UnsupportedVersion,
    NotPaired,
    IdentityMismatch,
    NotPermitted,
    NotGranted,
    PolicyForbids,
    InvalidPayload,
    InvalidManifest,
    InvalidBundle,
    ImmutableVersion,
    SchemaVersionConflict,
    TooLarge,
    RateLimited,
    Overloaded,
    HopLimit,
    KvQuotaExceeded,
    UnknownTopic,
    UnknownEntry,
    NotRunning,
    ParticipantDisabled,
    BusPaused,
}

impl ErrorCode {
    /// Every code, in the order of the B.4 table.
    pub const ALL: [ErrorCode; 21] = [
        ErrorCode::UnsupportedVersion,
        ErrorCode::NotPaired,
        ErrorCode::IdentityMismatch,
        ErrorCode::NotPermitted,
        ErrorCode::NotGranted,
        ErrorCode::PolicyForbids,
        ErrorCode::InvalidPayload,
        ErrorCode::InvalidManifest,
        ErrorCode::InvalidBundle,
        ErrorCode::ImmutableVersion,
        ErrorCode::SchemaVersionConflict,
        ErrorCode::TooLarge,
        ErrorCode::RateLimited,
        ErrorCode::Overloaded,
        ErrorCode::HopLimit,
        ErrorCode::KvQuotaExceeded,
        ErrorCode::UnknownTopic,
        ErrorCode::UnknownEntry,
        ErrorCode::NotRunning,
        ErrorCode::ParticipantDisabled,
        ErrorCode::BusPaused,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorCode::UnsupportedVersion => "unsupported-version",
            ErrorCode::NotPaired => "not-paired",
            ErrorCode::IdentityMismatch => "identity-mismatch",
            ErrorCode::NotPermitted => "not-permitted",
            ErrorCode::NotGranted => "not-granted",
            ErrorCode::PolicyForbids => "policy-forbids",
            ErrorCode::InvalidPayload => "invalid-payload",
            ErrorCode::InvalidManifest => "invalid-manifest",
            ErrorCode::InvalidBundle => "invalid-bundle",
            ErrorCode::ImmutableVersion => "immutable-version",
            ErrorCode::SchemaVersionConflict => "schema-version-conflict",
            ErrorCode::TooLarge => "too-large",
            ErrorCode::RateLimited => "rate-limited",
            ErrorCode::Overloaded => "overloaded",
            ErrorCode::HopLimit => "hop-limit",
            ErrorCode::KvQuotaExceeded => "kv-quota-exceeded",
            ErrorCode::UnknownTopic => "unknown-topic",
            ErrorCode::UnknownEntry => "unknown-entry",
            ErrorCode::NotRunning => "not-running",
            ErrorCode::ParticipantDisabled => "participant-disabled",
            ErrorCode::BusPaused => "bus-paused",
        }
    }

    /// The JSON-RPC `error.code` integer (B.4).
    pub fn rpc_code(&self) -> i32 {
        match self {
            ErrorCode::UnsupportedVersion => -32001,
            ErrorCode::NotPaired => -32002,
            ErrorCode::IdentityMismatch => -32003,
            ErrorCode::NotPermitted => -32004,
            ErrorCode::NotGranted => -32010,
            ErrorCode::PolicyForbids => -32011,
            ErrorCode::InvalidPayload => -32020,
            ErrorCode::InvalidManifest => -32021,
            ErrorCode::InvalidBundle => -32022,
            ErrorCode::ImmutableVersion => -32023,
            ErrorCode::TooLarge => -32024,
            ErrorCode::SchemaVersionConflict => -32025,
            ErrorCode::RateLimited => -32030,
            ErrorCode::Overloaded => -32031,
            ErrorCode::HopLimit => -32032,
            ErrorCode::KvQuotaExceeded => -32033,
            ErrorCode::UnknownTopic => -32040,
            ErrorCode::UnknownEntry => -32041,
            ErrorCode::NotRunning => -32044,
            ErrorCode::ParticipantDisabled => -32050,
            ErrorCode::BusPaused => -32051,
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string that is not a B.4 code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown error code `{0}`")]
pub struct UnknownErrorCode(pub String);

impl FromStr for ErrorCode {
    type Err = UnknownErrorCode;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        ErrorCode::ALL
            .into_iter()
            .find(|c| c.as_str() == s)
            .ok_or_else(|| UnknownErrorCode(s.to_owned()))
    }
}

impl serde::Serialize for ErrorCode {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for ErrorCode {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// The message of a masked error (00, contract "Authorization").
pub const MASKED_MESSAGE: &str = "not granted";

/// An error the bus returns. `data` carries extra members such as `retryAfterMs`.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub struct BusError {
    pub code: ErrorCode,
    pub message: Option<String>,
    pub data: Option<Value>,
}

impl fmt::Display for BusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.message {
            Some(m) => write!(f, "{}: {m}", self.code),
            None => write!(f, "{}", self.code),
        }
    }
}

impl BusError {
    pub fn new(code: ErrorCode, msg: impl Into<String>) -> Self {
        BusError { code, message: Some(msg.into()), data: None }
    }

    /// The error an unauthorized caller sees whatever the real reason was:
    /// `not-granted`, the fixed message, no data.
    pub fn masked() -> Self {
        BusError { code: ErrorCode::NotGranted, message: Some(MASKED_MESSAGE.to_owned()), data: None }
    }

    /// Adds one member to `data` (an object; created when absent).
    pub fn with_data(mut self, key: &str, value: Value) -> Self {
        let mut map = data_object(self.data.take());
        map.insert(key.to_owned(), value);
        self.data = Some(Value::Object(map));
        self
    }

    /// From the host-boundary form. An unknown code string becomes
    /// `not-permitted`, keeping the original string in `data.wireCode`.
    pub fn from_wire(w: BusErrorWire) -> BusError {
        match w.code.parse::<ErrorCode>() {
            Ok(code) => BusError { code, message: w.message, data: None },
            Err(_) => BusError { code: ErrorCode::NotPermitted, message: w.message, data: None }
                .with_data("wireCode", Value::String(w.code)),
        }
    }
}

impl From<&BusError> for BusErrorWire {
    fn from(e: &BusError) -> Self {
        BusErrorWire { code: e.code.as_str().to_owned(), message: e.message.clone() }
    }
}

/// The JSON-RPC error triple `(code, message, data)`. `data` is an object
/// holding `"code"`, the B.4 string, and the error's own data members (a
/// non-object `data` goes under `"detail"`). The message is the code string
/// when the error has none.
impl From<BusError> for (i32, String, Value) {
    fn from(e: BusError) -> Self {
        let rpc = e.code.rpc_code();
        let message = e.message.unwrap_or_else(|| e.code.as_str().to_owned());
        let mut map = data_object(e.data);
        map.insert("code".to_owned(), Value::String(e.code.as_str().to_owned()));
        (rpc, message, Value::Object(map))
    }
}

/// `data` as an object: absent gives `{}`, a non-object goes under `"detail"`.
fn data_object(data: Option<Value>) -> Map<String, Value> {
    match data {
        Some(Value::Object(m)) => m,
        Some(other) => Map::from_iter([("detail".to_owned(), other)]),
        None => Map::new(),
    }
}
