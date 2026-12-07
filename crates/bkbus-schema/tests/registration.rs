//! Registration checks (§6.4 as amended by 0004): one test per check, each
//! asserting the exact variant.

mod common;

use std::collections::BTreeMap;

use bkbus_schema::{CompiledSchema, ResourceMap, RootKind, SchemaError, compile};
use common::{bundle_uri_cases, bundle_uri_map, vector};
use serde_json::{Value, json};

/// Compiles `schema` alone at `bundle:/s.json` as a `Result` (no root rule).
fn one(schema: Value) -> Result<CompiledSchema, SchemaError> {
    with(
        &[("bundle:/s.json", schema)],
        "bundle:/s.json",
        RootKind::Result,
    )
}

fn with(
    resources: &[(&str, Value)],
    root: &str,
    kind: RootKind,
) -> Result<CompiledSchema, SchemaError> {
    let mut map = ResourceMap::new();
    for (uri, v) in resources {
        map.insert(uri, v.clone()).unwrap();
    }
    compile(&map, root, kind)
}

fn err(schema: Value) -> SchemaError {
    one(schema).expect_err("should be rejected")
}

fn payload(schema: Value) -> Result<CompiledSchema, SchemaError> {
    with(
        &[("bundle:/s.json", schema)],
        "bundle:/s.json",
        RootKind::Payload,
    )
}

fn topic(props: Value) -> Value {
    json!({"type": "object", "additionalProperties": false, "properties": props})
}

