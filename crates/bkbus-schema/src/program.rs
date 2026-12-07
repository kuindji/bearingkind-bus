//! The compiled form the validator runs on (Sol 02 round 2, findings 2 and
//! 4): an arena of schema nodes, children and `$ref` targets by `NodeId`,
//! regexes by `RegexId`. Validation never touches a `Loc`, a resource-map
//! lookup or a pattern string; everything a keyword needs from its schema
//! (sibling keywords, name charges, serialized lengths) is computed here,
//! once, at registration.

use std::collections::{HashMap, HashSet};

use regex::bytes::Regex;
use serde_json::{Map, Number, Value};

use crate::keywords;
use crate::resource::ResourceMap;
use crate::uri::Loc;

pub(crate) type NodeId = u32;
pub(crate) type RegexId = u32;

/// Every schema position of the checked resources, and their regexes.
#[derive(Debug, Default)]
pub(crate) struct Program {
    pub(crate) nodes: Vec<Node>,
    /// Each regex with its charge factor `max(1, ⌈w/64⌉)` (0007).
    pub(crate) regexes: Vec<(Regex, u64)>,
    /// Whether any node has `propertyNames`, whose subschemas apply to
    /// member names as strings.
    pub(crate) property_names: bool,
}

#[derive(Debug)]
pub(crate) enum Node {
    /// A boolean schema, or an object holding only free keywords (the
    /// annotations, `$defs`, `$schema`, `$comment`): it charges nothing and
    /// depends on nothing.
    Const(bool),
    Obj(ObjNode),
}

