//! The resource map: every schema of a manifest version under its `bundle:`
//! URI (§6.4).

use std::collections::BTreeMap;

use serde_json::Value;

use crate::SchemaError;
use crate::uri::{Loc, parse_insert_uri};

/// Schemas by raw bundle path (`schemas/task.json`, `.manifest/topic/t/schema`).
#[derive(Clone, Debug, Default)]
pub struct ResourceMap {
    resources: BTreeMap<String, Value>,
}

impl ResourceMap {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a resource. `uri` is `bundle:/` followed by the **raw** path (not
    /// percent-encoded), as 03 forms it from the bundle file path or the
    /// manifest name. A second insert under the same URI replaces the first.
    pub fn insert(&mut self, uri: &str, schema: Value) -> Result<(), SchemaError> {
        let path = parse_insert_uri(uri)?;
        self.resources.insert(path, schema);
        Ok(())
    }

    /// Adds a resource under an already-parsed raw path.
    pub(crate) fn insert_raw(&mut self, path: &str, schema: Value) {
        self.resources.insert(path.to_owned(), schema);
    }

    /// The whole resource at `path`.
    pub(crate) fn resource(&self, path: &str) -> Option<&Value> {
        self.resources.get(path)
    }

    /// Every resource, by raw path.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.resources.iter()
    }

    /// The value `loc` points at, if the resource exists and the pointer
    /// resolves (RFC 6901: array tokens are `0` or digits without a leading zero).
    pub(crate) fn get(&self, loc: &Loc) -> Option<&Value> {
        let mut v = self.resources.get(&loc.path)?;
        for token in &loc.pointer {
            v = match v {
                Value::Object(m) => m.get(token)?,
                Value::Array(a) => a.get(array_index(token)?)?,
                _ => return None,
            };
        }
        Some(v)
    }
}

fn array_index(token: &str) -> Option<usize> {
    let ok = token == "0"
        || (!token.is_empty()
            && !token.starts_with('0')
            && token.bytes().all(|b| b.is_ascii_digit()));
    if ok { token.parse().ok() } else { None }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::uri::{key, resolve_ref};

    #[test]
    fn encoded_and_decoded_refs_meet() {
        let mut m = ResourceMap::new();
        m.insert("bundle:/schemas/a b.json", json!({"type": "string"}))
            .unwrap();
        let l = resolve_ref(&Loc::root("schemas/x.json"), "a%20b.json").unwrap();
        assert_eq!(m.get(&l), Some(&json!({"type": "string"})));
        assert_eq!(key(&l), "bundle:/schemas/a%20b.json#");
    }

    #[test]
    fn pointer_lookup() {
        let mut m = ResourceMap::new();
        m.insert("bundle:/s.json", json!({"a/b": [1, {"c": 2}], "x~": true}))
            .unwrap();
        let at = |p: &[&str]| {
            m.get(&Loc {
                path: "s.json".into(),
                pointer: p.iter().map(|s| (*s).to_owned()).collect(),
            })
            .cloned()
        };
        assert_eq!(at(&["a/b", "1", "c"]), Some(json!(2)));
        assert_eq!(at(&["x~"]), Some(json!(true)));
        assert_eq!(at(&["a/b", "01"]), None);
        assert_eq!(at(&["a/b", "-"]), None);
        assert_eq!(at(&["a/b", "2"]), None);
        assert_eq!(m.get(&Loc::root("t.json")), None);
    }
}
