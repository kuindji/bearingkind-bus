//! Manifests, automations and bundles (00, "bkbus-manifest"): turns a
//! submitted manifest, or an automation directory, into a validated, hashed
//! object the router can install.

mod display;
mod ident;

pub use display::{MAX_DESCRIPTION, MAX_DOC, MAX_NAME, MAX_REASON, check_display, name_skeleton, sanitize_display};
pub use ident::{IdKind, MAX_LOCAL_NAME, MAX_PARTICIPANT_ID, TopicOwner, check_identifier, split_topic};