#[derive(Debug)]
pub(crate) struct ObjNode {
    /// The keywords that cost a step, in evaluation order (the object's
    /// member order). Free keywords do nothing and are left out.
    pub(crate) kws: Vec<Kw>,
    /// `patternProperties`' regexes in member order; empty without one. The
    /// (pattern, name) matches are made once per application, before any
    /// keyword runs: `additionalProperties` sorts first and needs them too.
    pub(crate) patterns: Vec<RegexId>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Cmp {
    Max,
    ExclusiveMax,
    Min,
    ExclusiveMin,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Measure {
    /// A string's length in scalars, charged by its bytes.
    Chars,
    Items,
    Members,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Comb {
    All,
    Any,
    One,
}

/// One keyword, with what it needs from its siblings.
#[derive(Debug)]
pub(crate) enum Kw {
    /// Costs its step only: `then`/`else` (applied by `if`),
    /// `minContains`/`maxContains` (judged by `contains`), `uniqueItems: false`.
    Step,
    Ref(NodeId),
    /// A bit per `keywords::TYPE_NAMES` entry.
    Type(u8),
    /// Members with their serialized lengths.
    Enum(Vec<(Value, usize)>),
    Const(Value, usize),
    MultipleOf(Number),
    Bound {
        cmp: Cmp,
        limit: f64,
        name: &'static str,
    },
    Count {
        of: Measure,
        max: bool,
        bound: u64,
        name: &'static str,
    },
    Pattern(RegexId),
    UniqueItems,
    Contains {
        sub: NodeId,
        min: u64,
        max: Option<u64>,
    },
    /// `steps` is the sum of the listed names' charges.
    Required {
        names: Vec<String>,
        steps: u64,
    },
    DependentRequired {
        entries: Vec<(String, Vec<String>)>,
        steps: u64,
    },
    Properties {
        entries: Vec<(String, NodeId)>,
        steps: u64,
    },
    /// The subschemas, in the order of `ObjNode::patterns`.
    PatternProperties(Vec<NodeId>),
    AdditionalProperties {
        sub: NodeId,
        /// The `properties` names beside it, hashed: a lookup reads the name
        /// once (Sol round 4 #3).
        named: HashSet<String>,
    },
    PropertyNames(NodeId),
    /// The non-constant entries by index, the first `false` entry, and the
    /// entry count. `true` entries are left out: applying them is nothing.
    PrefixItems {
        entries: Vec<(usize, NodeId)>,
        first_false: Option<usize>,
        len: usize,
    },
    Items {
        sub: NodeId,
        /// The `prefixItems` count beside it.
        skip: usize,
    },
    Combine {
        comb: Comb,
        branches: Vec<NodeId>,
    },
    Not(NodeId),
    If {
        cond: NodeId,
        then: Option<NodeId>,
        els: Option<NodeId>,
    },
    DependentSchemas {
        entries: Vec<(String, NodeId)>,
        steps: u64,
    },
}

/// The units of pattern weight one step pays for, per 64 bytes matched.
const WEIGHT_PER_STEP: u64 = 64;

pub(crate) fn steps_for(bytes: usize) -> u64 {
    (bytes as u64).div_ceil(64).max(1)
}

/// The charge for looking up one member name (amendment 0007).
pub(crate) fn name_steps(name: &str) -> u64 {
    steps_for(name.len())
}

/// The outcome of a subschema that charges nothing and depends on nothing.
fn constant(schema: &Value) -> Option<bool> {
    match schema {
        Value::Bool(b) => Some(*b),
        Value::Object(o) => o.keys().all(|k| !keywords::costs_step(k)).then_some(true),
        _ => None,
    }
}

impl Program {
    /// Whether `id` is a constant node, and its outcome.
    pub(crate) fn constant(&self, id: NodeId) -> Option<bool> {
        match self.nodes[id as usize] {
            Node::Const(b) => Some(b),
            Node::Obj(_) => None,
        }
    }
}

/// What the builder resolves positions against.
pub(crate) struct Builder<'a> {
    pub(crate) ids: &'a HashMap<Loc, NodeId>,
    pub(crate) refs: &'a HashMap<Loc, Loc>,
    pub(crate) regex_ids: &'a HashMap<(Loc, String), RegexId>,
}

/// Compiles every schema position of the checked resources. Returns the
/// program and each position's ID.
pub(crate) fn build(
    map: &ResourceMap,
    refs: &HashMap<Loc, Loc>,
    regexes: HashMap<(Loc, String), (Regex, u64)>,
) -> (Program, HashMap<Loc, NodeId>) {
    let mut positions: Vec<(Loc, &Value)> = Vec::new();
    for (path, value) in map.iter() {
        if value.is_object() || value.is_boolean() {
            collect(&mut positions, Loc::root(path), value);
        }
    }
    let ids: HashMap<Loc, NodeId> = positions
        .iter()
        .enumerate()
        .map(|(i, (l, _))| {
            (
                l.clone(),
                NodeId::try_from(i).expect("positions fit in u32"),
            )
        })
        .collect();
    let mut program = Program::default();
    let mut regex_ids = HashMap::with_capacity(regexes.len());
    for (k, (re, weight)) in regexes {
        regex_ids.insert(k, RegexId::try_from(program.regexes.len()).expect("fits"));
        program
            .regexes
            .push((re, weight.div_ceil(WEIGHT_PER_STEP).max(1)));
    }
    let b = Builder {
        ids: &ids,
        refs,
        regex_ids: &regex_ids,
    };
    program.nodes = positions.iter().map(|(l, v)| b.node(l, v)).collect();
    program.property_names = program.nodes.iter().any(|n| match n {
        Node::Obj(o) => o.kws.iter().any(|k| matches!(k, Kw::PropertyNames(_))),
        Node::Const(_) => false,
    });
    (program, ids)
}

fn collect<'v>(out: &mut Vec<(Loc, &'v Value)>, loc: Loc, value: &'v Value) {
    if let Value::Object(obj) = value {
        for (tokens, child, _) in keywords::child_positions(obj) {
            let mut l = loc.clone();
            l.pointer.extend(tokens);
            collect(out, l, child);
        }
    }
    out.push((loc, value));
}

