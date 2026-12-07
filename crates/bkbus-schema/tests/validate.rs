//! The metered validator (§11.5 step 9; §6.4 as amended by 0004).

use bkbus_schema::{CompiledSchema, ResourceMap, RootKind, StepMeter, ValidationError, compile};
use serde_json::{Value, json};

mod common;

fn schema(s: Value) -> CompiledSchema {
    let mut map = ResourceMap::new();
    map.insert("bundle:/s.json", s).unwrap();
    compile(&map, "bundle:/s.json", RootKind::Result).unwrap()
}

/// Validates with the full budget; returns the result and the steps spent.
fn run(s: &CompiledSchema, inst: &Value) -> (Result<(), ValidationError>, u64) {
    let mut m = StepMeter::new(100_000);
    let r = s.validate(inst, &mut m);
    (r, 100_000 - m.remaining)
}

fn ok(s: Value, inst: Value) -> bool {
    run(&schema(s), &inst).0.is_ok()
}

fn cost(s: Value, inst: Value) -> u64 {
    run(&schema(s), &inst).1
}

fn parsed(text: &str) -> Value {
    bkbus_json::parse(text).unwrap()
}

#[test]
fn type_integer_accepts_1_0() {
    assert!(ok(json!({"type": "integer"}), parsed("1.0")));
    assert!(!ok(json!({"type": "integer"}), json!(1.5)));
    assert!(ok(json!({"type": ["string", "null"]}), json!(null)));
    assert!(!ok(json!({"type": "number"}), json!("1")));
}

#[test]
fn required_missing() {
    let r = run(&schema(json!({"required": ["a", "b"]})), &json!({"a": 1})).0;
    assert_eq!(
        r,
        Err(ValidationError::Invalid {
            instance_path: String::new(),
            keyword: "required"
        })
    );
    assert!(ok(json!({"required": ["a"]}), json!([1])));
}

#[test]
fn additional_properties_false() {
    let s = json!({"properties": {"a": true}, "patternProperties": {"^x": true}, "additionalProperties": false});
    assert!(ok(s.clone(), json!({"a": 1, "xy": 2})));
    let r = run(&schema(s), &json!({"a": 1, "b": 2})).0;
    assert_eq!(
        r,
        Err(ValidationError::Invalid {
            instance_path: "/b".into(),
            keyword: "false"
        })
    );
}

#[test]
fn pattern_properties() {
    let s = json!({"patternProperties": {"^n_": {"type": "number"}}});
    assert!(ok(s.clone(), json!({"n_a": 1, "other": "x"})));
    assert!(!ok(s, json!({"n_a": "x"})));
}

#[test]
fn prefix_items() {
    let s = json!({"prefixItems": [{"type": "string"}, {"type": "number"}], "items": {"type": "boolean"}});
    assert!(ok(s.clone(), json!(["a", 1, true, false])));
    assert!(!ok(s.clone(), json!(["a", "b"])));
    assert!(!ok(s, json!(["a", 1, 2])));
}

#[test]
fn contains_min_max() {
    let s = json!({"contains": {"type": "string"}, "minContains": 2, "maxContains": 3});
    assert!(!ok(s.clone(), json!(["a", 1])));
    assert!(ok(s.clone(), json!(["a", "b", 1])));
    assert!(!ok(s, json!(["a", "b", "c", "d"])));
    assert!(!ok(json!({"contains": true}), json!([])));
    assert!(ok(json!({"contains": false, "minContains": 0}), json!([1])));
    assert!(ok(json!({"minContains": 5}), json!([])));
}

#[test]
fn dependent_required() {
    let s = json!({"dependentRequired": {"a": ["b"]}});
    assert!(ok(s.clone(), json!({"c": 1})));
    assert!(ok(s.clone(), json!({"a": 1, "b": 2})));
    assert!(!ok(s, json!({"a": 1})));
}

#[test]
fn dependent_schemas() {
    let s = json!({"dependentSchemas": {"a": {"required": ["b"]}}});
    assert!(ok(s.clone(), json!({"c": 1})));
    assert!(!ok(s, json!({"a": 1})));
}

#[test]
fn if_then_else() {
    let s = json!({"if": {"type": "string"}, "then": {"minLength": 2}, "else": {"type": "number"}});
    assert!(ok(s.clone(), json!("ab")));
    assert!(!ok(s.clone(), json!("a")));
    assert!(ok(s.clone(), json!(1)));
    assert!(!ok(s, json!(true)));
    assert!(ok(json!({"then": false}), json!(1)));
}

