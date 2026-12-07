//! The keyword table of amendment 0004 (decision 4) and the schema
//! positions every part of the crate walks: the checker, the validator and
//! the hasher use this one table.

use serde_json::Value;

/// What a keyword's value must look like (the 2020-12 meta-schema).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// A schema: object or boolean.
    Schema,
    /// A non-empty array of schemas.
    SchemaArray,
    /// An object whose member values are schemas.
    SchemaMap,
    String,
    /// One type name or a non-empty array of distinct ones.
    Type,
    Array,
    Any,
    Number,
    PositiveNumber,
    /// A non-negative integer (`1.0` counts, Appendix B).
    NonNegInt,
    Bool,
    /// An array of distinct strings.
    StringSet,
    /// An object of arrays of distinct strings.
    StringSetMap,
}

impl Shape {
    pub(crate) fn expected(self) -> &'static str {
        match self {
            Shape::Schema => "a schema (object or boolean)",
            Shape::SchemaArray => "a non-empty array of schemas",
            Shape::SchemaMap => "an object of schemas",
            Shape::String => "a string",
            Shape::Type => "a type name or a non-empty array of distinct type names",
            Shape::Array => "an array",
            Shape::Any => "any value",
            Shape::Number => "a number",
            Shape::PositiveNumber => "a number greater than 0",
            Shape::NonNegInt => "a non-negative integer",
            Shape::Bool => "a boolean",
            Shape::StringSet => "an array of distinct strings",
            Shape::StringSetMap => "an object of arrays of distinct strings",
        }
    }
}

/// Keywords whose cost is nothing (decision 10): `$defs`, `$schema`,
/// `$comment` and the annotations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    Core,
    Applicator,
    Validation,
    Annotation,
}

/// Every allowed keyword with its class and shape.
pub(crate) const KEYWORDS: &[(&str, Class, Shape)] = &[
    ("$schema", Class::Core, Shape::String),
    ("$ref", Class::Core, Shape::String),
    ("$defs", Class::Core, Shape::SchemaMap),
    ("$comment", Class::Core, Shape::String),
    ("allOf", Class::Applicator, Shape::SchemaArray),
    ("anyOf", Class::Applicator, Shape::SchemaArray),
    ("oneOf", Class::Applicator, Shape::SchemaArray),
    ("not", Class::Applicator, Shape::Schema),
    ("if", Class::Applicator, Shape::Schema),
    ("then", Class::Applicator, Shape::Schema),
    ("else", Class::Applicator, Shape::Schema),
    ("dependentSchemas", Class::Applicator, Shape::SchemaMap),
    ("prefixItems", Class::Applicator, Shape::SchemaArray),
    ("items", Class::Applicator, Shape::Schema),
    ("contains", Class::Applicator, Shape::Schema),
    ("properties", Class::Applicator, Shape::SchemaMap),
    ("patternProperties", Class::Applicator, Shape::SchemaMap),
    ("additionalProperties", Class::Applicator, Shape::Schema),
    ("propertyNames", Class::Applicator, Shape::Schema),
    ("type", Class::Validation, Shape::Type),
    ("enum", Class::Validation, Shape::Array),
    ("const", Class::Validation, Shape::Any),
    ("multipleOf", Class::Validation, Shape::PositiveNumber),
    ("maximum", Class::Validation, Shape::Number),
    ("exclusiveMaximum", Class::Validation, Shape::Number),
    ("minimum", Class::Validation, Shape::Number),
    ("exclusiveMinimum", Class::Validation, Shape::Number),
    ("maxLength", Class::Validation, Shape::NonNegInt),
    ("minLength", Class::Validation, Shape::NonNegInt),
    ("pattern", Class::Validation, Shape::String),
    ("maxItems", Class::Validation, Shape::NonNegInt),
    ("minItems", Class::Validation, Shape::NonNegInt),
    ("uniqueItems", Class::Validation, Shape::Bool),
    ("maxContains", Class::Validation, Shape::NonNegInt),
    ("minContains", Class::Validation, Shape::NonNegInt),
    ("maxProperties", Class::Validation, Shape::NonNegInt),
    ("minProperties", Class::Validation, Shape::NonNegInt),
    ("required", Class::Validation, Shape::StringSet),
    ("dependentRequired", Class::Validation, Shape::StringSetMap),
    ("title", Class::Annotation, Shape::String),
    ("description", Class::Annotation, Shape::String),
    ("default", Class::Annotation, Shape::Any),
    ("examples", Class::Annotation, Shape::Array),
    ("deprecated", Class::Annotation, Shape::Bool),
    ("readOnly", Class::Annotation, Shape::Bool),
    ("writeOnly", Class::Annotation, Shape::Bool),
    ("format", Class::Annotation, Shape::String),
    ("contentEncoding", Class::Annotation, Shape::String),
    ("contentMediaType", Class::Annotation, Shape::String),
];

