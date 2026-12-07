//! Registration checks (§6.4 as amended by 0004), all before anything is
//! compiled. The work list starts with the root's resource; a resource is
//! added when a reference lands in it, and each is checked whole, once.

use std::collections::{BTreeMap, HashMap, HashSet};

use regex::bytes::Regex;
use serde_json::Value;

use crate::SchemaError;
use crate::keywords::{self, Shape};
use crate::re2;
use crate::resource::ResourceMap;
use crate::uri::{Loc, key, resolve_ref};

const MAX_SCHEMA_BYTES: usize = 65_536;
const MAX_SCHEMA_DEPTH: usize = 32;
const MAX_ENUM_MEMBERS: usize = 1_000;
const MAX_ENUM_MEMBER_BYTES: usize = 4_096;

/// What a successful check yields.
pub(crate) struct Checked {
    /// Every checked resource, whole.
    pub(crate) map: ResourceMap,
    /// Compiled patterns and their weights, by (schema position, pattern text).
    pub(crate) regexes: HashMap<(Loc, String), (Regex, u64)>,
    /// Each `$ref`'s target, by the schema position that holds it.
    pub(crate) refs: HashMap<Loc, Loc>,
}

struct Ref {
    from: Loc,
    reference: String,
    target: Loc,
}

#[derive(Default)]
struct State {
    positions: HashSet<Loc>,
    regexes: HashMap<(Loc, String), (Regex, u64)>,
    refs: Vec<Ref>,
    weight: u64,
}

/// Checks the resource at `root_path` and every resource its references
/// reach. `root_path` exists in `map`.
pub(crate) fn check(map: &ResourceMap, root_path: &str) -> Result<Checked, SchemaError> {
    let mut st = State::default();
    let mut checked = ResourceMap::new();
    let mut queue = vec![root_path.to_owned()];
    let mut seen: HashSet<String> = queue.iter().cloned().collect();
    while let Some(path) = queue.pop() {
        let value = map.resource(&path).expect("queued only when present");
        let root = Loc::root(&path);
        if bkbus_json::serialized_len(value) > MAX_SCHEMA_BYTES {
            return Err(SchemaError::TooLarge(key(&root)));
        }
        if bkbus_json::depth(value) > MAX_SCHEMA_DEPTH {
            return Err(SchemaError::TooDeep(key(&root)));
        }
        checked.insert_raw(&path, value.clone());
        let first_ref = st.refs.len();
        match value {
            Value::Object(_) | Value::Bool(_) => walk(&mut st, &root, value, true)?,
            _ if path == root_path => {
                return Err(SchemaError::BadRoot {
                    uri: key(&root),
                    reason: "not a schema".into(),
                });
            }
            // Not a schema: it has no schema positions, so a reference into it
            // fails the target check below.
            _ => {}
        }
        for r in &mut st.refs[first_ref..] {
            r.target = resolve_ref(&Loc::root(&r.from.path), &r.reference)?;
            if map.resource(&r.target.path).is_none() {
                return Err(SchemaError::UnresolvedRef {
                    reference: r.reference.clone(),
                    path: r.target.path.clone(),
                });
            }
            if seen.insert(r.target.path.clone()) {
                queue.push(r.target.path.clone());
            }
        }
    }
    for r in &st.refs {
        if !st.positions.contains(&r.target) {
            return Err(SchemaError::BadRefTarget {
                reference: r.reference.clone(),
                at: key(&r.from),
            });
        }
    }
    check_cycles(&checked, &st)?;
    let refs = st.refs.into_iter().map(|r| (r.from, r.target)).collect();
    Ok(Checked {
        map: checked,
        regexes: st.regexes,
        refs,
    })
}

/// Walks one schema position and everything below it.
fn walk(st: &mut State, loc: &Loc, value: &Value, resource_root: bool) -> Result<(), SchemaError> {
    st.positions.insert(loc.clone());
    let Value::Object(obj) = value else {
        return Ok(());
    };
    let at = || key(loc);
    for (name, v) in obj {
        if keywords::UNSUPPORTED.contains(&name.as_str()) {
            return Err(SchemaError::Unsupported {
                keyword: name.clone(),
                at: at(),
            });
        }
        if name == "$schema" && (!resource_root || v.as_str() != Some(keywords::SCHEMA_URI)) {
            return Err(SchemaError::Unsupported {
                keyword: name.clone(),
                at: at(),
            });
        }
        let Some((_, shape)) = keywords::lookup(name) else {
            return Err(SchemaError::UnknownKeyword {
                keyword: name.clone(),
                at: at(),
            });
        };
        if !shape_ok(shape, v) {
            return Err(SchemaError::BadKeywordShape {
                keyword: name.clone(),
                at: at(),
                expected: shape.expected(),
            });
        }
    }
    if let Some(Value::Array(members)) = obj.get("enum")
        && (members.len() > MAX_ENUM_MEMBERS
            || members
                .iter()
                .any(|m| bkbus_json::serialized_len(m) > MAX_ENUM_MEMBER_BYTES))
    {
        return Err(SchemaError::EnumTooLarge(at()));
    }
    if obj
        .get("const")
        .is_some_and(|c| bkbus_json::serialized_len(c) > MAX_ENUM_MEMBER_BYTES)
    {
        return Err(SchemaError::EnumTooLarge(at()));
    }
    if let Some(Value::String(p)) = obj.get("pattern") {
        add_regex(st, loc, p)?;
    }
    if let Some(Value::Object(pp)) = obj.get("patternProperties") {
        for p in pp.keys() {
            add_regex(st, loc, p)?;
        }
    }
    if let Some(Value::String(r)) = obj.get("$ref") {
        st.refs.push(Ref {
            from: loc.clone(),
            reference: r.clone(),
            target: loc.clone(),
        });
    }
    for (tokens, child, _) in keywords::child_positions(obj) {
        let mut child_loc = loc.clone();
        child_loc.pointer.extend(tokens);
        walk(st, &child_loc, child, false)?;
    }
    Ok(())
}

