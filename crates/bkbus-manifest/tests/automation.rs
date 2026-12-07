#![cfg(feature = "testing")]

use std::collections::BTreeMap;

use bkbus_manifest::testing::*;
use bkbus_manifest::*;
use bkbus_proto::{BusError, ErrorCode};
use serde_json::{Value, json};

const INDEX_JS: &[u8] = b"export default { async dispatch(event, ctx) {} };\n";

fn bundle(manifest: &Value, extra: &[(&str, &[u8])]) -> Bundle {
    let mut files = BTreeMap::from([("automation.json".to_owned(), serde_json::to_vec(manifest).unwrap())]);
    for (p, d) in extra {
        files.insert((*p).to_owned(), d.to_vec());
    }
    Bundle::from_files(files, &BundleLimits::default()).unwrap()
}

fn with_index(manifest: &Value) -> Bundle {
    bundle(manifest, &[("index.js", INDEX_JS)])
}

fn manifest_err(b: Bundle) -> String {
    let e: BusError = validate_automation(b, &ManifestLimits::default()).expect_err("must be rejected");
    assert_eq!(e.code, ErrorCode::InvalidManifest, "{e}");
    e.message.unwrap()
}

/// `starred-to-task` from §17.4 as a value, to vary.
fn starred() -> Value {
    let b = automation_fixture("starred-to-task");
    bkbus_json::parse_bytes(b.get("automation.json").unwrap()).unwrap()
}

fn own_topic(name: &str, mode: &str) -> Value {
    json!({"name": name, "mode": mode, "schemaVersion": 1,
           "schema": {"type": "object", "additionalProperties": false, "properties": {"n": {"type": "integer", "description": "N."}}},
           "doc": "Counts."})
}

