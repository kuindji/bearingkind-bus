//! Registration errors. Each `at` is a canonical key (`uri::key`).

/// Why a schema was rejected at registration (§6.4, amendment 0004).
#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum SchemaError {
    #[error("bad URI or URI reference: {0}")]
    BadUri(String),
    #[error("remote reference not allowed: {0}")]
    RemoteRef(String),
    /// `path` is the raw (percent-decoded) bundle path of the missing
    /// resource, as `ResourceMap::insert` takes it after `bundle:/`.
    #[error("unresolved reference {reference}: no resource {path}")]
    UnresolvedRef { reference: String, path: String },
    #[error("reference {reference} at {at} does not land on a schema")]
    BadRefTarget { reference: String, at: String },
    #[error("unsupported keyword {keyword} at {at}")]
    Unsupported { keyword: String, at: String },
    #[error("unknown keyword {keyword} at {at}")]
    UnknownKeyword { keyword: String, at: String },
    #[error("keyword {keyword} at {at} must be {expected}")]
    BadKeywordShape {
        keyword: String,
        at: String,
        expected: &'static str,
    },
    #[error("schema too large: {0}")]
    TooLarge(String),
    #[error("schema nested too deeply: {0}")]
    TooDeep(String),
    #[error("enum or const too large: {0}")]
    EnumTooLarge(String),
    #[error("bad regular expression at {at}: {err}")]
    BadRegex { at: String, err: String },
    #[error("reference cycle that consumes no input through {0}")]
    RefCycle(String),
    #[error("bad topic root {uri}: {reason}")]
    BadRoot { uri: String, reason: String },
    #[error("unknown field {0}")]
    UnknownField(String),
}
