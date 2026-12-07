//! The metered validator of §11.5 step 9 (§6.4 as amended by 0004).
//!
//! The cost is that of the full evaluation §6.4 defines, whatever the order:
//! every listed application is made, even where the result is already known,
//! so the evaluator never short-circuits a branch. It stops early only with
//! `StepLimit`. Validation starts at the resolved root, so a root alias
//! costs nothing.

use serde_json::{Map, Number, Value};

use crate::compile::CompiledSchema;
use crate::decimal;
use crate::keywords;
use crate::uri::Loc;

/// The work budget for one instance (§6.4: 100 000 per instance).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepMeter {
    pub remaining: u64,
}

impl StepMeter {
    pub fn new(steps: u64) -> Self {
        StepMeter { remaining: steps }
    }

    fn charge(&mut self, steps: u64) -> Result<(), ValidationError> {
        match self.remaining.checked_sub(steps) {
            Some(r) => {
                self.remaining = r;
                Ok(())
            }
            None => {
                self.remaining = 0;
                Err(ValidationError::StepLimit)
            }
        }
    }
}

/// A §11.5 step 9 failure. Callers map every variant to `invalid-payload`.
/// There is no JSON-profile variant: profile failures are `JsonError`s at
/// decoding, before step 0.
#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    #[error("instance at {instance_path:?} fails {keyword}")]
    Invalid {
        instance_path: String,
        keyword: &'static str,
    },
    #[error("validation step limit reached")]
    StepLimit,
    #[error("instance nested deeper than 32 levels")]
    TooDeep,
}

const MAX_INSTANCE_DEPTH: usize = 32;
/// Stack growth: when less than this is left, continue on a new segment.
const RED_ZONE: usize = 128 * 1024;
const STACK_SEGMENT: usize = 2 * 1024 * 1024;

/// The first failure found, in evaluation order.
type Failure = (String, &'static str);
/// `Ok(None)` valid, `Ok(Some(f))` invalid, `Err(StepLimit)`.
type Outcome = Result<Option<Failure>, ValidationError>;

impl CompiledSchema {
    /// Validates `instance` at §11.5 step 9.
    ///
    /// **Precondition:** `instance` came from `bkbus_json::parse`/`parse_bytes`
    /// or passed `bkbus_json::check_value`. The validator does not check the
    /// JSON profile.
    pub fn validate(&self, instance: &Value, meter: &mut StepMeter) -> Result<(), ValidationError> {
        if bkbus_json::depth(instance) > MAX_INSTANCE_DEPTH {
            return Err(ValidationError::TooDeep);
        }
        let root = self.root.clone();
        // A view's fields sit at the topic's own locations, so references
        // inside them resolve against the original resources (decision 6).
        let schema = self.root_value();
        let mut ev = Eval {
            schema: self,
            meter,
        };
        match ev.apply(&root, schema, instance, &Path::Root)? {
            None => Ok(()),
            Some((instance_path, keyword)) => Err(ValidationError::Invalid {
                instance_path,
                keyword,
            }),
        }
    }
}

struct Eval<'a> {
    schema: &'a CompiledSchema,
    meter: &'a mut StepMeter,
}

fn steps_for(bytes: usize) -> u64 {
    (bytes as u64).div_ceil(64).max(1)
}

/// The charge for looking up one member name (amendment 0007).
fn name_steps(name: &str) -> u64 {
    steps_for(name.len())
}

/// An instance location, built as a chain and written out only for a
/// failure, so a successful application costs no path work.
#[derive(Clone, Copy)]
enum Path<'a> {
    Root,
    Name(&'a str, &'a Path<'a>),
    Index(usize, &'a Path<'a>),
}

impl Path<'_> {
    fn render(&self) -> String {
        let mut segs = Vec::new();
        let mut p = self;
        loop {
            match p {
                Path::Root => break,
                Path::Name(n, parent) => {
                    segs.push(n.replace('~', "~0").replace('/', "~1"));
                    p = parent;
                }
                Path::Index(i, parent) => {
                    segs.push(i.to_string());
                    p = parent;
                }
            }
        }
        segs.iter()
            .rev()
            .fold(String::new(), |acc, s| acc + "/" + s)
    }
}

