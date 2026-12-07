//! `validate_automation` (§9.6, Appendix C `AutomationManifest`). Checks that
//! depend on other publishers' topics (`band` and `fields` against the
//! topic's mode and view, a handler per mode, `trigger` on collect or pipe
//! topics) run at proposal time in 07a, where the topics are known.

use std::collections::BTreeSet;

use bkbus_json::{Hash, serialized_len};
use bkbus_proto::{AutomationManifest, BusError, ErrorCode, Subscription};

use crate::bundle::Bundle;
use crate::display::{MAX_DESCRIPTION, MAX_NAME, MAX_REASON, check_display};
use crate::ident::{IdKind, check_identifier, shown};
use crate::manifest::{
    ManifestLimits, Resources, ValidatedTopic, add_topic_schemas, at_path, bad, deserialize, validate_requests,
    validate_topics,
};

/// The automation manifest's path at the bundle root.
pub const AUTOMATION_JSON: &str = "automation.json";

#[derive(Debug, Clone)]
pub struct ValidatedAutomation {
    pub manifest: AutomationManifest,
    /// Includes `automation.json`.
    pub bundle: Bundle,
    /// The bundle hash (§9.6).
    pub content_hash: Hash,
    pub topics: Vec<ValidatedTopic>,
}

fn check_subscriptions(id: &str, subs: &[Subscription]) -> Result<(), BusError> {
    let own_prefix = format!("owner/{id}/");
    let mut topics = BTreeSet::new();
    for (i, s) in subs.iter().enumerate() {
        let at = format!("/subscribe/{i}");
        check_identifier(IdKind::TopicName, &s.topic).map_err(at_path(&format!("{at}/topic")))?;
        if !topics.insert(s.topic.as_str()) {
            return Err(bad(&format!("{at}/topic"), format!("{} is subscribed twice", shown(&s.topic))));
        }
        if s.view != "full" {
            check_identifier(IdKind::LocalName, &s.view).map_err(at_path(&format!("{at}/view")))?;
        }
        let vat = format!("{at}/schemaVersions");
        if s.schema_versions.is_empty() {
            return Err(bad(&vat, "lists at least one version"));
        }
        if s.schema_versions.contains(&0) {
            return Err(bad(&vat, "versions start at 1"));
        }
        if s.schema_versions.iter().collect::<BTreeSet<_>>().len() != s.schema_versions.len() {
            return Err(bad(&vat, "a version is listed twice"));
        }
        match &s.reason {
            Some(r) => check_display("reason", r, MAX_REASON).map_err(at_path(&format!("{at}/reason")))?,
            None if s.topic.starts_with(&own_prefix) => {}
            None => return Err(bad(&at, "a subscription to another publisher's topic gives a reason (§11.3)")),
        }
        if let Some(fields) = &s.fields {
            let fat = format!("{at}/fields");
            let mut seen = BTreeSet::new();
            // Field names are the payload schema's property names (`threadId`
            // in §17.4), not identifiers: no grammar beyond being listed once.
            for f in fields {
                if !seen.insert(f) {
                    return Err(bad(&fat, format!("field {} is listed twice", shown(f))));
                }
            }
        }
    }
    Ok(())
}

/// Validates an automation bundle: `automation.json` at its root and the
/// module it names (Task 6 of unit 03).
/// `limits`: the node's configured §13.7 limits; `automation.json` shares
/// the manifest size and topic count.
pub fn validate_automation(bundle: Bundle, limits: &ManifestLimits) -> Result<ValidatedAutomation, BusError> {
    let max_manifest_bytes = limits.max_manifest_bytes;
    let Some(bytes) = bundle.get(AUTOMATION_JSON) else {
        return Err(bad("", "the bundle has no automation.json at its root (§9.6)"));
    };
    let json = bkbus_json::parse_bytes(bytes).map_err(|e| bad("", format!("automation.json is not I-JSON: {e}")))?;
    let size = serialized_len(&json);
    if size > max_manifest_bytes {
        return Err(BusError::new(
            ErrorCode::TooLarge,
            format!("automation.json is {size} bytes serialized; the limit is {max_manifest_bytes}"),
        ));
    }
    let manifest: AutomationManifest = deserialize(&json)?;

    if manifest.manifest_version != 1 {
        return Err(bad("/manifestVersion", "must be 1"));
    }
    check_identifier(IdKind::LocalName, &manifest.id).map_err(at_path("/id"))?;
    check_display("name", &manifest.name, MAX_NAME).map_err(at_path("/name"))?;
    if let Some(d) = &manifest.description {
        check_display("description", d, MAX_DESCRIPTION).map_err(at_path("/description"))?;
    }
    if !(manifest.module.ends_with(".js") || manifest.module.ends_with(".wasm")) {
        return Err(bad("/module", "names a `.js` module or a `.wasm` component (§9.2)"));
    }
    if bundle.get(&manifest.module).is_none() {
        return Err(bad("/module", format!("{} is not in the bundle", shown(&manifest.module))));
    }
    check_subscriptions(&manifest.id, &manifest.subscribe)?;
    validate_requests(manifest.requests.as_ref())?;
    // A cap, not a promise: the deadline is the smallest of this, the topic's
    // maxListenerTimeoutMs and the bus maximum (§8.5), which the owner may change.
    if manifest.timeout_ms == Some(0) {
        return Err(bad("/timeoutMs", "must be at least 1"));
    }
    if let Some(r) = manifest.retry
        && !(1..=3).contains(&r.max)
    {
        return Err(bad("/retry/max", "is 1, 2 or 3"));
    }

    let decls = manifest.topics.as_deref().unwrap_or_default();
    let mut res = Resources::from_bundle(&bundle);
    add_topic_schemas(&mut res, decls, limits.max_topics)?;
    let topics = validate_topics(&res, decls, &format!("owner/{}/", manifest.id), true)?;

    Ok(ValidatedAutomation { content_hash: bundle.hash(), manifest, bundle, topics })
}
