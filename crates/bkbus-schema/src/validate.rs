//! The metered validator of §11.5 step 9 (§6.4 as amended by 0004).
//!
//! The cost is that of the full evaluation §6.4 defines, whatever the order:
//! every listed application is made, even where the result is already known,
//! so the evaluator never short-circuits a branch. It stops early only with
//! `StepLimit`. Validation starts at the resolved root, so a root alias
//! costs nothing.
//!
//! It runs on the compiled `Program`. Only the first failure in evaluation
//! order is reported, so its path is rendered once; everything evaluated
//! after it, and every child whose failure its parent discards (`contains`,
//! `anyOf`, `oneOf`, `not`, the `if` condition), runs quietly, without paths.

use serde_json::{Map, Number, Value};

use crate::compile::CompiledSchema;
use crate::decimal;
use crate::program::{
    Cmp, Comb, Kw, Measure, Node, NodeId, ObjNode, Program, RegexId, name_steps, steps_for,
};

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

/// `Ok(true)` valid, `Ok(false)` invalid, `Err(StepLimit)`.
type Valid = Result<bool, ValidationError>;

impl CompiledSchema {
    /// Validates `instance` at §11.5 step 9.
    ///
    /// **Precondition:** `instance` came from `bkbus_json::parse`/`parse_bytes`
    /// or passed `bkbus_json::check_value`. The validator does not check the
    /// JSON profile.
    pub fn validate(&self, instance: &Value, meter: &mut StepMeter) -> Result<(), ValidationError> {
        // The depth walk is not metered: it reads the instance once per call,
        // in work linear in its size, like the decoding before it.
        if bkbus_json::depth(instance) > MAX_INSTANCE_DEPTH {
            return Err(ValidationError::TooDeep);
        }
        let mut ev = Eval {
            program: &self.inner.program,
            meter,
            failure: None,
        };
        let valid = match &self.view {
            Some(v) => ev.node(&v.node, instance, &Path::Root, true)?,
            None => ev.sub(self.root_id, instance, &Path::Root, true)?,
        };
        if valid {
            return Ok(());
        }
        let (instance_path, keyword) = ev.failure.expect("a loud failure is recorded");
        Err(ValidationError::Invalid {
            instance_path,
            keyword,
        })
    }
}

struct Eval<'a> {
    program: &'a Program,
    meter: &'a mut StepMeter,
    /// The first failure in evaluation order, rendered.
    failure: Option<(String, &'static str)>,
}

/// An instance location, built as a chain and written out only for the
/// reported failure.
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

/// The instance's `keywords::TYPE_NAMES` bits (an integer is a number too).
fn type_bits(v: &Value) -> u8 {
    match v {
        Value::Null => 1,
        Value::Bool(_) => 1 << 1,
        Value::Object(_) => 1 << 2,
        Value::Array(_) => 1 << 3,
        Value::Number(n) => (1 << 4) | if is_integer(n) { 1 << 6 } else { 0 },
        Value::String(_) => 1 << 5,
    }
}

/// `[pattern][name]` matches of one application, row by row.
struct Matches {
    patterns: usize,
    names: usize,
    hits: Vec<bool>,
}

impl Matches {
    fn row(&self, p: usize) -> &[bool] {
        &self.hits[p * self.names..(p + 1) * self.names]
    }

    /// Whether any pattern matches the name at `j`.
    fn any(&self, j: usize) -> bool {
        (0..self.patterns).any(|p| self.row(p)[j])
    }
}

impl<'a> Eval<'a> {
    /// Records the failure when it is reported and is the first; quiet
    /// evaluation and later failures render nothing. Returns `false`.
    fn fail(&mut self, path: &Path<'_>, kw: &'static str, loud: bool) -> bool {
        if loud && self.failure.is_none() {
            self.failure = Some((path.render(), kw));
        }
        false
    }

    fn check(&mut self, ok: bool, path: &Path<'_>, kw: &'static str, loud: bool) -> bool {
        ok || self.fail(path, kw, loud)
    }

