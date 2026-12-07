//! Content and contract hashes (§5.4, §6.5, §10.1; gaps #8 and #9).

use std::collections::BTreeMap;

use bkbus_json::{Hash, canonical, canonical_hash, sha256};
use bkbus_proto::TopicMode;
use serde_json::{Value, json};

use crate::policy::EffectivePolicy;

/// `SHA-256(JCS(manifest) ‖ bundleHash)`, with the 32 raw bytes of the
/// bundle hash appended (§5.4).
pub fn content_hash(manifest: &Value, bundle_hash: &Hash) -> Hash {
    let mut bytes = canonical(manifest).into_bytes();
    bytes.extend_from_slice(bundle_hash.as_bytes());
    sha256(&bytes)
}

/// The `doc` hash of an entry contract: `sha256(doc as UTF-8 bytes)` (gap #8).
pub fn doc_hash(doc: &str) -> Hash {
    sha256(doc.as_bytes())
}

/// The topic contract hash (gap #9): the whole immutable contract of a topic
/// version (§6.5), `examples` excluded because they may change with any
/// manifest version (§6.2). `views` excludes `"full"`.
pub(crate) fn topic_contract_hash(
    mode: TopicMode,
    schema_hash: &Hash,
    result_schema_hash: Option<&Hash>,
    views: &BTreeMap<String, Vec<String>>,
    policy: &EffectivePolicy,
    doc: &str,
) -> Hash {
    let declared_views: BTreeMap<&String, &Vec<String>> = views.iter().filter(|(k, _)| *k != "full").collect();
    canonical_hash(&json!({
        "mode": mode,
        "schemaHash": schema_hash,
        "resultSchemaHash": result_schema_hash,
        "views": declared_views,
        "policy": policy.declared_form(),
        "doc": doc,
    }))
}
