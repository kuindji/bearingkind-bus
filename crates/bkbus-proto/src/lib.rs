//! Wire types of the bus (00, "bkbus-proto"): manifests and grants
//! (Appendix C), JSON-RPC params and results (Appendix B), owner CLI formats
//! (Appendix E), error codes (B.4) and trace context (§12).
//!
//! Hashes are `bkbus_json::Hash`, written as 64 lowercase hex characters
//! (amendment 0008). Owner-socket types (`owner`, 07a), `TokenState` (07b)
//! and socket paths (`paths`, 08a) are added by later units.

pub mod catalogue;
pub mod decode;
pub mod envelope;
pub mod error;
pub mod manifest;
mod present;
pub mod trace;
pub mod wire;

pub use bkbus_types::{BusErrorWire, DeliveredEnvelope, EnvelopeSource, EventSource, NotificationAction, TraceInfo};
pub use catalogue::*;
pub use decode::{DecodeError, Inbound, decode, require_objects};
pub use envelope::*;
pub use error::*;
pub use manifest::*;
pub use trace::*;
pub use wire::*;