#[test]
fn fixture_inputs_consistent() {
    let resources = vector("bundle-uri/resources.json");
    assert_eq!(
        resources["resources"]["bundle:/.manifest/wake/task.update/schema"],
        vector("c1/task.update.json")
    );
    let payloads = vector("c1/payloads.json");
    let fields: Vec<&str> = payloads["summaryFields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap())
        .collect();
    for case in payloads["cases"].as_array().unwrap() {
        let p = case["payload"].as_object().unwrap();
        let restricted: serde_json::Map<String, Value> = p
            .iter()
            .filter(|(k, _)| fields.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        assert_eq!(
            case["summary"],
            Value::Object(restricted),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn too_large_65537() {
    // {"description":""} is 18 bytes, plus the string: 65 537 in all.
    let s = "x".repeat(65_537 - 18);
    let v = json!({ "description": s });
    assert_eq!(bkbus_json::serialized_len(&v), 65_537);
    assert_eq!(err(v), SchemaError::TooLarge("bundle:/s.json#".into()));
    let ok = json!({ "description": "x".repeat(65_536 - 18) });
    assert!(one(ok).is_ok());
}

#[test]
fn too_deep_33() {
    let mut v = json!({});
    for _ in 0..31 {
        v = json!({ "not": v });
    }
    assert_eq!(bkbus_json::depth(&v), 32);
    assert!(one(v.clone()).is_ok());
    assert_eq!(
        err(json!({ "not": v })),
        SchemaError::TooDeep("bundle:/s.json#".into())
    );
}

fn unsupported(kw: &str) -> SchemaError {
    SchemaError::Unsupported {
        keyword: kw.into(),
        at: "bundle:/s.json#".into(),
    }
}

#[test]
fn unsupported_dynamic_ref() {
    assert_eq!(
        err(json!({"$dynamicRef": "#x"})),
        unsupported("$dynamicRef")
    );
    assert_eq!(
        err(json!({"$dynamicAnchor": "x"})),
        unsupported("$dynamicAnchor")
    );
}

#[test]
fn unsupported_unevaluated_properties() {
    assert_eq!(
        err(json!({"unevaluatedProperties": false})),
        unsupported("unevaluatedProperties")
    );
    assert_eq!(
        err(json!({"unevaluatedItems": false})),
        unsupported("unevaluatedItems")
    );
}

#[test]
fn unsupported_content_schema() {
    assert_eq!(
        err(json!({"contentSchema": {}})),
        unsupported("contentSchema")
    );
}

#[test]
fn id_rejected() {
    assert_eq!(err(json!({"$id": "bundle:/x.json"})), unsupported("$id"));
}

#[test]
fn anchor_rejected() {
    assert_eq!(err(json!({"$anchor": "a"})), unsupported("$anchor"));
}

#[test]
fn vocabulary_rejected() {
    assert_eq!(err(json!({"$vocabulary": {}})), unsupported("$vocabulary"));
}

#[test]
fn unknown_keyword_rejected() {
    assert_eq!(
        err(json!({"definitions": {}})),
        SchemaError::UnknownKeyword {
            keyword: "definitions".into(),
            at: "bundle:/s.json#".into()
        }
    );
    assert!(matches!(
        err(json!({"dependencies": {}})),
        SchemaError::UnknownKeyword { .. }
    ));
}

#[test]
fn schema_keyword_rules() {
    assert!(one(json!({"$schema": "https://json-schema.org/draft/2020-12/schema"})).is_ok());
    assert_eq!(
        err(json!({"items": {"$schema": "https://json-schema.org/draft/2020-12/schema"}})),
        SchemaError::Unsupported {
            keyword: "$schema".into(),
            at: "bundle:/s.json#/items".into()
        }
    );
    assert_eq!(
        err(json!({"$schema": "http://json-schema.org/draft-07/schema#"})),
        unsupported("$schema")
    );
}

fn shape(kw: &str, v: Value) {
    match err(json!({ kw: v })) {
        SchemaError::BadKeywordShape { keyword, at, .. } => {
            assert_eq!(keyword, kw);
            assert_eq!(at, "bundle:/s.json#");
        }
        e => panic!("{kw}: {e:?}"),
    }
}

#[test]
fn shape_single_schema_applicators() {
    for kw in [
        "not",
        "if",
        "then",
        "else",
        "items",
        "contains",
        "additionalProperties",
        "propertyNames",
    ] {
        shape(kw, json!(1));
    }
}

#[test]
fn shape_items_number() {
    shape("items", json!(3));
}

#[test]
fn shape_all_of_empty() {
    for kw in ["allOf", "anyOf", "oneOf", "prefixItems"] {
        shape(kw, json!([]));
        shape(kw, json!([1]));
        shape(kw, json!({}));
    }
}

#[test]
fn shape_schema_maps() {
    for kw in [
        "$defs",
        "properties",
        "patternProperties",
        "dependentSchemas",
    ] {
        shape(kw, json!({"a": 1}));
        shape(kw, json!([]));
    }
}

#[test]
fn shape_strings() {
    for kw in [
        "$ref",
        "$comment",
        "title",
        "description",
        "format",
        "contentEncoding",
        "contentMediaType",
        "pattern",
    ] {
        shape(kw, json!(1));
    }
}

#[test]
fn shape_type_unknown_name() {
    shape("type", json!("float"));
    shape("type", json!([]));
    shape("type", json!(["string", "string"]));
    shape("type", json!(["string", 1]));
    assert!(one(json!({"type": ["string", "null"]})).is_ok());
}

#[test]
fn shape_arrays() {
    shape("enum", json!("a"));
    shape("examples", json!({}));
}

#[test]
fn shape_numbers() {
    for kw in ["maximum", "exclusiveMaximum", "minimum", "exclusiveMinimum"] {
        shape(kw, json!("1"));
    }
}

#[test]
fn shape_multiple_of_zero() {
    shape("multipleOf", json!(0));
    shape("multipleOf", json!(-1));
    assert!(one(json!({"multipleOf": 0.1})).is_ok());
}

#[test]
fn shape_min_length_negative() {
    for kw in [
        "maxLength",
        "minLength",
        "maxItems",
        "minItems",
        "maxContains",
        "minContains",
        "maxProperties",
        "minProperties",
    ] {
        shape(kw, json!(-1));
        shape(kw, json!(1.5));
        shape(kw, json!("1"));
    }
}

#[test]
fn shape_booleans() {
    for kw in ["uniqueItems", "deprecated", "readOnly", "writeOnly"] {
        shape(kw, json!(1));
    }
}

#[test]
fn shape_required_duplicates() {
    shape("required", json!(["a", "a"]));
    shape("required", json!([1]));
    shape("required", json!("a"));
}

#[test]
fn shape_dependent_required() {
    shape("dependentRequired", json!({"a": ["b", "b"]}));
    shape("dependentRequired", json!({"a": "b"}));
    shape("dependentRequired", json!([]));
}

#[test]
fn const_and_default_take_any_value() {
    assert!(one(json!({"const": null, "default": [1, {"a": null}]})).is_ok());
}

#[test]
fn min_length_1_0_is_integer() {
    let v = bkbus_json::parse(r#"{"minLength":1.0}"#).unwrap();
    assert!(one(v).is_ok());
}

#[test]
fn boolean_schemas_accepted() {
    assert!(one(json!({"items": false, "properties": {"a": true}})).is_ok());
    assert!(one(json!(true)).is_ok());
}

#[test]
fn unresolved_ref_names_raw_path() {
    assert_eq!(
        err(json!({"$ref": "/schemas/a%20b.json"})),
        SchemaError::UnresolvedRef {
            reference: "/schemas/a%20b.json".into(),
            path: "schemas/a b.json".into()
        }
    );
}

#[test]
fn ref_target_must_be_schema() {
    let base = json!({"$defs": {"a": {"properties": {"b": {"type": "string"}}}}, "enum": [1], "properties": {}});
    for r in ["#/properties", "#/enum/0", "#/$defs", "#/nope"] {
        let mut s = base.clone();
        s["$defs"]["r"] = json!({ "$ref": r });
        assert_eq!(
            one(s).unwrap_err(),
            SchemaError::BadRefTarget {
                reference: r.into(),
                at: "bundle:/s.json#/$defs/r".into()
            },
            "{r}"
        );
    }
    let mut s = base.clone();
    s["$defs"]["r"] = json!({"$ref": "#/$defs/a/properties/b"});
    assert!(one(s).is_ok());
    let not_schema = with(
        &[
            ("bundle:/s.json", json!({"$ref": "data.json"})),
            ("bundle:/data.json", json!([1])),
        ],
        "bundle:/s.json",
        RootKind::Result,
    );
    assert_eq!(
        not_schema.unwrap_err(),
        SchemaError::BadRefTarget {
            reference: "data.json".into(),
            at: "bundle:/s.json#".into()
        }
    );
}

#[test]
fn ref_inside_enum_is_data() {
    assert!(one(json!({"enum": [{"$ref": "https://x/y"}]})).is_ok());
    assert!(
        one(json!({"examples": [{"$ref": "missing.json"}], "default": {"$ref": "#/nope"}})).is_ok()
    );
    assert!(one(json!({"const": {"$ref": "#/nope"}})).is_ok());
}

#[test]
fn property_named_ref() {
    assert!(one(json!({"properties": {"$ref": {"type": "string"}}})).is_ok());
    // A property named `$ref` whose value is not a URI is not a reference either.
    assert!(one(json!({"properties": {"$ref": {"const": "https://remote"}}})).is_ok());
}

#[test]
fn referenced_resource_checked_whole() {
    let r = with(
        &[
            ("bundle:/s.json", json!({"$ref": "defs.json#/$defs/used"})),
            (
                "bundle:/defs.json",
                json!({"$defs": {"used": {"type": "string"}, "unused": {"definitions": {}}}}),
            ),
        ],
        "bundle:/s.json",
        RootKind::Result,
    );
    assert_eq!(
        r.unwrap_err(),
        SchemaError::UnknownKeyword {
            keyword: "definitions".into(),
            at: "bundle:/defs.json#/$defs/unused".into()
        }
    );
}

#[test]
fn enum_1001_rejected() {
    let members: Vec<Value> = (0..1001).map(|i| json!(i)).collect();
    assert_eq!(
        err(json!({ "enum": members })),
        SchemaError::EnumTooLarge("bundle:/s.json#".into())
    );
    let members: Vec<Value> = (0..1000).map(|i| json!(i)).collect();
    assert!(one(json!({ "enum": members })).is_ok());
}

#[test]
fn enum_member_4097_bytes_rejected() {
    // A string of n characters serializes to n + 2 bytes.
    assert_eq!(
        err(json!({"enum": ["x".repeat(4095)]})),
        SchemaError::EnumTooLarge("bundle:/s.json#".into())
    );
    assert!(one(json!({"enum": ["x".repeat(4094)]})).is_ok());
    assert_eq!(
        err(json!({"const": "x".repeat(4095)})),
        SchemaError::EnumTooLarge("bundle:/s.json#".into())
    );
}

#[test]
fn sizes_are_jcs_bytes() {
    let escaped = format!(r#"{{"const":"{}"}}"#, "\\u00e9".repeat(700));
    let v = bkbus_json::parse(&escaped).unwrap();
    assert_eq!(bkbus_json::serialized_len(&v["const"]), 1_402);
    assert!(one(v).is_ok());
    let big = json!({"const": "é".repeat(2049)});
    assert_eq!(bkbus_json::serialized_len(&big["const"]), 4_100);
    assert_eq!(
        err(big),
        SchemaError::EnumTooLarge("bundle:/s.json#".into())
    );
}

fn bad_regex(p: &str) -> bool {
    matches!(
        one(json!({"pattern": p})),
        Err(SchemaError::BadRegex { .. })
    ) && matches!(
        one(json!({"patternProperties": {p: true}})),
        Err(SchemaError::BadRegex { .. })
    )
}

#[test]
fn bad_regex_lookahead_rejected() {
    assert!(bad_regex("(?=a)"));
    assert!(bad_regex("(?!a)"));
    assert!(bad_regex("(?<=a)b"));
    assert!(bad_regex(r"(a)\1"));
    assert!(bad_regex("(a"));
}

#[test]
fn regex_subset_enforced() {
    for p in [
        "[a-z&&[^x]]",
        "[a&&b]",
        "[a[bc]]",
        r"\C",
        r"\123",
        r"\p{Greek}",
        r"\p{Alphabetic}",
        concat!("\\", "u00e9"), // `\u` escapes are Rust syntax, not RE2
        "(?x)a",
        "a{1001}",
        "(?:a{10}){101}",
        "(?<1>a)",
        "^a{01}$",
        "a{,3}",
        r"^\Q.\E$",
        "a**",
        "a{2}{3}",
        r"\p{L}{20}",
        r"(?i)[\x{80}-\x{1e00}]{1000}",
        r"\x{D800}",
    ] {
        assert!(bad_regex(p), "{p} should be rejected");
    }
    for p in [
        r"[a\&\&b]",
        "[[:alpha:]]",
        r"\p{Lu}",
        r"\pN",
        r"\p{Any}",
        "a{1000}",
        "(?:a{10}){90}",
        r"\<a\>",
        "(?)a",
        r"\b{2}a",
        "(?<a1>a)",
        r"^a\{01\}$",
        r"(?i)\p{L}{15}",
        "a*?",
        "^*",
        "a}",
        r"\p{^Lu}",
    ] {
        assert!(one(json!({"pattern": p})).is_ok(), "{p} should compile");
    }
}

#[test]
fn regex_weight_per_schema() {
    let p = r"(?:\p{L}|[a-z]){18}"; // weight 972
    let props = |n: usize| -> Value {
        let m: serde_json::Map<String, Value> = (0..n)
            .map(|i| (format!("f{i:02}"), json!({"type": "string", "pattern": p})))
            .collect();
        json!({ "properties": m })
    };
    assert!(one(props(10)).is_ok()); // 9 720
    assert!(matches!(one(props(11)), Err(SchemaError::BadRegex { .. }))); // 10 692
}

#[test]
fn cycle_non_consuming_rejected() {
    let r = one(json!({"$defs": {"a": {"allOf": [{"$ref": "#/$defs/a"}]}}, "$ref": "#/$defs/a"}));
    assert!(matches!(r, Err(SchemaError::RefCycle(_))), "{r:?}");
    assert!(matches!(
        one(json!({"anyOf": [{"$ref": "#"}]})),
        Err(SchemaError::RefCycle(_))
    ));
    assert!(matches!(
        one(json!({"$ref": "#"})),
        Err(SchemaError::RefCycle(_))
    ));
    let mutual = with(
        &[
            ("bundle:/s.json", json!({"$ref": "t.json"})),
            ("bundle:/t.json", json!({"not": {"$ref": "s.json"}})),
        ],
        "bundle:/s.json",
        RootKind::Result,
    );
    assert!(matches!(mutual, Err(SchemaError::RefCycle(_))));
}

#[test]
fn recursive_tree_accepted() {
    assert!(one(json!({"type": "object", "properties": {"children": {"type": "array", "items": {"$ref": "#"}}}})).is_ok());
}

#[test]
fn property_names_recursion_accepted() {
    assert!(one(json!({"propertyNames": {"$ref": "#"}})).is_ok());
}

#[test]
fn then_without_if_accepted() {
    assert!(one(json!({"then": {"$ref": "#"}})).is_ok());
    assert!(one(json!({"else": {"$ref": "#"}})).is_ok());
}

#[test]
fn if_then_cycle_rejected() {
    assert!(matches!(
        one(json!({"if": true, "then": {"$ref": "#"}})),
        Err(SchemaError::RefCycle(_))
    ));
    assert!(matches!(
        one(json!({"if": {"$ref": "#"}})),
        Err(SchemaError::RefCycle(_))
    ));
}

#[test]
fn inactive_self_loop_rejected() {
    assert!(matches!(
        one(json!({"then": {"$ref": "#/then"}})),
        Err(SchemaError::RefCycle(_))
    ));
}

#[test]
fn defs_containment_not_an_edge() {
    assert!(one(json!({"properties": {"child": {"$ref": "#/$defs/node"}}, "$defs": {"node": {"$ref": "#"}}})).is_ok());
}

#[test]
fn mutual_consuming_recursion_accepted() {
    let map = bundle_uri_map(&BTreeMap::new());
    assert!(compile(&map, "bundle:/schemas/pair.json", RootKind::Result).is_ok());
}

#[test]
fn root_requires_object() {
    let e = payload(json!({"type": "array"})).unwrap_err();
    assert!(
        matches!(e, SchemaError::BadRoot { ref uri, .. } if uri == "bundle:/s.json#"),
        "{e:?}"
    );
    assert!(matches!(
        payload(json!(true)),
        Err(SchemaError::BadRoot { .. })
    ));
}

#[test]
fn root_additional_properties_must_be_false() {
    let mut t = topic(json!({"a": {"type": "string", "description": "A."}}));
    assert!(payload(t.clone()).is_ok());
    t["additionalProperties"] = json!(true);
    assert!(matches!(
        payload(t.clone()),
        Err(SchemaError::BadRoot { .. })
    ));
    t.as_object_mut().unwrap().remove("additionalProperties");
    assert!(matches!(payload(t), Err(SchemaError::BadRoot { .. })));
}

#[test]
fn root_field_needs_description() {
    assert!(matches!(
        payload(topic(json!({"a": {"type": "string"}}))),
        Err(SchemaError::BadRoot { .. })
    ));
    assert!(matches!(
        payload(topic(json!({"a": true}))),
        Err(SchemaError::BadRoot { .. })
    ));
    assert!(matches!(
        payload(json!({"type": "object", "additionalProperties": false})),
        Err(SchemaError::BadRoot { .. })
    ));
}

#[test]
fn root_allof_rejected() {
    for (kw, v) in [
        ("allOf", json!([{}])),
        ("anyOf", json!([{}])),
        ("oneOf", json!([{}])),
        ("not", json!({})),
        ("if", json!({})),
        ("then", json!({})),
        ("else", json!({})),
        ("dependentRequired", json!({})),
        ("dependentSchemas", json!({})),
        ("minProperties", json!(1)),
        ("maxProperties", json!(1)),
        ("propertyNames", json!({})),
        ("patternProperties", json!({})),
    ] {
        let mut t = topic(json!({"a": {"type": "string", "description": "A."}}));
        t[kw] = v;
        assert!(
            matches!(payload(t), Err(SchemaError::BadRoot { .. })),
            "{kw}"
        );
    }
}

#[test]
fn root_ref_resolved_then_checked() {
    let task = vector("c1/task.json");
    let root = json!({"$ref": "/schemas/task.json"});
    let r = with(
        &[
            ("bundle:/.manifest/topic/task.created/schema", root.clone()),
            ("bundle:/schemas/task.json", task.clone()),
        ],
        "bundle:/.manifest/topic/task.created/schema",
        RootKind::Payload,
    );
    assert!(r.is_ok(), "{r:?}");
    let mut broken = task;
    broken["properties"]["title"]
        .as_object_mut()
        .unwrap()
        .remove("description");
    let r = with(
        &[
            ("bundle:/.manifest/topic/task.created/schema", root),
            ("bundle:/schemas/task.json", broken),
        ],
        "bundle:/.manifest/topic/task.created/schema",
        RootKind::Payload,
    );
    assert!(
        matches!(r, Err(SchemaError::BadRoot { ref uri, .. }) if uri == "bundle:/schemas/task.json#"),
        "{r:?}"
    );
}

#[test]
fn root_ref_to_non_root_pointer() {
    let map = bundle_uri_map(&BTreeMap::new());
    let s = compile(&map, "bundle:/.manifest/topic/pa/schema", RootKind::Payload).unwrap();
    assert_eq!(s.field_names(), vec!["b".to_owned(), "doc".to_owned()]);
}

#[test]
fn result_kind_exempt_from_root_rule() {
    assert!(one(json!({"type": "array"})).is_ok());
}

#[test]
fn wake_entry_exempt_from_root_rule() {
    let upd = vector("c1/task.update.json");
    assert!(
        with(
            &[("bundle:/w.json", upd.clone())],
            "bundle:/w.json",
            RootKind::WakeEntry
        )
        .is_ok()
    );
    assert!(matches!(
        with(
            &[("bundle:/w.json", upd)],
            "bundle:/w.json",
            RootKind::Payload
        ),
        Err(SchemaError::BadRoot { .. })
    ));
}

#[test]
fn root_type_after_ref() {
    let s = with(
        &[
            ("bundle:/t.json", json!({"$ref": "/schemas/task.json"})),
            ("bundle:/schemas/task.json", vector("c1/task.json")),
        ],
        "bundle:/t.json",
        RootKind::Payload,
    )
    .unwrap();
    assert_eq!(s.root_type(), Some("object"));
    assert_eq!(
        s.required(),
        vec!["taskId", "title", "attributes", "revision", "createdAt"]
    );
    assert_eq!(s.field_names().len(), 6);
}

#[test]
fn bundle_uri_cases_compile() {
    let map = bundle_uri_map(&BTreeMap::new());
    for (name, root, kind) in bundle_uri_cases() {
        let kind = match kind.as_str() {
            "payload" => RootKind::Payload,
            "result" => RootKind::Result,
            "wake" => RootKind::WakeEntry,
            k => panic!("kind {k}"),
        };
        assert!(
            compile(&map, &root, kind).is_ok(),
            "{name}: {:?}",
            compile(&map, &root, kind)
        );
    }
}

#[test]
fn missing_root_resource() {
    let map = ResourceMap::new();
    assert_eq!(
        compile(&map, "bundle:/x.json", RootKind::Result).unwrap_err(),
        SchemaError::UnresolvedRef {
            reference: "bundle:/x.json".into(),
            path: "x.json".into()
        }
    );
}
