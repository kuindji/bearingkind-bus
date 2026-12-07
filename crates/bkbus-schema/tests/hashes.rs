//! Schema hashes (§6.5 as amended by 0004) against the frozen fixture.

mod common;

use std::collections::BTreeMap;

use bkbus_schema::{CompiledSchema, ResourceMap, RootKind, compile};
use common::{bundle_uri_cases, bundle_uri_map, vector};
use serde_json::{Value, json};

fn kind(k: &str) -> RootKind {
    match k {
        "payload" => RootKind::Payload,
        "result" => RootKind::Result,
        _ => RootKind::WakeEntry,
    }
}

fn case(map: &ResourceMap, name: &str) -> CompiledSchema {
    let (_, root, k) = bundle_uri_cases()
        .into_iter()
        .find(|c| c.0 == name)
        .expect("case");
    compile(map, &root, kind(&k)).unwrap()
}

fn all_hashes(map: &ResourceMap) -> BTreeMap<String, (String, BTreeMap<String, String>)> {
    bundle_uri_cases()
        .into_iter()
        .map(|(name, root, k)| {
            let s = compile(map, &root, kind(&k)).unwrap();
            let fields = s
                .field_hashes()
                .into_iter()
                .map(|(f, h)| (f, h.to_string()))
                .collect();
            (name, (s.hash().to_string(), fields))
        })
        .collect()
}

#[test]
fn bundle_uri_fixture_matches_expected() {
    let expected = vector("bundle-uri/expected.json");
    let got = all_hashes(&bundle_uri_map(&BTreeMap::new()));
    assert_eq!(got.len(), expected["cases"].as_object().unwrap().len());
    for (name, (hash, fields)) in got {
        let e = &expected["cases"][&name];
        assert_eq!(e["hash"], json!(hash), "{name}");
        let ef: BTreeMap<String, String> = e["fields"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
            .collect();
        assert_eq!(ef, fields, "{name} fields");
    }
}

#[test]
fn mutual_recursion_hashes_differ() {
    let map = bundle_uri_map(&BTreeMap::new());
    assert_ne!(case(&map, "pa").hash(), case(&map, "pb").hash());
}

#[test]
fn unused_resource_does_not_change_hash() {
    let before = all_hashes(&bundle_uri_map(&BTreeMap::new()));
    let replace = BTreeMap::from([(
        "bundle:/schemas/common/unused.json".to_owned(),
        json!({"type": "integer"}),
    )]);
    assert_eq!(all_hashes(&bundle_uri_map(&replace)), before);
}

#[test]
fn ref_data_literal_changes_hash() {
    let map = bundle_uri_map(&BTreeMap::new());
    let mut task =
        vector("bundle-uri/resources.json")["resources"]["bundle:/schemas/task.json"].clone();
    task["properties"]["kind"]["enum"][0] = json!({"$ref": "common/other.json"});
    let changed = bundle_uri_map(&BTreeMap::from([(
        "bundle:/schemas/task.json".to_owned(),
        task,
    )]));
    let (a, b) = (case(&map, "t"), case(&changed, "t"));
    assert_ne!(a.hash(), b.hash());
    assert_ne!(a.field_hashes()["kind"], b.field_hashes()["kind"]);
    assert_eq!(a.field_hashes()["id"], b.field_hashes()["id"]);
}

#[test]
fn reordering_manifest_changes_nothing() {
    let fixture = vector("bundle-uri/resources.json");
    let mut reversed = ResourceMap::new();
    let mut entries: Vec<(&String, &Value)> =
        fixture["resources"].as_object().unwrap().iter().collect();
    entries.reverse();
    for (uri, s) in entries {
        reversed.insert(uri, s.clone()).unwrap();
    }
    assert_eq!(
        all_hashes(&reversed),
        all_hashes(&bundle_uri_map(&BTreeMap::new()))
    );
}

#[test]
fn root_ref_hash_equals_target_hash() {
    let map = bundle_uri_map(&BTreeMap::new());
    let target = compile(&map, "bundle:/schemas/task.json", RootKind::Payload).unwrap();
    assert_eq!(case(&map, "t").hash(), target.hash());
    assert_eq!(case(&map, "t").field_hashes(), target.field_hashes());
    let id = compile(&map, "bundle:/schemas/common/id.json", RootKind::WakeEntry).unwrap();
    assert_eq!(case(&map, "w").hash(), id.hash());
    // Not an alias: a sibling keyword keeps the wrapper as the subject.
    let wrapped = json!({"$ref": "/schemas/common/id.json", "description": "x"});
    let m2 = bundle_uri_map(&BTreeMap::from([(
        "bundle:/.manifest/wake/w/schema".to_owned(),
        wrapped,
    )]));
    assert_ne!(case(&m2, "w").hash(), id.hash());
    // Moving the schema inline changes its key, so its hash.
    let inline =
        vector("bundle-uri/resources.json")["resources"]["bundle:/schemas/common/id.json"].clone();
    let m3 = bundle_uri_map(&BTreeMap::from([(
        "bundle:/.manifest/wake/w/schema".to_owned(),
        inline,
    )]));
    assert_ne!(case(&m3, "w").hash(), id.hash());
}
