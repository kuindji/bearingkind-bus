//! Appendix B "Encodings": standard padded base64 in JSON, unpadded base64url
//! in URLs. Decoders accept only the canonical form (exact padding, zero
//! trailing bits), so each byte string has one spelling.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};

use crate::{JsonError, JsonErrorKind};

pub fn std_encode(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

pub fn std_decode(s: &str) -> Result<Vec<u8>, JsonError> {
    STANDARD
        .decode(s)
        .map_err(|_| JsonError::root(JsonErrorKind::Base64))
}

pub fn url_encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn url_decode(s: &str) -> Result<Vec<u8>, JsonError> {
    URL_SAFE_NO_PAD
        .decode(s)
        .map_err(|_| JsonError::root(JsonErrorKind::Base64))
}
