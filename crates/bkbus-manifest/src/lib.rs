//! Manifests, automations and bundles (00, "bkbus-manifest"): turns a
//! submitted manifest, or an automation directory, into a validated, hashed
//! object the router can install.

mod automation;
mod bundle;
mod contract;
mod display;
mod ident;
mod manifest;
mod policy;
#[cfg(feature = "testing")]
pub mod testing;

pub use bkbus_proto::{ContractChange, EntryContract};
pub use automation::{AUTOMATION_JSON, ValidatedAutomation, validate_automation};
pub use bundle::{Bundle, BundleLimits, empty_bundle_hash};
pub use contract::{content_hash, doc_hash};
pub use display::{MAX_DESCRIPTION, MAX_DOC, MAX_NAME, MAX_REASON, check_display, is_reserved_name, NameKeys, name_keys, RESERVED_NAMES, sanitize_display};
pub use ident::{IdKind, MAX_LOCAL_NAME, MAX_PARTICIPANT_ID, TopicOwner, check_identifier, split_topic};
pub use manifest::{
    MAX_DOCS_URL, MAX_EXAMPLE_BYTES, MAX_EXAMPLES, MAX_MANIFEST_BYTES, MAX_PER_HOUR, MAX_TOPICS, MAX_WAKE_ENTRIES,
    STEPS_PER_INSTANCE, ManifestLimits, ValidatedEntry, ValidatedManifest, ValidatedTopic, validate_launch, validate_manifest,
};
pub use policy::{BUS_MAX_LISTENER_TIMEOUT_MS, BUS_MAX_TOTAL_TIMEOUT_MS, DEFAULT_SYMBOL, EffectivePolicy, MAX_ANSWER_BYTES, Sym};