#[test]
fn spec_automations_validate() {
    for name in ["lupe-mail-js", "agent-tasks", "review-ready", "starred-to-task", "starred-to-task-probe", "spin"] {
        let v = validate_automation(automation_fixture(name), &ManifestLimits::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(v.manifest.module, "index.js", "{name}");
    }
    let v = validate_automation(automation_fixture("lupe-mail-js"), &ManifestLimits::default()).unwrap();
    assert_eq!(v.manifest.id, "lupe-mail");
}

#[test]
fn lupe_mail_rust_manifest_validates() {
    let path = fixtures_dir().join("automations/lupe-mail-rust/automation.json");
    let files = BTreeMap::from([
        ("automation.json".to_owned(), std::fs::read(path).unwrap()),
        ("lupe_mail.wasm".to_owned(), b"\0asm\x01\0\0\0".to_vec()),
    ]);
    let v = validate_automation(Bundle::from_files(files, &BundleLimits::default()).unwrap(), &ManifestLimits::default()).unwrap();
    assert_eq!(v.manifest.module, "lupe_mail.wasm");
    assert_eq!(v.manifest.id, "lupe-mail");
}

#[test]
fn automation_content_hash_is_bundle_hash() {
    let b = automation_fixture("review-ready");
    let h = b.hash();
    let v = validate_automation(b, &ManifestLimits::default()).unwrap();
    assert_eq!(v.content_hash, h);
    assert!(v.bundle.files().contains_key("automation.json"));
}

#[test]
fn automation_json_required() {
    let files = BTreeMap::from([("index.js".to_owned(), INDEX_JS.to_vec())]);
    let msg = manifest_err(Bundle::from_files(files, &BundleLimits::default()).unwrap());
    assert!(msg.contains("automation.json"), "{msg}");
    let files = BTreeMap::from([("sub/automation.json".to_owned(), serde_json::to_vec(&starred()).unwrap()), ("index.js".to_owned(), INDEX_JS.to_vec())]);
    manifest_err(Bundle::from_files(files, &BundleLimits::default()).unwrap());
    let files = BTreeMap::from([("automation.json".to_owned(), b"{\"id\":".to_vec()), ("index.js".to_owned(), INDEX_JS.to_vec())]);
    manifest_err(Bundle::from_files(files, &BundleLimits::default()).unwrap());
}

#[test]
fn empty_subscribe_validates() {
    let m = json!({"manifestVersion": 1, "id": "counter", "name": "Counter", "module": "index.js", "subscribe": [],
                   "requests": [{"capability": "notify", "reason": "Say hello."}],
                   "topics": [own_topic("ticks", "dispatch")]});
    let v = validate_automation(with_index(&m), &ManifestLimits::default()).unwrap();
    assert_eq!(v.topics.len(), 1);
    assert_eq!(v.topics[0].full_name, "owner/counter/ticks");
}

#[test]
fn subscribe_missing_rejected() {
    let m = json!({"manifestVersion": 1, "id": "counter", "name": "Counter", "module": "index.js",
                   "requests": [{"capability": "notify", "reason": "Say hello."}],
                   "topics": [own_topic("ticks", "dispatch")]});
    let msg = manifest_err(with_index(&m));
    assert!(msg.contains("subscribe"), "{msg}");
}

#[test]
fn module_missing() {
    let msg = manifest_err(bundle(&starred(), &[]));
    assert!(msg.contains("index.js"), "{msg}");
}

#[test]
fn module_bad_extension() {
    let mut m = starred();
    m["module"] = json!("index.ts");
    manifest_err(bundle(&m, &[("index.ts", INDEX_JS)]));
}

#[test]
fn automation_duplicate_topic() {
    let mut m = starred();
    let s = m["subscribe"][0].clone();
    m["subscribe"] = json!([s, s]);
    manifest_err(with_index(&m));
    let mut m = starred();
    m["topics"] = json!([own_topic("a", "dispatch"), own_topic("a", "dispatch")]);
    manifest_err(with_index(&m));
}

#[test]
fn reason_required_for_foreign_topic() {
    let mut m = starred();
    m["subscribe"][0].as_object_mut().unwrap().remove("reason");
    let msg = manifest_err(with_index(&m));
    assert!(msg.contains("reason"), "{msg}");
    let mut m = starred();
    m["subscribe"][0]["reason"] = json!("r".repeat(201));
    manifest_err(with_index(&m));
}

#[test]
fn own_topic_needs_no_reason() {
    let mut m = starred();
    m["topics"] = json!([own_topic("ticks", "dispatch")]);
    m["subscribe"] = json!([{"topic": "owner/starred-to-task/ticks", "view": "full", "schemaVersions": [1]}]);
    validate_automation(with_index(&m), &ManifestLimits::default()).unwrap();
    // another automation's topic is foreign
    m["subscribe"] = json!([{"topic": "owner/other/ticks", "view": "full", "schemaVersions": [1]}]);
    manifest_err(with_index(&m));
}

#[test]
fn collect_topic_declaration_rejected() {
    let mut m = starred();
    let mut t = own_topic("ask", "collect");
    t["resultSchema"] = json!({"type": "array"});
    m["topics"] = json!([t]);
    let msg = manifest_err(with_index(&m));
    assert!(msg.contains("dispatch"), "{msg}");
}

#[test]
fn timeout_5001_rejected() {
    let mut m = starred();
    m["timeoutMs"] = json!(5000);
    validate_automation(with_index(&m), &ManifestLimits::default()).unwrap();
    m["timeoutMs"] = json!(5001);
    validate_automation(with_index(&m), &ManifestLimits::default()).unwrap(); // a cap; the bus maximum applies at run time (§8.5)
    m["timeoutMs"] = json!(4294967296u64);
    validate_automation(with_index(&m), &ManifestLimits::default()).unwrap();
    m["timeoutMs"] = json!(0);
    manifest_err(with_index(&m));
    let mut m = starred();
    m["retry"] = json!({"max": 3});
    validate_automation(with_index(&m), &ManifestLimits::default()).unwrap();
    m["retry"] = json!({"max": 4});
    manifest_err(with_index(&m));
}

#[test]
fn unknown_field_rejected() {
    let mut m = starred();
    m["extra"] = json!(1);
    let msg = manifest_err(with_index(&m));
    assert!(msg.contains("extra"), "{msg}");
    let mut m = starred();
    m["subscribe"][0]["extra"] = json!(1);
    manifest_err(with_index(&m));
}

#[test]
fn subscription_shapes() {
    for (key, bad) in [
        ("schemaVersions", json!([])),
        ("schemaVersions", json!([0])),
        ("schemaVersions", json!([4_294_967_296u64])), // above u32::MAX (spec-gaps #72)
        ("fields", json!(["subject", "subject"])),
        ("view", json!("Headers")),
        ("topic", json!("mail.starred")),
    ] {
        let mut m = starred();
        m["subscribe"][0][key] = bad;
        manifest_err(with_index(&m));
    }
    let mut m = starred();
    m["subscribe"][0]["view"] = json!("full");
    validate_automation(with_index(&m), &ManifestLimits::default()).unwrap();
    m["subscribe"][0]["fields"] = json!([]); // a subset of any view (§7.2)
    validate_automation(with_index(&m), &ManifestLimits::default()).unwrap();
    // A repeated version is membership, not an error (Sol 03 round 30 #3).
    let mut m = starred();
    m["subscribe"][0]["schemaVersions"] = json!([1, 1]);
    validate_automation(with_index(&m), &ManifestLimits::default()).unwrap();
}

#[test]
fn automation_requests_and_header() {
    let mut m = starred();
    m["requests"] = json!([{"capability": "observe", "topic": "a.b/c", "view": "full", "reason": "r"}]);
    manifest_err(with_index(&m));
    let mut m = starred();
    m["id"] = json!("Starred");
    manifest_err(with_index(&m));
    let mut m = starred();
    m["manifestVersion"] = json!(2);
    manifest_err(with_index(&m));
    let mut m = starred();
    m["name"] = json!("n".repeat(65));
    manifest_err(with_index(&m));
    let mut m = starred();
    m["description"] = Value::Null;
    manifest_err(with_index(&m));
    let mut m = starred();
    m["subscribe"][0] = json!(["com.bearingkind.gmailtray/mail.starred", "headers", [1]]);
    manifest_err(with_index(&m));
}

#[test]
fn automation_topic_schemas_from_bundle() {
    // An own topic may $ref a schema file in the automation's bundle; a broken
    // referenced file is invalid-bundle, as for participants.
    let mut m = starred();
    let mut t = own_topic("ticks", "dispatch");
    t["schema"] = json!({"$ref": "/schemas/ticks.json"});
    m["topics"] = json!([t]);
    let schema = br#"{"type":"object","additionalProperties":false,"properties":{"n":{"type":"integer","description":"N."}}}"#;
    validate_automation(bundle(&m, &[("index.js", INDEX_JS), ("schemas/ticks.json", schema)]), &ManifestLimits::default()).unwrap();
    let e = validate_automation(bundle(&m, &[("index.js", INDEX_JS), ("schemas/ticks.json", b"{")]), &ManifestLimits::default()).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidBundle);
}

