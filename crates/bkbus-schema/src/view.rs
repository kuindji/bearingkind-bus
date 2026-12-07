//! View schemas (§6.4 "View schema", amendment 0004 decision 6) and the
//! Appendix E export.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use serde_json::{Map, Value};

use crate::SchemaError;
use crate::compile::{CompiledSchema, View};
use crate::program::Builder;
use crate::uri::{Loc, encode};

impl CompiledSchema {
    /// The derived view schema for `fields`: `type: object`, the fields'
    /// subschemas unchanged, `required` = the topic's `required` ∩ `fields`
    /// sorted (omitted when empty), `additionalProperties: false`. Its key is
    /// `view:` + the resolved root's key. References inside the copied fields
    /// resolve against the original resources. On a view, `fields` are taken
    /// from the topic's fields again (a restricted view has the same key).
    pub fn view(&self, fields: &[String]) -> Result<CompiledSchema, SchemaError> {
        let topic = self.topic_root_value();
        let props = topic.get("properties").and_then(Value::as_object);
        let mut copied = Map::new();
        for f in fields {
            let Some(sub) = props.and_then(|p| p.get(f)) else {
                return Err(SchemaError::UnknownField(f.clone()));
            };
            copied.insert(f.clone(), sub.clone());
        }
        let mut required: Vec<String> = topic
            .get("required")
            .and_then(Value::as_array)
            .map(|r| {
                r.iter()
                    .filter_map(Value::as_str)
                    .filter(|r| copied.contains_key(*r))
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        required.sort();
        required.dedup();
        let mut view = Map::new();
        view.insert("type".into(), Value::String("object".into()));
        view.insert("properties".into(), Value::Object(copied));
        if !required.is_empty() {
            view.insert(
                "required".into(),
                Value::Array(required.into_iter().map(Value::String).collect()),
            );
        }
        view.insert("additionalProperties".into(), Value::Bool(false));
        let value = Value::Object(view);
        // Built at the topic's root, so the copied fields are the topic's
        // own nodes. The view object holds no `$ref` and no pattern.
        let node = Builder {
            ids: &self.inner.ids,
            refs: &self.inner.refs,
            regex_ids: &HashMap::new(),
        }
        .node(&self.root, &value);
        Ok(CompiledSchema {
            inner: Arc::clone(&self.inner),
            root: self.root.clone(),
            root_id: self.root_id,
            view: Some(Arc::new(View { value, node })),
        })
    }

    /// Appendix E `{ root, resources }`. For a schema: the resolved root's
    /// key and every resource it reaches through references, whole and
    /// unexpanded, keyed by its `bundle:` URI. For a view: the `view:` key,
    /// the view value under it, and every original resource its fields reach.
    /// Resources are exported whole, so every reference anywhere in an
    /// exported resource is followed too: the export reopens on its own.
    pub fn export(&self) -> (String, BTreeMap<String, Value>) {
        let resource_uri = |l: &Loc| format!("bundle:/{}", encode(&l.path));
        let whole = |l: &Loc| {
            self.inner
                .map
                .get(&Loc::root(&l.path))
                .expect("checked resource")
                .clone()
        };
        let mut resources = BTreeMap::new();
        match &self.view {
            Some(v) => {
                resources.insert(self.view_key(), v.value.clone());
                for l in self.whole_resources(self.view_closure()) {
                    resources.insert(resource_uri(&l), whole(&l));
                }
                (self.view_key(), resources)
            }
            None => {
                for l in self.whole_resources(self.closure(vec![self.root.clone()])) {
                    resources.insert(resource_uri(&l), whole(&l));
                }
                (crate::uri::key(&self.root), resources)
            }
        }
    }
}

impl CompiledSchema {
    /// The document roots of the resources holding `locs`, closed under the
    /// references made anywhere in those resources.
    fn whole_resources(&self, locs: BTreeSet<Loc>) -> BTreeSet<Loc> {
        let mut done: BTreeSet<Loc> = BTreeSet::new();
        let mut work: Vec<Loc> = locs.iter().map(|l| Loc::root(&l.path)).collect();
        while !work.is_empty() {
            let fresh: Vec<Loc> = work
                .into_iter()
                .filter(|r| done.insert(r.clone()))
                .collect();
            work = self
                .closure(fresh)
                .into_iter()
                .map(|l| Loc::root(&l.path))
                .filter(|r| !done.contains(r))
                .collect();
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::{ResourceMap, RootKind, compile};

    fn fixture(name: &str) -> crate::CompiledSchema {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../conformance/vectors/schema/bundle-uri/resources.json");
        let v = bkbus_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
        let mut map = ResourceMap::new();
        for (uri, s) in v["resources"].as_object().unwrap() {
            map.insert(uri, s.clone()).unwrap();
        }
        compile(
            &map,
            &format!("bundle:/.manifest/topic/{name}/schema"),
            RootKind::Payload,
        )
        .unwrap()
    }

    fn keys(s: &crate::CompiledSchema) -> Vec<String> {
        s.view_input(&s.view.as_ref().unwrap().value)
            .into_iter()
            .map(|p| p.0)
            .collect()
    }

    #[test]
    fn view_with_recursive_field() {
        let v = fixture("t").view(&["parent".to_owned()]).unwrap();
        let k = keys(&v);
        assert_eq!(k[0], "view:bundle:/schemas/task.json#");
        assert_eq!(
            k.iter()
                .filter(|k| *k == "bundle:/schemas/task.json#")
                .count(),
            1,
            "{k:?}"
        );
    }

    #[test]
    fn view_key_distinct_from_resource_root() {
        let v = fixture("pa")
            .view(&["doc".to_owned(), "b".to_owned()])
            .unwrap();
        let input = v.view_input(&v.view.as_ref().unwrap().value);
        assert_eq!(input[0].0, "view:bundle:/schemas/pair.json#/$defs/a");
        let doc = input
            .iter()
            .find(|p| p.0 == "bundle:/schemas/pair.json#")
            .expect("the document root");
        assert_ne!(doc.1, input[0].1);
    }
}