/// Keywords v1 rejects as unsupported (anything else unknown is `UnknownKeyword`).
pub(crate) const UNSUPPORTED: &[&str] = &[
    "$id",
    "$anchor",
    "$dynamicRef",
    "$dynamicAnchor",
    "$vocabulary",
    "unevaluatedProperties",
    "unevaluatedItems",
    "contentSchema",
];

/// The only `$schema` value allowed, and only at a resource root.
pub(crate) const SCHEMA_URI: &str = "https://json-schema.org/draft/2020-12/schema";

pub(crate) const TYPE_NAMES: &[&str] = &[
    "null", "boolean", "object", "array", "number", "string", "integer",
];

pub(crate) fn lookup(name: &str) -> Option<(Class, Shape)> {
    KEYWORDS
        .iter()
        .find(|(n, _, _)| *n == name)
        .map(|(_, c, s)| (*c, *s))
}

/// Whether a keyword costs a step when its schema object is applied.
#[allow(dead_code)] // used by validate (Task 3)
pub(crate) fn costs_step(name: &str) -> bool {
    !matches!(name, "$defs" | "$schema" | "$comment")
        && lookup(name).is_some_and(|(class, _)| class != Class::Annotation)
}

/// The keywords whose value holds schema positions, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Holds {
    One,
    Each,
    Members,
}

pub(crate) fn holds(name: &str) -> Option<Holds> {
    match name {
        "items"
        | "contains"
        | "additionalProperties"
        | "propertyNames"
        | "not"
        | "if"
        | "then"
        | "else" => Some(Holds::One),
        "allOf" | "anyOf" | "oneOf" | "prefixItems" => Some(Holds::Each),
        "$defs" | "properties" | "patternProperties" | "dependentSchemas" => Some(Holds::Members),
        _ => None,
    }
}

/// The schema positions directly inside the schema object `obj`, as
/// (pointer tokens relative to `obj`, value, keyword). Values whose shape is
/// wrong are skipped; the checker reports them.
pub(crate) fn child_positions(
    obj: &serde_json::Map<String, Value>,
) -> Vec<(Vec<String>, &Value, &'static str)> {
    let mut out = Vec::new();
    for (name, _, _) in KEYWORDS {
        let Some(v) = obj.get(*name) else { continue };
        match holds(name) {
            Some(Holds::One) => out.push((vec![(*name).to_owned()], v, *name)),
            Some(Holds::Each) => {
                if let Value::Array(a) = v {
                    for (i, s) in a.iter().enumerate() {
                        out.push((vec![(*name).to_owned(), i.to_string()], s, *name));
                    }
                }
            }
            Some(Holds::Members) => {
                if let Value::Object(m) = v {
                    for (k, s) in m {
                        out.push((vec![(*name).to_owned(), k.clone()], s, *name));
                    }
                }
            }
            None => {}
        }
    }
    out
}

/// Whether `v` is a non-negative integer value (`1.0` counts).
pub(crate) fn non_neg_int(v: &Value) -> Option<u64> {
    let n = v.as_number()?;
    if let Some(u) = n.as_u64() {
        return Some(u);
    }
    let f = n.as_f64()?;
    (f >= 0.0 && f.fract() == 0.0 && f <= 9_007_199_254_740_991.0).then_some(f as u64)
}
