#![cfg(feature = "testing")]

use bkbus_json::{canonical_hash, sha256};
use bkbus_manifest::testing::participant_fixture;
use bkbus_manifest::*;
use bkbus_proto::WakeableBy;
use serde_json::{Value, json};

fn c1() -> (Value, Bundle) {
    participant_fixture("tasktray")
}

fn entry(m: &Value, b: &Bundle) -> ValidatedEntry {
    validate_manifest(m, b.clone(), &ManifestLimits::default()).unwrap().entries.remove(0)
}

fn base() -> EntryContract {
    EntryContract {
        version: 1,
        schema_hash: sha256(b"schema"),
        doc_hash: sha256(b"doc"),
        max_per_hour: 60,
        activates: true,
        wakeable_by: WakeableBy::Granted,
    }
}

#[test]
fn entry_contract_doc_hash() {
    let (m, b) = c1();
    let e = entry(&m, &b);
    let doc = m["wakeEntries"][0]["doc"].as_str().unwrap();
    assert_eq!(e.contract.doc_hash, sha256(doc.as_bytes()));
    assert_eq!(e.contract.schema_hash, e.schema.hash());
}

#[test]
fn entry_contract_json_shape() {
    let (m, b) = c1();
    let e = entry(&m, &b);
    let v = serde_json::to_value(&e.contract).unwrap();
    let keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, ["activates", "docHash", "maxPerHour", "schemaHash", "version", "wakeableBy"]);
    assert_eq!(v["wakeableBy"], json!("granted"));
    assert_eq!(v["docHash"].as_str().unwrap().len(), 64, "hashes are lowercase hex (amendment 0008)");
    assert_eq!(e.contract_hash, canonical_hash(&v));
    assert_eq!(e.contract_hash, e.contract.contract_hash());
    let back: EntryContract = serde_json::from_value(v).unwrap();
    assert_eq!(back, e.contract);
}

#[test]
fn contract_hash_ignores_examples() {
    let (mut m, b) = c1();
    let before = validate_manifest(&m, b.clone(), &ManifestLimits::default()).unwrap();
    m["topics"][0]["examples"] = json!([{
        "taskId": "t1", "title": "x", "attributes": ["agent"], "revision": 0, "createdAt": "2026-12-01T00:00:00Z"
    }]);
    m["wakeEntries"][0]["examples"] = json!([{"taskId": "t1", "status": "done", "expectedRevision": 0}]);
    let after = validate_manifest(&m, b, &ManifestLimits::default()).unwrap();
    assert_eq!(before.topics[0].contract_hash, after.topics[0].contract_hash);
    assert_eq!(before.entries[0].contract_hash, after.entries[0].contract_hash);
    assert_ne!(before.content_hash, after.content_hash);
}

#[test]
fn contract_hash_covers_views_policy_doc_result() {
    let (m, b) = c1();
    let base = validate_manifest(&m, b.clone(), &ManifestLimits::default()).unwrap().topics.remove(0);
    let variant = |f: &dyn Fn(&mut Value)| {
        let mut m = m.clone();
        f(&mut m["topics"][0]);
        validate_manifest(&m, b.clone(), &ManifestLimits::default()).unwrap().topics.remove(0)
    };
    let views = variant(&|t| t["views"]["summary"] = json!(["taskId", "title"]));
    let policy = variant(&|t| t["policy"]["grantableViews"]["observe"] = json!(["full"]));
    let doc = variant(&|t| t["doc"] = json!("Emitted when a task is created."));
    for (what, v) in [("views", &views), ("policy", &policy), ("doc", &doc)] {
        assert_eq!(v.schema.hash(), base.schema.hash(), "{what}");
        assert_ne!(v.contract_hash, base.contract_hash, "{what}");
    }

    // On a collect topic, the result schema.
    let collect = |result: Value| {
        let m = json!({"manifestVersion": 1, "id": "com.example.app", "name": "A", "version": "1", "description": "d",
            "topics": [{"name": "q", "mode": "collect", "schemaVersion": 1,
                "schema": {"type": "object", "additionalProperties": false, "properties": {"q": {"type": "string", "description": "Q."}}},
                "resultSchema": result, "doc": "Ask."}]});
        validate_manifest(&m, Bundle::default(), &ManifestLimits::default()).unwrap().topics.remove(0)
    };
    let a = collect(json!({"type": "array"}));
    let r = collect(json!({"type": "array", "maxItems": 3}));
    assert_eq!(a.schema.hash(), r.schema.hash());
    assert_ne!(a.contract_hash, r.contract_hash);
}

#[test]
fn entry_change_same() {
    assert_eq!(base().change_from(&base()), ContractChange::Same);
}

#[test]
fn entry_change_lower_max_per_hour_is_narrowing() {
    let zero = EntryContract { max_per_hour: 0, ..base() };
    assert_eq!(zero.change_from(&base()), ContractChange::Narrowing, "lowering to 0 stops wakes without a new version");
    let new = EntryContract { max_per_hour: 30, ..base() };
    assert_eq!(new.change_from(&base()), ContractChange::Narrowing);
}

#[test]
fn entry_change_activates_off_is_narrowing() {
    let new = EntryContract { activates: false, ..base() };
    assert_eq!(new.change_from(&base()), ContractChange::Narrowing);
}

#[test]
fn entry_change_both_narrowings() {
    let new = EntryContract { activates: false, max_per_hour: 1, ..base() };
    assert_eq!(new.change_from(&base()), ContractChange::Narrowing);
    assert_ne!(new.contract_hash(), base().contract_hash(), "a narrowing changes the hash, not the version");
}

#[test]
fn entry_change_raise_max_is_changed() {
    let old = EntryContract { max_per_hour: 30, ..base() };
    let new = EntryContract { max_per_hour: 60, ..base() };
    assert_eq!(new.change_from(&old), ContractChange::Changed);
}

#[test]
fn entry_change_activates_on_is_changed() {
    let old = EntryContract { activates: false, ..base() };
    assert_eq!(base().change_from(&old), ContractChange::Changed);
}

#[test]
fn entry_change_doc_is_changed() {
    let new = EntryContract { doc_hash: sha256(b"other doc"), ..base() };
    assert_eq!(new.change_from(&base()), ContractChange::Changed);
}

#[test]
fn entry_change_schema_is_changed() {
    let new = EntryContract { schema_hash: sha256(b"other schema"), ..base() };
    assert_eq!(new.change_from(&base()), ContractChange::Changed);
}

#[test]
fn entry_change_wakeable_by_is_changed() {
    let new = EntryContract { wakeable_by: WakeableBy::Automations, ..base() };
    assert_eq!(new.change_from(&base()), ContractChange::Changed);
}

#[test]
fn entry_change_narrowing_plus_doc_is_changed() {
    let new = EntryContract { max_per_hour: 30, doc_hash: sha256(b"other doc"), ..base() };
    assert_eq!(new.change_from(&base()), ContractChange::Changed);
}

#[test]
fn entry_change_other_version_is_changed() {
    let new = EntryContract { version: 2, ..base() };
    assert_eq!(new.change_from(&base()), ContractChange::Changed);
    let narrower_and_new_version = EntryContract { version: 2, max_per_hour: 1, ..base() };
    assert_eq!(narrower_and_new_version.change_from(&base()), ContractChange::Changed);
}