fn add_regex(st: &mut State, loc: &Loc, pattern: &str) -> Result<(), SchemaError> {
    let bad = |err: String| SchemaError::BadRegex { at: key(loc), err };
    let t = re2::translate(pattern).map_err(bad)?;
    st.weight += t.weight;
    if st.weight > re2::MAX_SCHEMA_WEIGHT {
        return Err(bad(format!(
            "the schema's patterns weigh more than {}",
            re2::MAX_SCHEMA_WEIGHT
        )));
    }
    // The bytes engine, as RE2 matches: Unicode mode is on, but empty
    // matches may fall inside a UTF-8 sequence (`\\B` in `aéa`). The group
    // depth is limited by the dialect, so Rust's nesting limit never decides.
    let regex = regex::bytes::RegexBuilder::new(&t.rust)
        .nest_limit(1000)
        .size_limit(16 << 20)
        .dfa_size_limit(2 << 20)
        .build()
        .map_err(|e| bad(e.to_string()))?;
    st.regexes
        .insert((loc.clone(), pattern.to_owned()), (regex, t.weight));
    Ok(())
}

fn shape_ok(shape: Shape, v: &Value) -> bool {
    let is_schema = |v: &Value| v.is_object() || v.is_boolean();
    let distinct_strings = |v: &Value| match v {
        Value::Array(a) => {
            let mut seen = HashSet::new();
            a.iter().all(|s| s.as_str().is_some_and(|s| seen.insert(s)))
        }
        _ => false,
    };
    match shape {
        Shape::Schema => is_schema(v),
        Shape::SchemaArray => v
            .as_array()
            .is_some_and(|a| !a.is_empty() && a.iter().all(is_schema)),
        Shape::SchemaMap => v.as_object().is_some_and(|m| m.values().all(is_schema)),
        Shape::String => v.is_string(),
        Shape::Type => match v {
            Value::String(s) => keywords::TYPE_NAMES.contains(&s.as_str()),
            Value::Array(a) => {
                !a.is_empty()
                    && distinct_strings(v)
                    && a.iter()
                        .all(|s| keywords::TYPE_NAMES.contains(&s.as_str().unwrap_or("")))
            }
            _ => false,
        },
        Shape::Array => v.is_array(),
        Shape::Any => true,
        Shape::Number => v.is_number(),
        Shape::PositiveNumber => v.as_f64().is_some_and(|f| f > 0.0),
        Shape::NonNegInt => keywords::non_neg_int(v).is_some(),
        Shape::Bool => v.is_boolean(),
        Shape::StringSet => distinct_strings(v),
        Shape::StringSetMap => v
            .as_object()
            .is_some_and(|m| m.values().all(distinct_strings)),
    }
}

/// The cycle graph of §6.4: nodes are schema positions; edges are `$ref` and
/// the applicators that apply a subschema to the same instance location
/// (`then`/`else` only beside an `if`). `$defs` containment is not an edge.
/// Every edge but `$ref` goes from a schema to one inside it, so any cycle
/// holds a `$ref`.
fn check_cycles(map: &ResourceMap, st: &State) -> Result<(), SchemaError> {
    let mut edges: BTreeMap<&Loc, Vec<Loc>> = BTreeMap::new();
    for r in &st.refs {
        edges.entry(&r.from).or_default().push(r.target.clone());
    }
    let mut nodes: Vec<&Loc> = st.positions.iter().collect();
    nodes.sort();
    for loc in &nodes {
        let Some(Value::Object(obj)) = map.get(loc) else {
            continue;
        };
        for (tokens, _, kw) in keywords::child_positions(obj) {
            let same_location = match kw {
                "allOf" | "anyOf" | "oneOf" | "not" | "if" | "dependentSchemas" => true,
                "then" | "else" => obj.contains_key("if"),
                _ => false,
            };
            if same_location {
                let mut child = (*loc).clone();
                child.pointer.extend(tokens);
                edges.entry(loc).or_default().push(child);
            }
        }
    }
    // Iterative DFS with colours: 1 = on the stack, 2 = done.
    let mut colour: HashMap<&Loc, u8> = HashMap::new();
    for start in nodes {
        if colour.contains_key(start) {
            continue;
        }
        let mut stack: Vec<(&Loc, usize)> = vec![(start, 0)];
        colour.insert(start, 1);
        while let Some((node, i)) = stack.pop() {
            let next = edges.get(node).and_then(|e| e.get(i));
            match next {
                Some(n) => {
                    stack.push((node, i + 1));
                    let n = st.positions.get(n).expect("edges end at positions");
                    match colour.get(n) {
                        Some(1) => return Err(SchemaError::RefCycle(key(n))),
                        Some(_) => {}
                        None => {
                            colour.insert(n, 1);
                            stack.push((n, 0));
                        }
                    }
                }
                None => {
                    colour.insert(node, 2);
                }
            }
        }
    }
    Ok(())
}