fn static_name(kw: &str) -> &'static str {
    keywords::KEYWORDS
        .iter()
        .find(|(n, _, _)| *n == kw)
        .map_or("unknown", |(n, _, _)| n)
}

fn type_bit(name: &str) -> u8 {
    let i = keywords::TYPE_NAMES
        .iter()
        .position(|t| *t == name)
        .expect("checked type name");
    1 << i
}

impl Builder<'_> {
    /// The node for the schema `value` at `loc`. Its children are positions
    /// under `loc`, so a view built at the topic's root reaches the topic's
    /// own nodes.
    pub(crate) fn node(&self, loc: &Loc, value: &Value) -> Node {
        match (constant(value), value) {
            (Some(b), _) => Node::Const(b),
            (None, Value::Object(obj)) => Node::Obj(self.obj(loc, obj)),
            _ => unreachable!("checked: schema positions hold schemas"),
        }
    }

    fn child(&self, loc: &Loc, tokens: &[&str]) -> NodeId {
        let mut l = loc.clone();
        l.pointer.extend(tokens.iter().map(|t| (*t).to_owned()));
        *self.ids.get(&l).expect("a checked position")
    }

    fn regex(&self, loc: &Loc, pattern: &str) -> RegexId {
        *self
            .regex_ids
            .get(&(loc.clone(), pattern.to_owned()))
            .expect("compiled at registration")
    }

    fn obj(&self, loc: &Loc, obj: &Map<String, Value>) -> ObjNode {
        let patterns = match obj.get("patternProperties") {
            Some(Value::Object(pp)) => pp.keys().map(|p| self.regex(loc, p)).collect(),
            _ => Vec::new(),
        };
        let kws = obj
            .iter()
            .filter(|(kw, _)| keywords::costs_step(kw))
            .map(|(kw, value)| self.keyword(loc, obj, kw, value))
            .collect();
        ObjNode { kws, patterns }
    }

    #[allow(clippy::too_many_lines)]
    fn keyword(&self, loc: &Loc, obj: &Map<String, Value>, kw: &str, value: &Value) -> Kw {
        let name = static_name(kw);
        let int = || keywords::non_neg_int(value).expect("checked shape");
        let names = |v: &Value| -> Vec<String> {
            v.as_array()
                .expect("checked shape")
                .iter()
                .map(|s| s.as_str().expect("checked shape").to_owned())
                .collect()
        };
        let members = |kw: &str| -> Vec<(String, NodeId)> {
            value
                .as_object()
                .expect("checked shape")
                .keys()
                .map(|n| (n.clone(), self.child(loc, &[kw, n])))
                .collect()
        };
        let count = |of, max| Kw::Count {
            of,
            max,
            bound: int(),
            name,
        };
        match kw {
            "$ref" => Kw::Ref(
                *self
                    .ids
                    .get(self.refs.get(loc).expect("resolved at registration"))
                    .expect("checked target"),
            ),
            "type" => Kw::Type(match value {
                Value::String(t) => type_bit(t),
                Value::Array(ts) => ts
                    .iter()
                    .map(|t| type_bit(t.as_str().expect("checked shape")))
                    .fold(0, |a, b| a | b),
                _ => unreachable!("checked shape"),
            }),
            "enum" => Kw::Enum(
                value
                    .as_array()
                    .expect("checked shape")
                    .iter()
                    .map(|m| (m.clone(), bkbus_json::serialized_len(m)))
                    .collect(),
            ),
            "const" => Kw::Const(value.clone(), bkbus_json::serialized_len(value)),
            "multipleOf" => Kw::MultipleOf(value.as_number().expect("checked shape").clone()),
            "maximum" | "exclusiveMaximum" | "minimum" | "exclusiveMinimum" => Kw::Bound {
                cmp: match kw {
                    "maximum" => Cmp::Max,
                    "exclusiveMaximum" => Cmp::ExclusiveMax,
                    "minimum" => Cmp::Min,
                    _ => Cmp::ExclusiveMin,
                },
                limit: value.as_f64().expect("profile numbers are finite"),
                name,
            },
            "maxLength" => count(Measure::Chars, true),
            "minLength" => count(Measure::Chars, false),
            "maxItems" => count(Measure::Items, true),
            "minItems" => count(Measure::Items, false),
            "maxProperties" => count(Measure::Members, true),
            "minProperties" => count(Measure::Members, false),
            "pattern" => Kw::Pattern(self.regex(loc, value.as_str().expect("checked shape"))),
            "uniqueItems" if value == &Value::Bool(true) => Kw::UniqueItems,
            "contains" => Kw::Contains {
                sub: self.child(loc, &["contains"]),
                min: obj
                    .get("minContains")
                    .and_then(keywords::non_neg_int)
                    .unwrap_or(1),
                max: obj.get("maxContains").and_then(keywords::non_neg_int),
            },
            "required" => {
                let names = names(value);
                let steps = names.iter().map(|n| name_steps(n)).sum();
                Kw::Required { names, steps }
            }
            "dependentRequired" => {
                let entries: Vec<(String, Vec<String>)> = value
                    .as_object()
                    .expect("checked shape")
                    .iter()
                    .map(|(k, deps)| (k.clone(), names(deps)))
                    .collect();
                let steps = entries
                    .iter()
                    .map(|(k, deps)| {
                        name_steps(k) + deps.iter().map(|d| name_steps(d)).sum::<u64>()
                    })
                    .sum();
                Kw::DependentRequired { entries, steps }
            }
            "properties" | "dependentSchemas" => {
                let entries = members(kw);
                let steps = entries.iter().map(|(n, _)| name_steps(n)).sum();
                if kw == "properties" {
                    Kw::Properties { entries, steps }
                } else {
                    Kw::DependentSchemas { entries, steps }
                }
            }
            "patternProperties" => {
                Kw::PatternProperties(members(kw).into_iter().map(|(_, id)| id).collect())
            }
            "additionalProperties" => Kw::AdditionalProperties {
                sub: self.child(loc, &["additionalProperties"]),
                named: match obj.get("properties") {
                    Some(Value::Object(p)) => p.keys().cloned().collect(),
                    _ => HashSet::new(),
                },
            },
            "propertyNames" => Kw::PropertyNames(self.child(loc, &["propertyNames"])),
            "prefixItems" => {
                let all = value.as_array().expect("checked shape");
                let mut entries = Vec::new();
                let mut first_false = None;
                for (i, sub) in all.iter().enumerate() {
                    match constant(sub) {
                        Some(true) => {}
                        Some(false) => {
                            first_false = first_false.or(Some(i));
                        }
                        None => {
                            entries.push((i, self.child(loc, &["prefixItems", &i.to_string()])))
                        }
                    }
                }
                Kw::PrefixItems {
                    entries,
                    first_false,
                    len: all.len(),
                }
            }
            "items" => Kw::Items {
                sub: self.child(loc, &["items"]),
                skip: obj
                    .get("prefixItems")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len),
            },
            "allOf" | "anyOf" | "oneOf" => Kw::Combine {
                comb: match kw {
                    "allOf" => Comb::All,
                    "anyOf" => Comb::Any,
                    _ => Comb::One,
                },
                branches: (0..value.as_array().expect("checked shape").len())
                    .map(|i| self.child(loc, &[kw, &i.to_string()]))
                    .collect(),
            },
            "not" => Kw::Not(self.child(loc, &["not"])),
            "if" => Kw::If {
                cond: self.child(loc, &["if"]),
                then: obj.contains_key("then").then(|| self.child(loc, &["then"])),
                els: obj.contains_key("else").then(|| self.child(loc, &["else"])),
            },
            // `then`, `else`, `minContains`, `maxContains`, `uniqueItems: false`.
            _ => Kw::Step,
        }
    }
}
