//! The JSON profile of Appendix B: a strict I-JSON scanner, RFC 8785
//! canonical serialization, hashes over canonical forms, and the binary
//! encodings the bus uses.

mod parse;

pub use parse::{JsonError, JsonErrorKind, MAX_DEPTH, check_value, parse, parse_bytes};