    /// Applies the node `id` to `inst`.
    fn sub(&mut self, id: NodeId, inst: &Value, path: &Path<'_>, loud: bool) -> Valid {
        let program = self.program;
        self.node(&program.nodes[id as usize], inst, path, loud)
    }

    fn node(&mut self, node: &Node, inst: &Value, path: &Path<'_>, loud: bool) -> Valid {
        match node {
            Node::Const(true) => Ok(true),
            Node::Const(false) => Ok(self.fail(path, "false", loud)),
            // Cycles that consume no input are rejected at registration, but
            // an acyclic `$ref` chain repeated at every instance level can
            // still nest applications as deep as the meter allows (about one
            // per step). Grow the stack on the heap instead of overflowing it.
            Node::Obj(o) => {
                stacker::maybe_grow(RED_ZONE, STACK_SEGMENT, || self.obj(o, inst, path, loud))
            }
        }
    }

    fn obj(&mut self, o: &ObjNode, inst: &Value, path: &Path<'_>, loud: bool) -> Valid {
        let matches = match inst {
            Value::Object(m) if !o.patterns.is_empty() && !m.is_empty() => {
                Some(self.pattern_matches(&o.patterns, m)?)
            }
            _ => None,
        };
        let mut valid = true;
        for kw in &o.kws {
            self.meter.charge(1)?;
            valid &= self.keyword(kw, inst, path, loud, matches.as_ref())?;
        }
        Ok(valid)
    }

    /// Whether each pattern matches each member name, charging each pair its
    /// `pattern` cost. Only for an object with members. The buffer grows with
    /// the pairs paid for, never ahead of the meter.
    fn pattern_matches(
        &mut self,
        patterns: &[RegexId],
        m: &Map<String, Value>,
    ) -> Result<Matches, ValidationError> {
        let mut hits = Vec::new();
        for &p in patterns {
            let (re, factor) = &self.program.regexes[p as usize];
            for name in m.keys() {
                self.meter.charge(steps_for(name.len()) * factor)?;
                hits.push(re.is_match(name.as_bytes()));
            }
        }
        Ok(Matches {
            patterns: patterns.len(),
            names: m.len(),
            hits,
        })
    }