#[test]
fn const_by_value() {
    assert!(ok(json!({"const": 1}), parsed("1.0")));
    assert!(ok(
        json!({"const": {"a": [1, 2]}}),
        parsed(r#"{"a":[1.0,2]}"#)
    ));
    assert!(!ok(json!({"const": [1, 2]}), json!([2, 1])));
}

#[test]
fn enum_by_value() {
    assert!(ok(json!({"enum": ["a", 2]}), parsed("2.0")));
    assert!(!ok(json!({"enum": ["a", 2]}), json!("b")));
}

#[test]
fn boolean_schema_false_rejects() {
    assert!(!ok(json!(false), json!(1)));
    assert!(ok(json!(true), json!(1)));
    assert!(!ok(json!({"not": true}), json!(1)));
}

#[test]
fn combinators() {
    assert!(ok(
        json!({"allOf": [{"type": "number"}, {"minimum": 1}]}),
        json!(2)
    ));
    assert!(!ok(
        json!({"allOf": [{"type": "number"}, {"minimum": 1}]}),
        json!(0)
    ));
    assert!(ok(
        json!({"anyOf": [{"type": "string"}, {"type": "number"}]}),
        json!(1)
    ));
    assert!(!ok(
        json!({"anyOf": [{"type": "string"}, {"type": "number"}]}),
        json!(null)
    ));
    assert!(ok(
        json!({"oneOf": [{"type": "number"}, {"type": "string"}]}),
        json!(1)
    ));
    assert!(!ok(
        json!({"oneOf": [{"type": "number"}, {"minimum": 0}]}),
        json!(1)
    ));
}

#[test]
fn numeric_bounds() {
    assert!(ok(json!({"maximum": 3, "minimum": 1}), json!(3)));
    assert!(!ok(json!({"exclusiveMaximum": 3}), json!(3)));
    assert!(!ok(json!({"exclusiveMinimum": 1}), json!(1)));
    assert!(ok(json!({"minimum": 1}), json!("not a number")));
}

#[test]
fn counts() {
    assert!(!ok(json!({"maxItems": 1}), json!([1, 2])));
    assert!(!ok(json!({"minItems": 1}), json!([])));
    assert!(!ok(json!({"maxProperties": 1}), json!({"a": 1, "b": 2})));
    assert!(!ok(json!({"minProperties": 1}), json!({})));
    assert!(!ok(json!({"uniqueItems": true}), parsed("[1, 1.0]")));
    assert!(ok(json!({"uniqueItems": false}), json!([1, 1])));
}

#[test]
fn property_names() {
    assert!(ok(
        json!({"propertyNames": {"maxLength": 2}}),
        json!({"ab": 1})
    ));
    assert!(!ok(
        json!({"propertyNames": {"maxLength": 2}}),
        json!({"abc": 1})
    ));
}

#[test]
fn format_is_annotation() {
    assert!(ok(
        json!({"format": "email", "title": "t", "deprecated": true, "examples": [1]}),
        json!("x")
    ));
}

#[test]
fn ref_follows_target() {
    let s = json!({"$defs": {"s": {"type": "string"}}, "properties": {"a": {"$ref": "#/$defs/s"}}});
    assert!(ok(s.clone(), json!({"a": "x"})));
    assert_eq!(
        run(&schema(s), &json!({"a": 1})).0,
        Err(ValidationError::Invalid {
            instance_path: "/a".into(),
            keyword: "type"
        })
    );
}

#[test]
fn multiple_of_decimal() {
    let m = |x: &str, m: &str| ok(parsed(&format!(r#"{{"multipleOf":{m}}}"#)), parsed(x));
    for x in ["0.3", "0.7", "1", "-0.3", "0"] {
        assert!(m(x, "0.1"), "{x}");
    }
    assert!(!m("0.35", "0.1"));
    assert!(!m("0.30000000000000004", "0.1"));
    assert!(m("4.5", "1.5"));
    assert!(!m("7.5", "2"));
    assert!(!m("10", "3"));
    assert!(m("9007199254740990", "3"));
    assert!(m("0.1", "1e-308"));
    assert!(m("1e-7", "1e-8"));
    assert!(m("1", "1e-30"));
    assert!(!m("1e-30", "1"));
}

#[test]
fn length_counts_scalars() {
    assert!(ok(json!({"maxLength": 4}), json!("😀😀😀😀")));
    assert!(!ok(json!({"maxLength": 3}), json!("😀😀😀😀")));
}

fn nested_arrays(n: usize) -> String {
    format!("{}{}", "[".repeat(n), "]".repeat(n))
}

#[test]
fn depth_32_ok_33_rejected() {
    assert!(ok(json!({}), parsed(&nested_arrays(32))));
    assert_eq!(
        run(&schema(json!({})), &parsed(&nested_arrays(33))).0,
        Err(ValidationError::TooDeep)
    );
}

#[test]
fn depth_33_is_step_9() {
    // bkbus_json allows 128 levels, so this text decodes; step 9 then rejects it.
    let v = bkbus_json::parse(&nested_arrays(33)).expect("a decoding success");
    assert_eq!(
        schema(json!({})).validate(&v, &mut StepMeter::new(100_000)),
        Err(ValidationError::TooDeep)
    );
}

#[test]
fn profile_not_rechecked() {
    // Precondition: callers run the profile check. The validator does not.
    let v = json!(9_007_199_254_740_993_i64);
    assert!(bkbus_json::check_value(&v).is_err());
    assert!(ok(json!({"type": "integer"}), v));
}

#[test]
fn step_limit_exact() {
    let s = schema(json!({"items": {"type": "string"}}));
    let arr = |n: usize| Value::Array(vec![json!("x"); n]);
    let mut m = StepMeter::new(100_000);
    assert_eq!(s.validate(&arr(99_999), &mut m), Ok(()));
    assert_eq!(m.remaining, 0);
    assert_eq!(
        s.validate(&arr(100_000), &mut StepMeter::new(100_000)),
        Err(ValidationError::StepLimit)
    );
}

#[test]
fn ref_costs_a_step() {
    assert_eq!(
        cost(
            json!({"$ref": "#/$defs/s", "$defs": {"s": {"type": "string"}}}),
            json!("x")
        ),
        2
    );
}

#[test]
fn enum_weighted() {
    let s = "x".repeat(638); // 640 JCS bytes with its quotes
    assert_eq!(cost(json!({ "enum": [s.clone()] }), json!(s)), 11);
    let s = "x".repeat(639);
    assert_eq!(cost(json!({ "enum": [s.clone()] }), json!(s)), 12);
}

#[test]
fn unique_items_metered() {
    let a: Vec<Value> = (0..1000).map(|i| json!(i)).collect();
    assert_eq!(
        run(&schema(json!({"uniqueItems": true})), &Value::Array(a)).0,
        Err(ValidationError::StepLimit)
    );
}

#[test]
fn pattern_weighted() {
    assert_eq!(cost(json!({"pattern": "a"}), json!("a".repeat(6_400))), 101);
}

fn distinct(n: i64) -> Value {
    Value::Array((0..n).map(|i| json!(i)).collect())
}

#[test]
fn any_of_cost_is_order_free() {
    let a = schema(json!({"anyOf": [{"uniqueItems": true}, {"maxItems": 500}]}));
    let b = schema(json!({"anyOf": [{"maxItems": 500}, {"uniqueItems": true}]}));
    assert_eq!(run(&a, &distinct(448)).0, Err(ValidationError::StepLimit));
    assert_eq!(run(&b, &distinct(448)).0, Err(ValidationError::StepLimit));
    let (ra, ca) = run(&a, &distinct(447));
    let (rb, cb) = run(&b, &distinct(447));
    assert!(ra.is_ok() && rb.is_ok());
    // anyOf + its 2 branches (0007), uniqueItems + pairs + ⌈1 679 bytes/64⌉
    // (0007), maxItems.
    assert_eq!(ca, 1 + 2 + 1 + 99_681 + 27 + 1);
    assert_eq!(ca, cb);
}

#[test]
fn pattern_classes_ascii() {
    let p = |pat: &str, s: &str| ok(json!({ "pattern": pat }), json!(s));
    assert!(p(r"(?i)^\w$", "\u{212a}"));
    assert!(!p(r"^\d$", "١"));
    assert!(p(r"^\d$", "1"));
    assert!(!p(r"^\w+$", "é"));
    assert!(!p(r"^\s$", "\u{b}"));
    assert!(!p(r"^[\d]$", "١"));
    let pp = json!({"patternProperties": {r"^\d$": false}});
    assert!(ok(pp.clone(), json!({"١": 1})));
    assert!(!ok(pp, json!({"1": 1})));
}

#[test]
fn applications_fixed() {
    let ints: Value = distinct(448);
    let s =
        json!({"not": {"properties": {"x": false}, "additionalProperties": {"uniqueItems": true}}});
    let (r, c) = run(&schema(s), &json!({ "x": ints.clone() }));
    // not, properties + its name `x`, additionalProperties + the member
    // name `x` (both 0007).
    assert_eq!((r, c), (Ok(()), 5));
    assert_eq!(
        run(&schema(json!({"if": {"uniqueItems": true}})), &ints).0,
        Err(ValidationError::StepLimit)
    );
    // prefixItems + its one entry applied (0007), items + 2 applications.
    let s = json!({"prefixItems": [true], "items": {"type": "string"}});
    assert_eq!(run(&schema(s), &json!([1, "a", "b"])), (Ok(()), 5));
}

#[test]
fn const_charged_once() {
    let s = schema(json!({"items": {"const": 0, "minimum": 0, "maximum": 0}}));
    let zeros = |n: usize| Value::Array(vec![json!(0); n]);
    assert_eq!(run(&s, &zeros(24_999)), (Ok(()), 99_997));
    assert_eq!(run(&s, &zeros(25_000)).0, Err(ValidationError::StepLimit));
}

#[test]
fn extras_by_formula() {
    let names: serde_json::Map<String, Value> =
        (0..400).map(|i| (format!("n{i:03}"), json!(1))).collect();
    let pp = |n: usize| -> Value {
        let m: serde_json::Map<String, Value> = (0..n)
            .map(|i| (format!("^p{i:03}$"), json!(true)))
            .collect();
        json!({ "patternProperties": m })
    };
    let inst = Value::Object(names);
    assert_eq!(
        run(&schema(pp(250)), &inst).0,
        Err(ValidationError::StepLimit)
    );
    assert_eq!(run(&schema(pp(249)), &inst), (Ok(()), 1 + 99_600));
    assert_eq!(cost(json!({"uniqueItems": false}), distinct(448)), 1);
    assert_eq!(
        cost(
            json!({"maxLength": 1, "pattern": "a", "uniqueItems": true}),
            json!(5)
        ),
        3
    );
    // A two-hop root alias costs nothing: the same as the target.
    let mut map = ResourceMap::new();
    map.insert("bundle:/a.json", json!({"$ref": "b.json"}))
        .unwrap();
    map.insert("bundle:/b.json", json!({"$ref": "c.json"}))
        .unwrap();
    map.insert("bundle:/c.json", json!({"type": "string"}))
        .unwrap();
    let alias = compile(&map, "bundle:/a.json", RootKind::WakeEntry).unwrap();
    assert_eq!(run(&alias, &json!("x")), (Ok(()), 1));
}

#[test]
fn deep_ref_chain_does_not_overflow() {
    // root -items-> a0 -$ref-> a1 … a1799 -$ref-> root: every cycle consumes
    // input, so it registers; 32 nested arrays then nest about 57 600
    // applications, inside the meter.
    let n = 1_800;
    let mut defs = serde_json::Map::new();
    for i in 0..n {
        let next = if i + 1 == n {
            "#".to_owned()
        } else {
            format!("#/$defs/a{}", i + 1)
        };
        defs.insert(format!("a{i}"), json!({ "$ref": next }));
    }
    let s = schema(json!({"items": {"$ref": "#/$defs/a0"}, "$defs": defs}));
    let inst = parsed(&nested_arrays(32));
    let (r, c) = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || run(&s, &inst))
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(r, Ok(()));
    assert!(c > 50_000, "{c}");
}

#[test]
fn unique_items_by_canonical_form() {
    assert!(!ok(
        json!({"uniqueItems": true}),
        parsed(r#"[{"a":1,"b":[2.0]},{"b":[2],"a":1.0}]"#)
    ));
    assert!(ok(
        json!({"uniqueItems": true}),
        parsed(r#"[{"a":1},{"a":"1"},1,"1",[1]]"#)
    ));
}

fn invalid(path: &str, keyword: &'static str) -> Result<(), ValidationError> {
    Err(ValidationError::Invalid {
        instance_path: path.into(),
        keyword,
    })
}

#[test]
fn constant_subschemas_keep_cost_and_outcome() {
    // Sol 02 #1: zero-cost subschemas are not walked per element, and the
    // charges and results are what full evaluation gives.
    let zeros = json!(vec![0; 30_000]);
    let branches: Vec<Value> = (0..1_000).map(|_| json!({"items": true})).collect();
    let s = schema(json!({"allOf": branches}));
    let started = std::time::Instant::now();
    // allOf + 1 000 branches (0007) + 1 000 `items` steps.
    assert_eq!(run(&s, &zeros), (Ok(()), 2_001));
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );

    assert_eq!(
        cost(json!({"items": {"description": "x"}}), zeros.clone()),
        1
    );
    assert_eq!(
        run(&schema(json!({"items": false})), &json!([1, 2])).0,
        invalid("/0", "false")
    );
    assert_eq!(
        run(
            &schema(json!({"prefixItems": [true], "items": false})),
            &json!([1, 2])
        )
        .0,
        invalid("/1", "false")
    );
    assert!(ok(
        json!({"prefixItems": [true], "items": false}),
        json!([1])
    ));
    assert!(ok(
        json!({"contains": {}, "minContains": 3, "maxContains": 3}),
        json!([1, 2, 3])
    ));
    assert!(!ok(
        json!({"contains": true, "maxContains": 2}),
        json!([1, 2, 3])
    ));
    assert!(ok(
        json!({"contains": false, "minContains": 0, "maxContains": 0}),
        json!([1])
    ));
    assert_eq!(
        run(
            &schema(json!({"propertyNames": false})),
            &json!({"b": 1, "a": 2})
        )
        .0,
        invalid("/a", "false")
    );
    assert!(ok(json!({"propertyNames": false}), json!({})));
    let ap = json!({"properties": {"a": true}, "patternProperties": {"^x": true}, "additionalProperties": false});
    assert_eq!(
        run(&schema(ap), &json!({"a": 1, "xa": 1, "c": 1, "d": 1})).0,
        invalid("/c", "false")
    );
}

#[test]
fn pattern_pairs_charged_once() {
    // Sol 02 #1: `additionalProperties` reuses the matches `patternProperties`
    // pays for: 3 keyword steps + 2 patterns × 3 names, the 3 member names
    // `additionalProperties` reads (0007), its application to `c`.
    let s = json!({"patternProperties": {"^a": true, "^b": true}, "additionalProperties": {"type": "string"}, "type": "object"});
    assert_eq!(
        cost(s.clone(), json!({"a": 1, "b": 2, "c": "x"})),
        3 + 6 + 3 + 1
    );
    // Out of budget inside the pairs: no regex work happens past the meter.
    let mut m = StepMeter::new(5);
    assert_eq!(
        schema(s).validate(&json!({"a": 1, "b": 2, "c": "x"}), &mut m),
        Err(ValidationError::StepLimit)
    );
}

#[test]
fn word_boundary_inside_utf8_sequence() {
    // Sol 02 #4: RE2 matches bytes, so `\B` holds between the two bytes of
    // `é` (both non-word).
    assert!(ok(json!({"pattern": r"\B"}), json!("aéa")));
    assert!(!ok(json!({"pattern": r"\B"}), json!("a")));
    assert!(
        ok(json!({"pattern": "^.$"}), json!("é")),
        "`.` still matches a whole character"
    );
}

#[test]
fn amendment_0007_charges() {
    let n65 = "n".repeat(65); // two steps as a name
    // required: one step per listed name, by length.
    assert_eq!(
        cost(json!({"required": ["a", n65.clone()]}), json!({})),
        1 + 1 + 2
    );
    assert_eq!(cost(json!({"required": ["a", n65.clone()]}), json!([])), 1);
    // dependentRequired: every key and listed name, present or not.
    assert_eq!(
        cost(
            json!({"dependentRequired": {"a": ["b", "c"], "d": []}}),
            json!({})
        ),
        1 + 4
    );
    // properties and dependentSchemas: every name, present or not.
    assert_eq!(
        cost(
            json!({"properties": {"a": true, n65.clone(): true}}),
            json!({})
        ),
        1 + 3
    );
    assert_eq!(
        cost(
            json!({"dependentSchemas": {"a": {"type": "null"}}}),
            json!({"a": 1})
        ),
        1 + 1 + 1
    );
    // allOf, anyOf, oneOf: every branch, constant or not, on any instance.
    assert_eq!(cost(json!({"oneOf": [true, false, {}]}), json!(1)), 1 + 3);
    // uniqueItems: pairs plus ⌈serialized bytes/64⌉.
    assert_eq!(cost(json!({"uniqueItems": true}), json!([])), 1 + 1);
    assert_eq!(
        cost(json!({"uniqueItems": true}), json!(["x".repeat(62), 1])),
        1 + 1 + 2
    );
    // additionalProperties, propertyNames: every member name, by length.
    assert_eq!(
        cost(
            json!({"additionalProperties": true}),
            json!({"a": 1, n65.clone(): 2})
        ),
        1 + 3
    );
    assert_eq!(
        cost(
            json!({"propertyNames": {"type": "string"}}),
            json!({n65.clone(): 2})
        ),
        1 + 2 + 1
    );
    // prefixItems: one step per entry applied, constant or not.
    let pi = json!({"prefixItems": [true, false, {}]});
    assert_eq!(cost(pi.clone(), json!([1])), 1 + 1);
    assert_eq!(cost(pi.clone(), json!([1, 2, 3, 4])), 1 + 3);
    assert_eq!(cost(pi, json!("x")), 1);
    // pattern and patternProperties: the byte charge × max(1, ⌈weight/64⌉).
    let heavy = "a".repeat(129); // weight 129: factor 3
    assert_eq!(
        cost(json!({"pattern": heavy.clone()}), json!("b".repeat(65))),
        1 + 2 * 3
    );
    assert_eq!(
        cost(json!({"pattern": ""}), json!("b")),
        1 + 1,
        "weight 0 counts as 1"
    );
    assert_eq!(
        cost(
            json!({"patternProperties": {heavy: true, "^a": true}}),
            json!({"x": 1, n65.clone(): 2})
        ),
        1 + 3 * (1 + 2) + (1 + 2)
    );
    // minLength, maxLength: max(1, ⌈bytes/64⌉), with no pattern factor.
    assert_eq!(
        cost(json!({"maxLength": 1000}), json!("é".repeat(64))),
        1 + 2
    );
    assert_eq!(cost(json!({"minLength": 0}), json!(5)), 1);
}

#[test]
fn per_step_work_is_bounded() {
    // The cases that took seconds under 0004's costs (release build): each
    // now runs out of steps after work proportional to what it charged.
    let deep_fan = |kw: Value| {
        json!({"$defs": {"k": kw,
            "f": {"allOf": vec![json!({"$ref": "#/$defs/k"}); 30]},
            "g": {"allOf": vec![json!({"$ref": "#/$defs/f"}); 30]}},
            "allOf": vec![json!({"$ref": "#/$defs/g"}); 30]})
    };
    let names: Vec<String> = (0..2_000).map(|i| format!("{i:04}")).collect();
    let obj: serde_json::Map<String, Value> = names.iter().map(|n| (n.clone(), json!(0))).collect();
    let started = std::time::Instant::now();
    assert_eq!(
        run(
            &schema(deep_fan(json!({"required": names}))),
            &Value::Object(obj)
        )
        .0,
        Err(ValidationError::StepLimit)
    );
    let big = "x".repeat(20_000);
    assert_eq!(
        run(
            &schema(deep_fan(json!({"uniqueItems": true}))),
            &json!([big.clone(), big + "y"])
        )
        .0,
        Err(ValidationError::StepLimit)
    );
    let s = schema(json!({"items": {"allOf": vec![json!(true); 12_000]}}));
    assert_eq!(
        run(&s, &json!(vec![0; 30_000])).0,
        Err(ValidationError::StepLimit)
    );
    // Sol round 2 #5: an NFA keeps about one state per unit of weight active
    // per byte. `^.*a.{996}$` weighs 1 000, so each match on 60 000 bytes
    // costs 938 × 16: the budget holds 6 of the 100.
    let s = schema(json!({"$defs": {"p": {"pattern": "^.*a.{996}$"}},
        "allOf": vec![json!({"$ref": "#/$defs/p"}); 100]}));
    let mut m = StepMeter::new(100_000);
    assert_eq!(
        s.validate(&json!("a".repeat(60_000)), &mut m),
        Err(ValidationError::StepLimit)
    );
    // Sol round 3 #3: `uniqueItems` behind 97 `$ref`s, on one object whose
    // 256 names share 236-byte prefixes and end in U+E000 or U+10000 (the
    // two orders disagree). Nothing is sorted per application.
    let s = schema(json!({"$defs": {"u": {"uniqueItems": true}},
        "allOf": vec![json!({"$ref": "#/$defs/u"}); 97]}));
    let obj: serde_json::Map<String, Value> = (0..256)
        .map(|i| {
            let end = if i % 2 == 0 { '\u{E000}' } else { '\u{10000}' };
            (format!("{}{:03}{end}", "x".repeat(236), i / 2), json!(0))
        })
        .collect();
    let inst = json!([obj]);
    assert_eq!(bkbus_json::serialized_len(&inst), 63_363);
    let (r, used) = run(&s, &inst);
    assert_eq!((r, used), (Ok(()), 96_419));
    // Sol round 3 #4: 5 000 patterns by 8 000 names reserve nothing ahead of
    // the meter (the buffer once took 38 MiB before the first charge).
    let pats: serde_json::Map<String, Value> = (0..5_000u32)
        .map(|i| (char::from_u32(0x4E00 + i).unwrap().to_string(), json!(true)))
        .collect();
    let s = schema(json!({"patternProperties": pats}));
    let names: serde_json::Map<String, Value> = (0..8_000u32)
        .map(|i| {
            let c = |k: u32| char::from(b'a' + u8::try_from(k % 26).unwrap());
            (format!("{}{}{}", c(i / 676), c(i / 26), c(i)), json!(0))
        })
        .collect();
    let names = Value::Object(names);
    assert_eq!(
        s.validate(&names, &mut StepMeter::new(0)),
        Err(ValidationError::StepLimit)
    );
    assert_eq!(run(&s, &names).0, Err(ValidationError::StepLimit));
    // Sol round 4 #3: `properties` and `additionalProperties: false` behind
    // 48 `$ref`s, 256 names sharing 236-byte prefixes. Lookups are hashed,
    // so no binary search rereads the prefixes.
    let props: serde_json::Map<String, Value> = (0..256)
        .map(|i| (format!("{}{i:03}", "x".repeat(236)), json!(true)))
        .collect();
    let s = schema(
        json!({"$defs": {"o": {"properties": props, "additionalProperties": false}},
        "allOf": vec![json!({"$ref": "#/$defs/o"}); 48]}),
    );
    let inst: serde_json::Map<String, Value> =
        props.keys().map(|k| (k.clone(), json!(0))).collect();
    let inst = Value::Object(inst);
    assert_eq!(bkbus_json::serialized_len(&inst), 62_465);
    assert_eq!(run(&s, &inst), (Ok(()), 98_497));
    // Sol round 4 #4: with one step left, `uniqueItems` charges its pairs
    // before sizing the array, and a length once computed is reused.
    let s = schema(json!({"uniqueItems": true}));
    let big = json!(["x".repeat(60_000), "y"]);
    let mut m = StepMeter::new(1);
    assert_eq!(s.validate(&big, &mut m), Err(ValidationError::StepLimit));
    assert_eq!(bkbus_json::serialized_len(&big), 60_008);
    assert_eq!(run(&s, &big), (Ok(()), 1 + 1 + 60_008u64.div_ceil(64)));
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}

/// Three levels of `allOf`, each `w` `$ref`s to the next, over the leaf `k`:
/// `k` is applied `w³` times. The cost is `fan_cost(w) + w³ × cost(k)`.
fn fan(k: Value, w: usize) -> CompiledSchema {
    schema(json!({"$defs": {"k": k,
        "f": {"allOf": vec![json!({"$ref": "#/$defs/k"}); w]},
        "g": {"allOf": vec![json!({"$ref": "#/$defs/f"}); w]}},
        "allOf": vec![json!({"$ref": "#/$defs/g"}); w]}))
}

fn fan_cost(w: u64) -> u64 {
    // Each level: `allOf`, its branches, their `$ref`s.
    (1 + 2 * w) + w * (1 + 2 * w) + w * w * (1 + 2 * w)
}

/// Runs `inst` and fails when the run takes more than `limit` seconds.
fn timed(s: &CompiledSchema, inst: &Value, limit: u64) -> (Result<(), ValidationError>, u64) {
    let started = std::time::Instant::now();
    let r = run(s, inst);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(limit),
        "{:?}",
        started.elapsed()
    );
    r
}

#[test]
fn compiled_validation_work() {
    // Sol 02 round 2, findings 1, 2 and 4: work the old evaluator did without
    // charging it, each reached tens of thousands of times inside the budget.
    assert_eq!(fan_cost(30) + 27_000, 83_791);
    assert_eq!(fan_cost(25) + 15_625 * 2, 64_451);

    // A `prefixItems` of 12 000 `true` entries: nothing per constant entry,
    // and each entry applied costs a step (0007), so the budget runs out.
    let s = fan(json!({"prefixItems": vec![true; 12_000]}), 30);
    assert_eq!(
        timed(&s, &json!(vec![0; 12_000]), 2).0,
        Err(ValidationError::StepLimit)
    );

    // 3 000 `patternProperties` on `{}`: nothing per pattern.
    let pp: serde_json::Map<String, Value> = (0..3_000)
        .map(|i| (char::from_u32(0x4E00 + i).unwrap().to_string(), json!(true)))
        .collect();
    let s = fan(json!({"patternProperties": pp}), 30);
    assert_eq!(timed(&s, &json!({}), 2), (Ok(()), 83_791));

    // `contains` under a 48 000-byte name: the discarded item failures render
    // no path.
    let long = "n".repeat(48_000);
    let contains = |min: u64| {
        schema(
            json!({"properties": {long.clone(): {"allOf": vec![json!({"$ref": "#/$defs/c"}); 16]}},
            "$defs": {"c": {"contains": {"type": "string"}, "minContains": min}}}),
        )
    };
    let inst = json!({long.clone(): vec![0; 5_000]});
    // properties + 750 name steps, allOf + 16 branches, 16 × ($ref, contains,
    // minContains, 5 000 `type`s).
    assert_eq!(
        timed(&contains(0), &inst, 2),
        (Ok(()), 1 + 750 + 17 + 16 * 5_003)
    );
    // The one reported failure is rendered once, in full.
    assert_eq!(
        timed(&contains(1), &inst, 2).0,
        invalid(&format!("/{long}"), "contains")
    );

    // An empty `enum` never sizes the instance.
    let s = fan(json!({"not": {"enum": []}}), 25);
    assert_eq!(timed(&s, &json!("x".repeat(60_000)), 2), (Ok(()), 64_451));

    // A pattern with 60 000 leading zeros is looked up by ID.
    let p = format!("^\\x{{{}61}}$", "0".repeat(60_000));
    let s = fan(json!({"pattern": p}), 25);
    assert_eq!(timed(&s, &json!("a"), 2), (Ok(()), 64_451));
}

#[test]
fn quiet_children_keep_reported_failures() {
    // Failures inside discarded children never become the reported one; the
    // first failure in evaluation order still is.
    let s = json!({"properties": {
        "a": {"anyOf": [{"type": "string"}, {"minimum": 5}]},
        "b": {"not": {"type": "integer"}},
        "c": {"if": {"type": "string"}, "else": {"maximum": 0}},
        "d": {"contains": {"type": "string"}}}});
    let r = |inst: Value| run(&schema(s.clone()), &inst).0;
    assert_eq!(r(json!({"a": 1, "b": 1})), invalid("/a", "anyOf"));
    assert_eq!(r(json!({"a": 6, "b": 1})), invalid("/b", "not"));
    assert_eq!(r(json!({"c": 1, "b": 1})), invalid("/b", "not"));
    assert_eq!(r(json!({"c": 1})), invalid("/c", "maximum"));
    assert_eq!(r(json!({"d": [1, 2], "c": 1})), invalid("/c", "maximum"));
    assert_eq!(r(json!({"d": [1, 2]})), invalid("/d", "contains"));
    // `allOf` reports its first failing branch; later failures are quiet.
    let s = schema(json!({"allOf": [{"required": ["x"]}, {"type": "string"}]}));
    assert_eq!(run(&s, &json!({})).0, invalid("", "required"));
    // A `false` entry of `prefixItems` fails in its place among the others.
    let s = schema(json!({"prefixItems": [true, {"type": "string"}, false, {"type": "string"}]}));
    assert_eq!(run(&s, &json!([0, 1, 2, 3])).0, invalid("/1", "type"));
    assert_eq!(run(&s, &json!([0, "1", 2, 3])).0, invalid("/2", "false"));
    assert_eq!(run(&s, &json!([0, "1", 2, "3"])).0, invalid("/2", "false"));
    assert!(ok(
        json!({"prefixItems": [true, {"type": "string"}, false]}),
        json!([0, "1"])
    ));
}

#[test]
fn regex_vectors() {
    // conformance/vectors/schema/regex: Unicode 16.0.0 and RE2 spellings.
    let v = common::vector("regex/cases.json");
    for case in v["cases"].as_array().unwrap() {
        let p = case["pattern"].as_str().unwrap();
        let s = schema(json!({ "pattern": p }));
        for (key, want) in [("match", true), ("noMatch", false)] {
            for inst in case[key].as_array().unwrap() {
                assert_eq!(
                    run(&s, inst).0.is_ok(),
                    want,
                    "{p} on {inst}: {}",
                    case["note"]
                );
            }
        }
    }
    for case in v["rejected"].as_array().unwrap() {
        let p = case["pattern"].as_str().unwrap();
        let mut map = ResourceMap::new();
        map.insert("bundle:/s.json", json!({ "pattern": p }))
            .unwrap();
        assert!(
            compile(&map, "bundle:/s.json", RootKind::Result).is_err(),
            "{}",
            case["note"]
        );
    }
}

#[test]
fn unicode_tables_are_16_0() {
    // The tables 0007 pins: U+1C89 (new in 16.0) is assigned, U+20C1 (new in
    // 17.0) is not. A regex-syntax upgrade that moves the tables fails here.
    let cn = regex::Regex::new(r"^\p{Cn}$").unwrap();
    assert!(!cn.is_match("\u{1C89}"));
    assert!(cn.is_match("\u{20C1}"));
}
