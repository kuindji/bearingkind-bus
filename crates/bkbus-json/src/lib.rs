//! The JSON profile of Appendix B: a strict I-JSON scanner, RFC 8785
//! canonical serialization, hashes over canonical forms, and the binary
//! encodings the bus uses.

pub mod b64;
mod canon;
mod hash;
mod parse;

pub use canon::{canonical, equality_key, serialized_len};
pub use hash::{Hash, HashParseError, canonical_hash, sha256};
pub use parse::{
    JsonError, JsonErrorKind, MAX_DEPTH, MAX_KV_DEPTH, check_value, depth, parse, parse_bytes,
};

/// A new ULID in its 26-character Crockford base32 form.
pub fn new_ulid() -> String {
    ulid::Ulid::generate().to_string()
}
