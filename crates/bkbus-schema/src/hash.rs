//! Schema hashes (§6.5 as amended by 0004, decisions 1–3 and 8).
//!
//! For a subject, the hash array is the subject's `[key, value]` pair, then
//! the pairs of every schema it transitively references, sorted by key in
//! UTF-8 byte order; each key once. References are found by walking schema
//! positions only. `hash = sha256(canonical(array))`.

use std::collections::{BTreeMap, BTreeSet};

use bkbus_json::Hash;
use serde_json::Value;

use crate::compile::CompiledSchema;
use crate::keywords;
use crate::uri::{Loc, key};

impl CompiledSchema {
    /// The whole-schema hash: the resolved root is the subject. For a view,
    /// the view schema under its `view:` key (decision 6).
    pub fn hash(&self) -> Hash {
        let input = match &self.view {
            Some(v) => self.view_input(&v.value),
            None => self.hash_input(&self.root),
        };
        bkbus_json::canonical_hash(&pairs(input))
    }

    /// One hash per top-level field of the resolved root (of the view, for a
    /// view), the subject being `<resolved root>/properties/<field>`.
    pub fn field_hashes(&self) -> BTreeMap<String, Hash> {
        self.field_names()
            .into_iter()
            .map(|f| {
                let subject = self.field_loc(&f);
                (
                    f,
                    bkbus_json::canonical_hash(&pairs(self.hash_input(&subject))),
                )
            })
            .collect()
    }

    pub(crate) fn field_loc(&self, field: &str) -> Loc {
        let mut l = self.root.clone();
        l.pointer
            .extend(["properties".to_owned(), field.to_owned()]);
        l
    }

    /// The ordered pairs for `subject`.
    pub(crate) fn hash_input(&self, subject: &Loc) -> Vec<(String, Value)> {
        let closure = self.closure(vec![subject.clone()]);
        let mut out = vec![(key(subject), self.value_at(subject))];
        out.extend(self.sorted_pairs(closure.iter().filter(|l| *l != subject)));
        out
    }

    /// The ordered pairs of a view: its own pair first, then everything the
    /// copied fields reference, transitively, sorted.
    pub(crate) fn view_input(&self, view: &Value) -> Vec<(String, Value)> {
        let mut out = vec![(self.view_key(), view.clone())];
        out.extend(self.sorted_pairs(self.view_closure().iter()));
        out
    }

    pub(crate) fn view_key(&self) -> String {
        format!("view:{}", key(&self.root))
    }

    /// Everything the view's copied fields reference, transitively. The
    /// fields sit at the topic's own locations.
    pub(crate) fn view_closure(&self) -> BTreeSet<Loc> {
        let mut targets = Vec::new();
        for f in self.field_names() {
            let l = self.field_loc(&f);
            let v = self.inner.map.get(&l).expect("checked field");
            self.refs_below(&l, v, &mut targets);
        }
        self.closure(targets)
    }

    fn value_at(&self, loc: &Loc) -> Value {
        self.inner.map.get(loc).expect("checked position").clone()
    }

    fn sorted_pairs<'a>(&self, locs: impl Iterator<Item = &'a Loc>) -> Vec<(String, Value)> {
        let mut rest: Vec<(String, Value)> = locs.map(|l| (key(l), self.value_at(l))).collect();
        rest.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
        rest
    }

    /// The seeds and every location their references reach, transitively.
    pub(crate) fn closure(&self, seeds: Vec<Loc>) -> BTreeSet<Loc> {
        let mut seen: BTreeSet<Loc> = seeds.iter().cloned().collect();
        let mut work = seeds;
        while let Some(loc) = work.pop() {
            let value = self.inner.map.get(&loc).expect("checked position");
            let mut targets = Vec::new();
            self.refs_below(&loc, value, &mut targets);
            for t in targets {
                if seen.insert(t.clone()) {
                    work.push(t);
                }
            }
        }
        seen
    }

    /// The targets of every `$ref` in the schema positions at and below `loc`.
    fn refs_below(&self, loc: &Loc, value: &Value, out: &mut Vec<Loc>) {
        let Value::Object(obj) = value else { return };
        if let Some(t) = self.inner.refs.get(loc) {
            out.push(t.clone());
        }
        for (tokens, child, _) in keywords::child_positions(obj) {
            let mut l = loc.clone();
            l.pointer.extend(tokens);
            self.refs_below(&l, child, out);
        }
    }
}

pub(crate) fn pairs(input: Vec<(String, Value)>) -> Value {
    Value::Array(
        input
            .into_iter()
            .map(|(k, v)| Value::Array(vec![Value::String(k), v]))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::{ResourceMap, RootKind, compile};

    fn fixture_map() -> ResourceMap {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../conformance/vectors/schema/bundle-uri/resources.json");
        let v = bkbus_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
        let mut map = ResourceMap::new();
        for (uri, s) in v["resources"].as_object().unwrap() {
            map.insert(uri, s.clone()).unwrap();
        }
        map
    }

    fn t() -> CompiledSchema {
        compile(
            &fixture_map(),
            "bundle:/.manifest/topic/t/schema",
            RootKind::Payload,
        )
        .unwrap()
    }

    #[test]
    fn order_reading_is_pinned() {
        let s = t();
        let mut subject = s.root.clone();
        subject
            .pointer
            .extend(["properties".to_owned(), "tags".to_owned()]);
        let input = s.hash_input(&subject);
        assert_eq!(input[0].0, "bundle:/schemas/task.json#/properties/tags");
        let mut sorted = input.clone();
        sorted.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
        assert_eq!(sorted[0].0, "bundle:/schemas/task.json#/$defs/tag");
        assert_ne!(
            bkbus_json::canonical_hash(&pairs(input)),
            bkbus_json::canonical_hash(&pairs(sorted))
        );
    }

    #[test]
    fn escaped_field_keys() {
        let s = compile(
            &fixture_map(),
            "bundle:/.manifest/topic/odd/schema",
            RootKind::Payload,
        )
        .unwrap();
        let subject = |f: &str| {
            let mut l = s.root.clone();
            l.pointer.extend(["properties".to_owned(), f.to_owned()]);
            key(&l)
        };
        let base = "bundle:/.manifest/topic/odd/schema#/properties/";
        for (f, k) in [
            ("a/b", "a~1b"),
            ("a b", "a%20b"),
            ("50%", "50%25"),
            ("é", "%C3%A9"),
            ("$ref", "$ref"),
        ] {
            assert_eq!(subject(f), format!("{base}{k}"));
        }
        let mut ext = s.root.clone();
        ext.pointer
            .extend(["properties".to_owned(), "ext".to_owned()]);
        let keys: Vec<String> = s.hash_input(&ext).into_iter().map(|p| p.0).collect();
        assert!(
            keys.contains(&"bundle:/schemas/a%20b%20%C3%A9.json#".to_owned()),
            "{keys:?}"
        );
    }

    #[test]
    fn recursion_terminates() {
        let s = t();
        for f in ["parent", "tree"] {
            let mut l = s.root.clone();
            l.pointer.extend(["properties".to_owned(), f.to_owned()]);
            let keys: Vec<String> = s.hash_input(&l).into_iter().map(|p| p.0).collect();
            let unique: BTreeSet<&String> = keys.iter().collect();
            assert_eq!(unique.len(), keys.len(), "{f}: {keys:?}");
        }
    }
}
