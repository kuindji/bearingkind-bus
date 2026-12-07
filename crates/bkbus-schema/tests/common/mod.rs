//! Fixture readers. Every integration test that needs a fixture schema reads
//! it through these; none copies one inline.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use bkbus_schema::ResourceMap;
use serde_json::Value;

/// A file under `conformance/vectors/schema/`, parsed under the JSON profile.
pub fn vector(rel: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance/vectors/schema")
        .join(rel);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    bkbus_json::parse_bytes(&bytes).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Every resource of `bundle-uri/resources.json`, with `replace` applied.
pub fn bundle_uri_map(replace: &BTreeMap<String, Value>) -> ResourceMap {
    let fixture = vector("bundle-uri/resources.json");
    let mut map = ResourceMap::new();
    for (uri, schema) in fixture["resources"].as_object().expect("resources") {
        let schema = replace.get(uri).unwrap_or(schema).clone();
        map.insert(uri, schema).expect("fixture URI");
    }
    for (uri, schema) in replace {
        if fixture["resources"].get(uri).is_none() {
            map.insert(uri, schema.clone()).expect("replacement URI");
        }
    }
    map
}

/// The fixture's cases as (name, root URI, kind name).
pub fn bundle_uri_cases() -> Vec<(String, String, String)> {
    vector("bundle-uri/resources.json")["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .map(|c| {
            let s = |k: &str| c[k].as_str().expect(k).to_owned();
            (s("name"), s("root"), s("kind"))
        })
        .collect()
}
