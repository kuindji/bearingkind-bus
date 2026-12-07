//! Public `ResourceMap` behaviour. Reference resolution, pointers and keys
//! are private and tested in `src/uri.rs` and `src/resource.rs`.

use bkbus_schema::{ResourceMap, SchemaError};
use serde_json::json;

#[test]
fn insert_rejects_non_bundle_uri() {
    let mut m = ResourceMap::new();
    for u in [
        "file:/x",
        "bundle://h/x",
        "bundle:/",
        "https://example.com/s.json",
    ] {
        assert_eq!(
            m.insert(u, json!({})),
            Err(SchemaError::BadUri(u.to_owned())),
            "{u}"
        );
    }
}

#[test]
fn insert_takes_raw_paths() {
    let mut m = ResourceMap::new();
    m.insert("bundle:/schemas/a b é.json", json!({})).unwrap();
    m.insert("bundle:/.manifest/topic/t/schema", json!({}))
        .unwrap();
}
