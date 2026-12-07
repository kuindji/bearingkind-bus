//! View schemas, view identity and hashes, export (§6.4, amendment 0004).

mod common;

use std::collections::BTreeMap;

use bkbus_schema::{
    CompiledSchema, ResourceMap, RootKind, SchemaError, StepMeter, ValidationError, compile,
};
use common::{bundle_uri_cases, bundle_uri_map, vector};
use serde_json::{Value, json};

fn fields(f: &[&str]) -> Vec<String> {
    f.iter().map(|s| (*s).to_owned()).collect()
}

fn case(map: &ResourceMap, name: &str) -> CompiledSchema {
    let (_, root, k) = bundle_uri_cases()
        .into_iter()
        .find(|c| c.0 == name)
        .expect("case");
    let kind = if k == "payload" {
        RootKind::Payload
    } else {
        RootKind::Result
    };
    compile(map, &root, kind).unwrap()
}

fn valid(s: &CompiledSchema, v: Value) -> Result<(), ValidationError> {
    s.validate(&v, &mut StepMeter::new(100_000))
}

/// (key, hash) of a view case of `resources.json`.
fn view_case(name: &str) -> (String, String) {
    let vc = vector("bundle-uri/resources.json")["viewCases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap()
        .clone();
    let replace: BTreeMap<String, Value> = vc
        .get("replace")
        .and_then(Value::as_object)
        .map(|m| m.clone().into_iter().collect())
        .unwrap_or_default();
    let map = bundle_uri_map(&replace);
    let f: Vec<String> = vc["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap().to_owned())
        .collect();
    let v = case(&map, vc["case"].as_str().unwrap()).view(&f).unwrap();
    (v.export().0, v.hash().to_string())
}

fn topic_c1() -> CompiledSchema {
    let mut map = ResourceMap::new();
    map.insert("bundle:/schemas/task.json", vector("c1/task.json"))
        .unwrap();
    map.insert(
        "bundle:/.manifest/topic/task.created/schema",
        json!({"$ref": "/schemas/task.json"}),
    )
    .unwrap();
    compile(
        &map,
        "bundle:/.manifest/topic/task.created/schema",
        RootKind::Payload,
    )
    .unwrap()
}

#[test]
fn view_required_is_sorted_intersection() {
    let mut map = ResourceMap::new();
    let topic = json!({"type": "object", "additionalProperties": false, "required": ["taskId", "title", "createdAt"],
        "properties": {"taskId": {"type": "string", "description": "a"}, "title": {"type": "string", "description": "b"},
                       "createdAt": {"type": "string", "description": "c"}, "notes": {"type": "string", "description": "d"}}});
    map.insert("bundle:/s.json", topic).unwrap();
    let s = compile(&map, "bundle:/s.json", RootKind::Payload).unwrap();
    let v = s.view(&fields(&["title", "taskId", "notes"])).unwrap();
    assert_eq!(v.required(), vec!["taskId", "title"]);
    assert_eq!(v.field_names(), vec!["notes", "taskId", "title"]);
    assert!(s.view(&fields(&["notes"])).unwrap().required().is_empty());
    let (_, res) = s.view(&fields(&["notes"])).unwrap().export();
    assert!(res["view:bundle:/s.json#"].get("required").is_none());
}

#[test]
fn view_ref_resolves_against_original() {
    let map = bundle_uri_map(&BTreeMap::new());
    let v = case(&map, "t").view(&fields(&["tags"])).unwrap();
    assert_eq!(valid(&v, json!({"tags": ["x"]})), Ok(()));
    assert!(valid(&v, json!({"tags": [1]})).is_err());
    assert!(valid(&v, json!({"tags": ["x".repeat(33)]})).is_err());
}

#[test]
fn projected_payload_validates_against_view() {
    let topic = topic_c1();
    let payloads = vector("c1/payloads.json");
    let summary: Vec<String> = payloads["summaryFields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap().to_owned())
        .collect();
    let view = topic.view(&summary).unwrap();
    for c in payloads["cases"].as_array().unwrap() {
        assert_eq!(valid(&topic, c["payload"].clone()), Ok(()), "{}", c["name"]);
        assert_eq!(valid(&view, c["summary"].clone()), Ok(()), "{}", c["name"]);
        assert!(
            matches!(
                valid(&view, c["payload"].clone()),
                Err(ValidationError::Invalid { .. })
            ),
            "{}",
            c["name"]
        );
    }
}

#[test]
fn bundled_ref_view_hash_changes() {
    let expected = vector("bundle-uri/expected.json");
    let mut got = BTreeMap::new();
    for name in [
        "t-id",
        "t-id-65",
        "t-id-tags",
        "t-id-tags-changed",
        "t-parent",
        "pa-doc-b",
    ] {
        let (k, h) = view_case(name);
        assert_eq!(expected["viewCases"][name]["key"], json!(k), "{name}");
        assert_eq!(expected["viewCases"][name]["hash"], json!(h), "{name}");
        got.insert(name, h);
    }
    assert_eq!(got.len(), expected["viewCases"].as_object().unwrap().len());
    assert_ne!(got["t-id"], got["t-id-65"]);
    assert_ne!(got["t-id-tags"], got["t-id-tags-changed"]);
    // A definition the view does not reach leaves its hash alone.
    let mut task =
        vector("bundle-uri/resources.json")["resources"]["bundle:/schemas/task.json"].clone();
    task["$defs"]["tag"]["maxLength"] = json!(33);
    let map = bundle_uri_map(&BTreeMap::from([(
        "bundle:/schemas/task.json".to_owned(),
        task,
    )]));
    assert_eq!(
        case(&map, "t")
            .view(&fields(&["id"]))
            .unwrap()
            .hash()
            .to_string(),
        got["t-id"]
    );
}

#[test]
fn view_with_recursive_field() {
    let map = bundle_uri_map(&BTreeMap::new());
    let v = case(&map, "t").view(&fields(&["parent"])).unwrap();
    assert_eq!(
        valid(&v, json!({"parent": {"id": "x", "title": "y"}})),
        Ok(())
    );
    assert!(
        valid(&v, json!({"parent": {"id": "x"}})).is_err(),
        "the full topic schema applies to parent"
    );
}

#[test]
fn view_key_and_document_root() {
    let map = bundle_uri_map(&BTreeMap::new());
    let pa = case(&map, "pa");
    let v = pa.view(&fields(&["doc", "b"])).unwrap();
    assert_eq!(v.export().0, "view:bundle:/schemas/pair.json#/$defs/a");
    // `#` is pair.json's document root, which accepts any value.
    assert_eq!(valid(&pa, json!({"doc": 5})), Ok(()));
    assert_eq!(valid(&v, json!({"doc": 5})), Ok(()));
}

#[test]
fn restricted_view_has_the_same_key() {
    let map = bundle_uri_map(&BTreeMap::new());
    let t = case(&map, "t");
    let wide = t.view(&fields(&["id", "tags"])).unwrap();
    let narrow = wide.view(&fields(&["id"])).unwrap();
    assert_eq!(narrow.export().0, wide.export().0);
    assert_eq!(narrow.hash(), t.view(&fields(&["id"])).unwrap().hash());
    // A view of a view takes the topic's fields again.
    assert!(wide.view(&fields(&["title"])).is_ok());
}

#[test]
fn view_unknown_field() {
    let map = bundle_uri_map(&BTreeMap::new());
    assert_eq!(
        case(&map, "t").view(&fields(&["nope"])).unwrap_err(),
        SchemaError::UnknownField("nope".into())
    );
}

#[test]
fn export_lists_reachable_resources() {
    let map = bundle_uri_map(&BTreeMap::new());
    let (root, res) = case(&map, "t").export();
    assert_eq!(root, "bundle:/schemas/task.json#");
    assert_eq!(
        res.keys().collect::<Vec<_>>(),
        vec![
            "bundle:/schemas/common/id.json",
            "bundle:/schemas/task.json"
        ]
    );
    assert_eq!(
        res["bundle:/schemas/task.json"],
        vector("bundle-uri/resources.json")["resources"]["bundle:/schemas/task.json"]
    );
}

#[test]
fn export_view() {
    let map = bundle_uri_map(&BTreeMap::new());
    let v = case(&map, "t").view(&fields(&["id"])).unwrap();
    let (root, res) = v.export();
    assert_eq!(root, "view:bundle:/schemas/task.json#");
    assert_eq!(
        res.keys().collect::<Vec<_>>(),
        vec![
            "bundle:/schemas/common/id.json",
            "view:bundle:/schemas/task.json#"
        ]
    );
    assert_eq!(
        res[&root]["properties"]["id"]["$ref"],
        json!("common/id.json")
    );
}

#[test]
fn export_follows_whole_resources() {
    // Sol 02 #2: `defs.json` is exported whole, so the reference in its
    // unused definition must be exported too.
    let mut map = ResourceMap::new();
    map.insert(
        "bundle:/root.json",
        json!({"$ref": "defs.json#/$defs/used"}),
    )
    .unwrap();
    map.insert(
        "bundle:/defs.json",
        json!({"$defs": {"used": {"type": "string"}, "other": {"$ref": "extra.json"}}}),
    )
    .unwrap();
    map.insert("bundle:/extra.json", json!({"type": "integer"}))
        .unwrap();
    map.insert("bundle:/unrelated.json", json!({"type": "null"}))
        .unwrap();
    let s = compile(&map, "bundle:/root.json", RootKind::Result).unwrap();
    let (root, res) = s.export();
    assert_eq!(root, "bundle:/defs.json#/$defs/used");
    assert_eq!(
        res.keys().collect::<Vec<_>>(),
        vec!["bundle:/defs.json", "bundle:/extra.json"]
    );
    // The hash still covers only what the subject reaches.
    let mut changed = map.clone();
    changed
        .insert("bundle:/extra.json", json!({"type": "boolean"}))
        .unwrap();
    assert_eq!(
        compile(&changed, "bundle:/root.json", RootKind::Result)
            .unwrap()
            .hash(),
        s.hash()
    );
}