fn fail(path: &Path<'_>, kw: &'static str) -> Option<Failure> {
    Some((path.render(), kw))
}

/// Keeps the first failure.
fn first(acc: &mut Option<Failure>, next: Option<Failure>) {
    if acc.is_none() {
        *acc = next;
    }
}

/// JSON equality by value (`1.0 == 1`).
pub(crate) fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => num(x) == num(y),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| json_eq(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| json_eq(v, w)))
        }
        _ => a == b,
    }
}

fn num(n: &Number) -> f64 {
    n.as_f64().expect("profile numbers are finite")
}

fn is_integer(n: &Number) -> bool {
    n.is_i64() || n.is_u64() || num(n).fract() == 0.0
}

fn type_matches(name: &str, v: &Value) -> bool {
    match name {
        "null" => v.is_null(),
        "boolean" => v.is_boolean(),
        "object" => v.is_object(),
        "array" => v.is_array(),
        "number" => v.is_number(),
        "string" => v.is_string(),
        "integer" => v.as_number().is_some_and(is_integer),
        _ => false,
    }
}

fn static_name(kw: &str) -> &'static str {
    keywords::KEYWORDS
        .iter()
        .find(|(n, _, _)| *n == kw)
        .map_or("unknown", |(n, _, _)| n)
}