    #[allow(clippy::too_many_lines)]
    fn keyword(
        &mut self,
        kw: &Kw,
        inst: &Value,
        path: &Path<'_>,
        loud: bool,
        matches: Option<&Matches>,
    ) -> Valid {
        Ok(match (kw, inst) {
            (Kw::Ref(target), _) => self.sub(*target, inst, path, loud)?,
            (Kw::Type(bits), _) => self.check(bits & type_bits(inst) != 0, path, "type", loud),
            (Kw::Enum(members), _) => {
                // An empty `enum` never sizes the instance.
                let mut found = false;
                if !members.is_empty() {
                    let i = bkbus_json::serialized_len(inst);
                    for (member, len) in members {
                        self.meter.charge(steps_for((*len).max(i)))?;
                        found |= json_eq(member, inst);
                    }
                }
                self.check(found, path, "enum", loud)
            }
            (Kw::Const(value, len), _) => {
                self.meter
                    .charge(steps_for((*len).max(bkbus_json::serialized_len(inst))))?;
                self.check(json_eq(value, inst), path, "const", loud)
            }
            (Kw::MultipleOf(m), Value::Number(x)) => {
                self.check(decimal::multiple_of(x, m), path, "multipleOf", loud)
            }
            (Kw::Bound { cmp, limit, name }, Value::Number(x)) => {
                let (x, b) = (num(x), *limit);
                let ok = match cmp {
                    Cmp::Max => x <= b,
                    Cmp::ExclusiveMax => x < b,
                    Cmp::Min => x >= b,
                    Cmp::ExclusiveMin => x > b,
                };
                self.check(ok, path, name, loud)
            }
            (
                Kw::Count {
                    of,
                    max,
                    bound,
                    name,
                },
                _,
            ) => {
                let n = match (of, inst) {
                    (Measure::Chars, Value::String(s)) => {
                        self.meter.charge(steps_for(s.len()))?;
                        s.chars().count() as u64
                    }
                    (Measure::Items, Value::Array(a)) => a.len() as u64,
                    (Measure::Members, Value::Object(m)) => m.len() as u64,
                    _ => return Ok(true),
                };
                self.check(
                    if *max { n <= *bound } else { n >= *bound },
                    path,
                    name,
                    loud,
                )
            }
            (Kw::Pattern(re), Value::String(s)) => {
                let (re, factor) = &self.program.regexes[*re as usize];
                self.meter.charge(steps_for(s.len()) * factor)?;
                let ok = re.is_match(s.as_bytes());
                self.check(ok, path, "pattern", loud)
            }
            (Kw::UniqueItems, Value::Array(a)) => {
                let n = a.len() as u64;
                // The charge is the spec's, one step per pair plus the bytes.
                // The work is linear in the array's bytes: the length sorts
                // nothing, and each item's equality key is written once with
                // members in the map's order (equal by value is equal key).
                let b = bkbus_json::serialized_len(inst);
                self.meter
                    .charge((n * n.saturating_sub(1) / 2).saturating_add(steps_for(b)))?;
                let mut seen = std::collections::HashSet::with_capacity(a.len());
                let ok = a.iter().all(|x| seen.insert(bkbus_json::equality_key(x)));
                self.check(ok, path, "uniqueItems", loud)
            }
            (Kw::Contains { sub, min, max }, Value::Array(a)) => {
                let matched = match self.program.constant(*sub) {
                    Some(true) => a.len() as u64,
                    Some(false) => 0,
                    None => {
                        let mut matched = 0u64;
                        for (i, item) in a.iter().enumerate() {
                            // The item's failure is discarded: quiet.
                            if self.sub(*sub, item, &Path::Index(i, path), false)? {
                                matched += 1;
                            }
                        }
                        matched
                    }
                };
                let ok = matched >= *min && max.is_none_or(|m| matched <= m);
                self.check(ok, path, "contains", loud)
            }
            (Kw::Required { names, steps }, Value::Object(m)) => {
                self.meter.charge(*steps)?;
                let ok = names.iter().all(|k| m.contains_key(k));
                self.check(ok, path, "required", loud)
            }
            (Kw::DependentRequired { entries, steps }, Value::Object(m)) => {
                self.meter.charge(*steps)?;
                let ok = entries
                    .iter()
                    .all(|(k, deps)| !m.contains_key(k) || deps.iter().all(|d| m.contains_key(d)));
                self.check(ok, path, "dependentRequired", loud)
            }
            (Kw::Properties { entries, steps }, Value::Object(m)) => {
                self.meter.charge(*steps)?;
                let mut valid = true;
                for (name, sub) in entries {
                    if let Some(member) = m.get(name) {
                        valid &= self.sub(*sub, member, &Path::Name(name, path), loud)?;
                    }
                }
                valid
            }
            (Kw::PatternProperties(subs), Value::Object(m)) => {
                // Nothing per pattern on an object with no members.
                let Some(matches) = matches else {
                    return Ok(true);
                };
                let mut valid = true;
                for (p, sub) in subs.iter().enumerate() {
                    for ((name, member), hit) in m.iter().zip(matches.row(p)) {
                        if *hit {
                            valid &= self.sub(*sub, member, &Path::Name(name, path), loud)?;
                        }
                    }
                }
                valid
            }
            (Kw::AdditionalProperties { sub, named }, Value::Object(m)) => {
                self.meter.charge(m.keys().map(|k| name_steps(k)).sum())?;
                let c = self.program.constant(*sub);
                if c == Some(true) {
                    return Ok(true);
                }
                let mut valid = true;
                for (j, (name, member)) in m.iter().enumerate() {
                    let covered =
                        named.binary_search(name).is_ok() || matches.is_some_and(|mm| mm.any(j));
                    if !covered {
                        let p = Path::Name(name, path);
                        if c == Some(false) {
                            return Ok(self.fail(&p, "false", loud));
                        }
                        valid &= self.sub(*sub, member, &p, loud)?;
                    }
                }
                valid
            }
            (Kw::PropertyNames(sub), Value::Object(m)) => {
                self.meter.charge(m.keys().map(|k| name_steps(k)).sum())?;
                match (self.program.constant(*sub), m.keys().next()) {
                    (Some(true), _) | (_, None) => return Ok(true),
                    (Some(false), Some(name)) => {
                        return Ok(self.fail(&Path::Name(name, path), "false", loud));
                    }
                    (None, _) => {}
                }
                let mut valid = true;
                for name in m.keys() {
                    let n = Value::String(name.clone());
                    valid &= self.sub(*sub, &n, &Path::Name(name, path), loud)?;
                }
                valid
            }
            (
                Kw::PrefixItems {
                    entries,
                    first_false,
                    len,
                },
                Value::Array(a),
            ) => {
                // Only the non-constant entries are visited; the first `false`
                // one fails in its place in evaluation order.
                // One step per entry applied (0007).
                let applied = a.len().min(*len);
                self.meter.charge(applied as u64)?;
                let mut pending_false = first_false.filter(|f| *f < applied);
                let mut valid = true;
                for &(i, sub) in entries.iter().take_while(|(i, _)| *i < applied) {
                    if let Some(f) = pending_false.filter(|f| *f < i) {
                        valid &= self.fail(&Path::Index(f, path), "false", loud);
                        pending_false = None;
                    }
                    valid &= self.sub(sub, &a[i], &Path::Index(i, path), loud)?;
                }
                if let Some(f) = pending_false {
                    valid &= self.fail(&Path::Index(f, path), "false", loud);
                }
                valid
            }
            (Kw::Items { sub, skip }, Value::Array(a)) => match self.program.constant(*sub) {
                Some(true) => true,
                Some(false) => {
                    a.len() <= *skip || self.fail(&Path::Index(*skip, path), "false", loud)
                }
                None => {
                    let mut valid = true;
                    for (i, item) in a.iter().enumerate().skip(*skip) {
                        valid &= self.sub(*sub, item, &Path::Index(i, path), loud)?;
                    }
                    valid
                }
            },
            (Kw::Combine { comb, branches }, _) => {
                self.meter.charge(branches.len() as u64)?;
                // `allOf` reports a branch's failure; `anyOf` and `oneOf`
                // discard them.
                let branch_loud = loud && *comb == Comb::All;
                let mut valid = 0usize;
                for &b in branches {
                    if self.sub(b, inst, path, branch_loud)? {
                        valid += 1;
                    }
                }
                match comb {
                    Comb::All => valid == branches.len(),
                    Comb::Any => self.check(valid > 0, path, "anyOf", loud),
                    Comb::One => self.check(valid == 1, path, "oneOf", loud),
                }
            }
            (Kw::Not(sub), _) => {
                let v = self.sub(*sub, inst, path, false)?;
                self.check(!v, path, "not", loud)
            }
            (Kw::If { cond, then, els }, _) => {
                let branch = if self.sub(*cond, inst, path, false)? {
                    then
                } else {
                    els
                };
                match branch {
                    Some(b) => self.sub(*b, inst, path, loud)?,
                    None => true,
                }
            }
            (Kw::DependentSchemas { entries, steps }, Value::Object(m)) => {
                self.meter.charge(*steps)?;
                let mut valid = true;
                for (name, sub) in entries {
                    if m.contains_key(name) {
                        valid &= self.sub(*sub, inst, path, loud)?;
                    }
                }
                valid
            }
            // `Step`, and keywords that do not apply to this instance type.
            _ => true,
        })
    }
}