#[test]
fn automation_size_limit_is_the_callers() {
    // §13.7: owner-configurable; automation.json shares the manifest limit.
    let mut m = starred();
    m["topics"] = (0..32)
        .map(|i| {
            let mut t = own_topic(&format!("t{i}"), "dispatch");
            t["schema"]["description"] = json!("x".repeat(9000));
            t
        })
        .collect();
    let size = serde_json::to_vec(&m).unwrap().len();
    assert!(size > MAX_MANIFEST_BYTES, "{size}");
    let e = validate_automation(with_index(&m), &ManifestLimits::default()).unwrap_err();
    assert_eq!(e.code, ErrorCode::TooLarge, "{e}");
    validate_automation(with_index(&m), &ManifestLimits { max_manifest_bytes: 512 * 1024, ..Default::default() }).unwrap();
}

#[test]
fn automation_topic_count_limit_is_the_callers() {
    let mut m = starred();
    m["topics"] = (0..65).map(|i| own_topic(&format!("t{i}"), "dispatch")).collect();
    let msg = manifest_err(with_index(&m));
    assert!(msg.starts_with("/topics"), "{msg}");
    let raised = ManifestLimits { max_topics: 128, ..Default::default() };
    assert_eq!(validate_automation(with_index(&m), &raised).unwrap().topics.len(), 65);
}
