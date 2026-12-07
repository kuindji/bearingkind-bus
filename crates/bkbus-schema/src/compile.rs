//! `compile`: the registration checks, root-alias resolution and the
//! topic-root rule, giving a shareable `CompiledSchema`.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;

use crate::SchemaError;
use crate::check;
use crate::program::{self, Node, NodeId, Program};
use crate::resource::ResourceMap;
use crate::uri::{Loc, key, parse_insert_uri, resolve_ref};

/// What a schema is for: `Payload` roots follow the topic-root rule of §6.4;
/// `Result` and `WakeEntry` roots are exempt (amendment 0004, decision 7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootKind {
    Payload,
    Result,
    WakeEntry,
}

/// A checked schema. Cheap to clone and share.
#[derive(Clone, Debug)]
pub struct CompiledSchema {
    pub(crate) inner: Arc<Inner>,
    /// The resolved root: root aliases followed (decision 8). For a view,
    /// the topic's resolved root.
    pub(crate) root: Loc,
    /// The resolved root's node.
    pub(crate) root_id: NodeId,
    /// A view (Task 5); `None` for a schema.
    pub(crate) view: Option<Arc<View>>,
}

/// A view's derived schema value, and its root node, whose `properties`
/// point at the topic's own nodes.
#[derive(Debug)]
pub(crate) struct View {
    pub(crate) value: Value,
    pub(crate) node: Node,
}

#[derive(Debug)]
pub(crate) struct Inner {
    /// The checked resources, whole.
    pub(crate) map: ResourceMap,
    /// Each `$ref`'s target, by the schema position that holds it.
    pub(crate) refs: HashMap<Loc, Loc>,
    /// What validation runs on.
    pub(crate) program: Program,
    /// Each schema position's node.
    pub(crate) ids: HashMap<Loc, NodeId>,
}

const ROOT_KEYWORDS: &[&str] = &[
    "type",
    "properties",
    "required",
    "additionalProperties",
    "$defs",
    "$schema",
    "title",
    "description",
];

/// Checks the schema at `root_uri` (`bundle:/` + raw path) and everything it
/// references, resolves a root alias, and applies the topic-root rule for
/// `Payload`.
pub fn compile(
    map: &ResourceMap,
    root_uri: &str,
    kind: RootKind,
) -> Result<CompiledSchema, SchemaError> {
    let path = parse_insert_uri(root_uri)?;
    if map.resource(&path).is_none() {
        return Err(SchemaError::UnresolvedRef {
            reference: root_uri.to_owned(),
            path,
        });
    }
    let checked = check::check(map, &path)?;
    let root = resolve_aliases(&checked.map, Loc::root(&path))?;
    if kind == RootKind::Payload {
        topic_root_rule(&root, checked.map.get(&root).expect("checked"))?;
    }
    let (program, ids) = program::build(&checked.map, &checked.refs, checked.regexes);
    let root_id = *ids.get(&root).expect("the root is a checked position");
    Ok(CompiledSchema {
        inner: Arc::new(Inner {
            map: checked.map,
            refs: checked.refs,
            program,
            ids,
        }),
        root,
        root_id,
        view: None,
    })
}

/// Follows a root that is exactly `{"$ref": …}`, repeatedly. The cycle check
/// already rejected alias loops.
fn resolve_aliases(map: &ResourceMap, mut loc: Loc) -> Result<Loc, SchemaError> {
    while let Some(Value::Object(obj)) = map.get(&loc) {
        match (obj.len(), obj.get("$ref")) {
            (1, Some(Value::String(r))) => loc = resolve_ref(&Loc::root(&loc.path), r)?,
            _ => break,
        }
    }
    Ok(loc)
}

fn topic_root_rule(root: &Loc, value: &Value) -> Result<(), SchemaError> {
    let bad = |reason: &str| {
        Err(SchemaError::BadRoot {
            uri: key(root),
            reason: reason.to_owned(),
        })
    };
    let Value::Object(obj) = value else {
        return bad("the topic root must be an object schema");
    };
    if let Some(k) = obj.keys().find(|k| !ROOT_KEYWORDS.contains(&k.as_str())) {
        return bad(&format!("keyword {k} is not allowed at the topic root"));
    }
    if obj.get("type").and_then(Value::as_str) != Some("object") {
        return bad("the topic root must have type \"object\"");
    }
    if obj.get("additionalProperties") != Some(&Value::Bool(false)) {
        return bad("the topic root must have additionalProperties: false");
    }
    let Some(Value::Object(props)) = obj.get("properties") else {
        return bad("the topic root must declare properties");
    };
    for (name, field) in props {
        if !field.get("description").is_some_and(Value::is_string) {
            return bad(&format!("field {name} has no description"));
        }
    }
    Ok(())
}

impl CompiledSchema {
    /// The value validation starts from: the view's, or the resolved root's.
    pub(crate) fn root_value(&self) -> &Value {
        match &self.view {
            Some(v) => &v.value,
            None => self.topic_root_value(),
        }
    }

    /// The resolved root's own value (for a view, the topic's).
    pub(crate) fn topic_root_value(&self) -> &Value {
        self.inner.map.get(&self.root).expect("the root is checked")
    }

    /// The top-level `properties` names of the resolved root, sorted.
    pub fn field_names(&self) -> Vec<String> {
        match self.root_value().get("properties") {
            Some(Value::Object(m)) => m.keys().cloned().collect(),
            _ => Vec::new(),
        }
    }

    /// The resolved root's `required`, in declared order.
    pub fn required(&self) -> Vec<String> {
        match self.root_value().get("required") {
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The value validation starts from: the resolved root's (after root
    /// aliases), or for a view the derived view schema. 03 reads it for the
    /// §8.3 strategy compatibility rule (a type array or a root combinator).
    pub fn resolved_root(&self) -> &Value {
        self.root_value()
    }

    /// The resolved root's `type`, when it is one name (§8.3 strategy checks).
    pub fn root_type(&self) -> Option<&str> {
        self.root_value().get("type").and_then(Value::as_str)
    }
}