impl Eval<'_> {
    fn regex(&self, loc: &Loc, pattern: &str) -> &regex::bytes::Regex {
        self.schema
            .inner
            .regexes
            .get(&(loc.clone(), pattern.to_owned()))
            .expect("compiled at registration")
    }

    /// Applies the schema at `loc` (value `schema`) to `inst`.
    fn apply(&mut self, loc: &Loc, schema: &Value, inst: &Value, path: &Path<'_>) -> Outcome {
        // Cycles that consume no input are rejected at registration, but an
        // acyclic `$ref` chain repeated at every instance level can still nest
        // applications as deep as the meter allows (about one per step). Grow
        // the stack on the heap instead of overflowing it.
        stacker::maybe_grow(RED_ZONE, STACK_SEGMENT, || {
            self.apply_here(loc, schema, inst, path)
        })
    }

    fn apply_here(&mut self, loc: &Loc, schema: &Value, inst: &Value, path: &Path<'_>) -> Outcome {
        let obj = match schema {
            Value::Bool(true) => return Ok(None),
            Value::Bool(false) => return Ok(fail(path, "false")),
            Value::Object(obj) => obj,
            _ => unreachable!("checked: schema positions hold schemas"),
        };
        // The (pattern, name) pairs are matched and charged once, before any
        // keyword runs: `additionalProperties` sorts first and needs them too.
        let matches = match (inst, obj.get("patternProperties")) {
            (Value::Object(m), Some(Value::Object(pp))) => Some(self.pattern_matches(loc, pp, m)?),
            _ => None,
        };
        let mut result = None;
        for (kw, value) in obj {
            if keywords::costs_step(kw) {
                self.meter.charge(1)?;
            }
            let r = self.keyword(loc, obj, kw, value, inst, path, matches.as_deref())?;
            first(&mut result, r);
        }
        Ok(result)
    }

    /// `[pattern][name]`: whether each pattern matches each member name,
    /// charging each pair its `pattern` cost.
    fn pattern_matches(
        &mut self,
        loc: &Loc,
        patterns: &Map<String, Value>,
        m: &Map<String, Value>,
    ) -> Result<Vec<Vec<bool>>, ValidationError> {
        let mut out = Vec::with_capacity(patterns.len());
        for pattern in patterns.keys() {
            let mut row = Vec::with_capacity(m.len());
            for name in m.keys() {
                self.meter.charge(steps_for(name.len()))?;
                row.push(self.regex(loc, pattern).is_match(name.as_bytes()));
            }
            out.push(row);
        }
        Ok(out)
    }

    fn sub(
        &mut self,
        loc: &Loc,
        tokens: &[&str],
        value: &Value,
        inst: &Value,
        path: &Path<'_>,
    ) -> Outcome {
        if let Some(c) = constant(value) {
            return Ok(if c { None } else { fail(path, "false") });
        }
        let mut child = loc.clone();
        child.pointer.extend(tokens.iter().map(|t| (*t).to_owned()));
        self.apply(&child, value, inst, path)
    }

    #[allow(clippy::too_many_lines, clippy::too_many_arguments)]
    fn keyword(
        &mut self,
        loc: &Loc,
        obj: &Map<String, Value>,
        kw: &str,
        value: &Value,
        inst: &Value,
        path: &Path<'_>,
        matches: Option<&[Vec<bool>]>,
    ) -> Outcome {
        let name = static_name(kw);
        let bad = |ok: bool| if ok { None } else { fail(path, name) };
        Ok(match kw {
            "$ref" => {
                let target = self
                    .schema
                    .inner
                    .refs
                    .get(loc)
                    .expect("resolved at registration")
                    .clone();
                let schema = self.schema.inner.map.get(&target).expect("checked target");
                self.apply(&target, schema, inst, path)?
            }
            "type" => bad(match value {
                Value::String(t) => type_matches(t, inst),
                Value::Array(ts) => ts
                    .iter()
                    .any(|t| type_matches(t.as_str().unwrap_or(""), inst)),
                _ => true,
            }),
            "enum" => {
                let i = bkbus_json::serialized_len(inst);
                let mut found = false;
                for member in value.as_array().expect("checked shape") {
                    self.meter
                        .charge(steps_for(bkbus_json::serialized_len(member).max(i)))?;
                    found |= json_eq(member, inst);
                }
                bad(found)
            }
            "const" => {
                self.meter.charge(steps_for(
                    bkbus_json::serialized_len(value).max(bkbus_json::serialized_len(inst)),
                ))?;
                bad(json_eq(value, inst))
            }
            "multipleOf" => match (inst, value) {
                (Value::Number(x), Value::Number(m)) => bad(decimal::multiple_of(x, m)),
                _ => None,
            },
            "maximum" | "exclusiveMaximum" | "minimum" | "exclusiveMinimum" => {
                match (inst, value) {
                    (Value::Number(x), Value::Number(b)) => {
                        let (x, b) = (num(x), num(b));
                        bad(match kw {
                            "maximum" => x <= b,
                            "exclusiveMaximum" => x < b,
                            "minimum" => x >= b,
                            _ => x > b,
                        })
                    }
                    _ => None,
                }
            }
            "maxLength" | "minLength" => match inst {
                Value::String(s) => {
                    self.meter.charge(steps_for(s.len()))?;
                    let n = s.chars().count() as u64;
                    let b = keywords::non_neg_int(value).expect("checked shape");
                    bad(if kw == "maxLength" { n <= b } else { n >= b })
                }
                _ => None,
            },
            "pattern" => match inst {
                Value::String(s) => {
                    self.meter.charge(steps_for(s.len()))?;
                    let p = value.as_str().expect("checked shape");
                    bad(self.regex(loc, p).is_match(s.as_bytes()))
                }
                _ => None,
            },
            "maxItems" | "minItems" => match inst {
                Value::Array(a) => {
                    let b = keywords::non_neg_int(value).expect("checked shape");
                    let n = a.len() as u64;
                    bad(if kw == "maxItems" { n <= b } else { n >= b })
                }
                _ => None,
            },
            "uniqueItems" => match (inst, value) {
                (Value::Array(a), Value::Bool(true)) => {
                    let n = a.len() as u64;
                    // The charge is the spec's, one step per pair. The work is
                    // linear in the array's bytes: equal by value is equal in
                    // canonical form for profile values (`1.0` and `1` both
                    // serialize as `1`).
                    let b = bkbus_json::serialized_len(inst);
                    self.meter
                        .charge((n * n.saturating_sub(1) / 2).saturating_add(steps_for(b)))?;
                    let mut seen = std::collections::HashSet::with_capacity(a.len());
                    bad(a.iter().all(|x| seen.insert(bkbus_json::canonical(x))))
                }
                _ => None,
            },
            "contains" => match inst {
                Value::Array(a) => {
                    let mut matched = 0u64;
                    match constant(value) {
                        Some(true) => matched = a.len() as u64,
                        Some(false) => {}
                        None => {
                            for (i, item) in a.iter().enumerate() {
                                if self
                                    .sub(loc, &["contains"], value, item, &Path::Index(i, path))?
                                    .is_none()
                                {
                                    matched += 1;
                                }
                            }
                        }
                    }
                    let min = obj
                        .get("minContains")
                        .and_then(keywords::non_neg_int)
                        .unwrap_or(1);
                    let max = obj.get("maxContains").and_then(keywords::non_neg_int);
                    bad(matched >= min && max.is_none_or(|m| matched <= m))
                }
                _ => None,
            },
            // Judged by `contains`; alone they cost their step only.
            "minContains" | "maxContains" => None,
            "maxProperties" | "minProperties" => match inst {
                Value::Object(m) => {
                    let b = keywords::non_neg_int(value).expect("checked shape");
                    let n = m.len() as u64;
                    bad(if kw == "maxProperties" {
                        n <= b
                    } else {
                        n >= b
                    })
                }
                _ => None,
            },
            "required" => match inst {
                Value::Object(m) => {
                    let names = value.as_array().expect("checked shape");
                    self.meter.charge(
                        names
                            .iter()
                            .map(|k| name_steps(k.as_str().unwrap_or("")))
                            .sum(),
                    )?;
                    bad(names
                        .iter()
                        .all(|k| m.contains_key(k.as_str().unwrap_or(""))))
                }
                _ => None,
            },
            "dependentRequired" => match inst {
                Value::Object(m) => {
                    let entries = value.as_object().expect("checked shape");
                    self.meter.charge(
                        entries
                            .iter()
                            .map(|(k, deps)| {
                                name_steps(k)
                                    + deps
                                        .as_array()
                                        .expect("checked shape")
                                        .iter()
                                        .map(|d| name_steps(d.as_str().unwrap_or("")))
                                        .sum::<u64>()
                            })
                            .sum(),
                    )?;
                    bad(value
                        .as_object()
                        .expect("checked shape")
                        .iter()
                        .all(|(k, deps)| {
                            !m.contains_key(k)
                                || deps
                                    .as_array()
                                    .expect("checked shape")
                                    .iter()
                                    .all(|d| m.contains_key(d.as_str().unwrap_or("")))
                        }))
                }
                _ => None,
            },
            "properties" => match inst {
                Value::Object(m) => {
                    let entries = value.as_object().expect("checked shape");
                    self.meter
                        .charge(entries.keys().map(|k| name_steps(k)).sum())?;
                    let mut r = None;
                    for (name, sub) in entries {
                        if let Some(member) = m.get(name) {
                            first(
                                &mut r,
                                self.sub(
                                    loc,
                                    &["properties", name],
                                    sub,
                                    member,
                                    &Path::Name(name, path),
                                )?,
                            );
                        }
                    }
                    r
                }
                _ => None,
            },
            "patternProperties" => match inst {
                Value::Object(m) => {
                    let matches = matches.expect("computed for an object instance");
                    let mut r = None;
                    for ((pattern, sub), row) in value
                        .as_object()
                        .expect("checked shape")
                        .iter()
                        .zip(matches)
                    {
                        for ((name, member), hit) in m.iter().zip(row) {
                            if *hit {
                                let p = Path::Name(name, path);
                                first(
                                    &mut r,
                                    self.sub(
                                        loc,
                                        &["patternProperties", pattern],
                                        sub,
                                        member,
                                        &p,
                                    )?,
                                );
                            }
                        }
                    }
                    r
                }
                _ => None,
            },
            "additionalProperties" => match inst {
                Value::Object(m) => {
                    self.meter.charge(m.keys().map(|k| name_steps(k)).sum())?;
                    let named = obj.get("properties").and_then(Value::as_object);
                    let c = constant(value);
                    if c == Some(true) {
                        return Ok(None);
                    }
                    let mut r = None;
                    for (j, (name, member)) in m.iter().enumerate() {
                        let covered = named.is_some_and(|n| n.contains_key(name))
                            || matches.is_some_and(|rows| rows.iter().any(|row| row[j]));
                        if !covered {
                            if c == Some(false) {
                                return Ok(fail(&Path::Name(name, path), "false"));
                            }
                            let p = Path::Name(name, path);
                            first(
                                &mut r,
                                self.sub(loc, &["additionalProperties"], value, member, &p)?,
                            );
                        }
                    }
                    r
                }
                _ => None,
            },
            "propertyNames" => match inst {
                Value::Object(m) => {
                    self.meter.charge(m.keys().map(|k| name_steps(k)).sum())?;
                    match (constant(value), m.keys().next()) {
                        (Some(true), _) | (_, None) => return Ok(None),
                        (Some(false), Some(name)) => {
                            return Ok(fail(&Path::Name(name, path), "false"));
                        }
                        (None, _) => {}
                    }
                    let mut r = None;
                    for name in m.keys() {
                        let n = Value::String(name.clone());
                        first(
                            &mut r,
                            self.sub(loc, &["propertyNames"], value, &n, &Path::Name(name, path))?,
                        );
                    }
                    r
                }
                _ => None,
            },
            "prefixItems" => match inst {
                Value::Array(a) => {
                    let mut r = None;
                    for (i, (sub, item)) in value
                        .as_array()
                        .expect("checked shape")
                        .iter()
                        .zip(a)
                        .enumerate()
                    {
                        let t = i.to_string();
                        first(
                            &mut r,
                            self.sub(loc, &["prefixItems", &t], sub, item, &Path::Index(i, path))?,
                        );
                    }
                    r
                }
                _ => None,
            },
            "items" => match inst {
                Value::Array(a) => {
                    let skip = obj
                        .get("prefixItems")
                        .and_then(Value::as_array)
                        .map_or(0, Vec::len);
                    match constant(value) {
                        Some(true) => return Ok(None),
                        Some(false) => {
                            return Ok((a.len() > skip)
                                .then(|| fail(&Path::Index(skip, path), "false"))
                                .flatten());
                        }
                        None => {}
                    }
                    let mut r = None;
                    for (i, item) in a.iter().enumerate().skip(skip) {
                        first(
                            &mut r,
                            self.sub(loc, &["items"], value, item, &Path::Index(i, path))?,
                        );
                    }
                    r
                }
                _ => None,
            },
            "allOf" | "anyOf" | "oneOf" => {
                let mut valid = 0usize;
                let mut first_fail = None;
                let branches = value.as_array().expect("checked shape");
                self.meter.charge(branches.len() as u64)?;
                for (i, sub) in branches.iter().enumerate() {
                    // A constant branch is judged without building its location.
                    let r = match constant(sub) {
                        Some(true) => None,
                        Some(false) => fail(path, "false"),
                        None => self.sub(loc, &[kw, &i.to_string()], sub, inst, path)?,
                    };
                    match r {
                        None => valid += 1,
                        f => first(&mut first_fail, f),
                    }
                }
                match kw {
                    "allOf" => first_fail,
                    "anyOf" => bad(valid > 0),
                    _ => bad(valid == 1),
                }
            }
            "not" => bad(self.sub(loc, &["not"], value, inst, path)?.is_some()),
            "if" => {
                let cond = self.sub(loc, &["if"], value, inst, path)?.is_none();
                let branch = if cond { "then" } else { "else" };
                match obj.get(branch) {
                    Some(sub) => self.sub(loc, &[branch], sub, inst, path)?,
                    None => None,
                }
            }
            // Applied by `if`; without one they cost their step only.
            "then" | "else" => None,
            "dependentSchemas" => match inst {
                Value::Object(m) => {
                    let entries = value.as_object().expect("checked shape");
                    self.meter
                        .charge(entries.keys().map(|k| name_steps(k)).sum())?;
                    let mut r = None;
                    for (name, sub) in entries {
                        if m.contains_key(name) {
                            first(
                                &mut r,
                                self.sub(loc, &["dependentSchemas", name], sub, inst, path)?,
                            );
                        }
                    }
                    r
                }
                _ => None,
            },
            // `$defs`, `$schema`, `$comment` and the annotations.
            _ => None,
        })
    }
}

/// The outcome of a subschema that charges nothing and depends on nothing:
/// a boolean schema, or an object holding only free keywords (the
/// annotations, `$defs`, `$schema`, `$comment`). Loops over instance members
/// use it to skip work the meter would not see.
fn constant(schema: &Value) -> Option<bool> {
    match schema {
        Value::Bool(b) => Some(*b),
        Value::Object(o) => o.keys().all(|k| !keywords::costs_step(k)).then_some(true),
        _ => None,
    }
}
