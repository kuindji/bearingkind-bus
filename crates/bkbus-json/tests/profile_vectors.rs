//! Acceptance of the shared profile vectors (`profile.json`, `profile-bytes.json`).

mod common;

use bkbus_json::{JsonErrorKind, MAX_DATA_DEPTH, MAX_DEPTH, check_value, depth, parse};
use serde_json::{Map, Number, Value};

/// The error kind a rejected case must produce, where the kind is the point
/// of the case.
fn expected_kind(name: &str) -> Option<&'static str> {
    let kinds = [
        ("dup-", "DuplicateKey"),
        ("lone-", "LoneSurrogate"),
        ("nonchar-", "Noncharacter"),
        ("depth-129", "TooDeep"),
        ("bad-utf8-", "InvalidUtf8"),
        ("int-over", "NumberRange"),
        ("int-under", "NumberRange"),
        ("int-rounds-over", "NumberRange"),
        ("int-exp-1e20", "NumberRange"),
        ("int-exp-long", "NumberRange"),
        ("int-exp-fraction-spelling", "NumberRange"),
        ("big-float-is-integer", "NumberRange"),
        ("overflow", "NumberRange"),
        ("huge-float-integer", "NumberRange"),
    ];
    kinds
        .iter()
        .find(|(prefix, _)| name.starts_with(prefix))
        .map(|(_, k)| *k)
}

fn kind_name(k: &JsonErrorKind) -> &'static str {
    match k {
        JsonErrorKind::Syntax { .. } => "Syntax",
        JsonErrorKind::DuplicateKey { .. } => "DuplicateKey",
        JsonErrorKind::LoneSurrogate { .. } => "LoneSurrogate",
        JsonErrorKind::Noncharacter { .. } => "Noncharacter",
        JsonErrorKind::InvalidUtf8 => "InvalidUtf8",
        JsonErrorKind::NumberRange { .. } => "NumberRange",
        JsonErrorKind::TooDeep => "TooDeep",
        JsonErrorKind::Base64 => "Base64",
    }
}

fn run_file(file: &str) {
    let f = common::load(file);
    let mut failures = Vec::new();
    for case in &f.cases {
        let result = case.parse();
        if result.is_ok() != case.accept {
            failures.push(format!(
                "{}: accept={} but got {:?}",
                case.name, case.accept, result
            ));
            continue;
        }
        if let (Err(e), Some(want)) = (&result, expected_kind(&case.name))
            && kind_name(&e.kind) != want
        {
            failures.push(format!("{}: want {want}, got {:?}", case.name, e.kind));
        }
    }
    assert!(failures.is_empty(), "{file}:\n{}", failures.join("\n"));
}

#[test]
fn profile_cases() {
    run_file("profile.json");
}

#[test]
fn profile_bytes_cases() {
    run_file("profile-bytes.json");
}

#[test]
fn depth_cases_match_max_depth() {
    let f = common::load("profile.json");
    let text = |name: &str| {
        f.cases
            .iter()
            .find(|c| c.name == name)
            .unwrap()
            .text
            .clone()
            .unwrap()
    };
    let opening = |t: &str| t.bytes().take_while(|&b| b == b'[').count();
    assert_eq!(opening(&text("depth-128")), MAX_DEPTH);
    assert_eq!(opening(&text("depth-129")), MAX_DEPTH + 1);
    // 128 arrays around one object: 129 levels.
    let obj = text("depth-129-object");
    assert_eq!(opening(&obj), MAX_DEPTH);
    assert_eq!(&obj[MAX_DEPTH..MAX_DEPTH + 1], "{");
    // Accepted depth cases sit exactly at the limit as `depth` counts it.
    for case in f.cases.iter().filter(|c| c.name.starts_with("depth-128")) {
        assert_eq!(depth(&case.parse().unwrap()), MAX_DEPTH, "{}", case.name);
    }
    // The mixed case puts a scalar inside the 128th container; the 129 case
    // adds one container.
    let containers = |t: &str| t.bytes().filter(|&b| b == b'[' || b == b'{').count();
    assert_eq!(containers(&text("depth-128-mixed-scalar")), MAX_DEPTH);
    assert_eq!(containers(&text("depth-129-mixed-scalar")), MAX_DEPTH + 1);
    assert!(
        text("depth-128-mixed-scalar").contains("1]")
            || text("depth-128-mixed-scalar").contains("1}")
    );
}

#[test]
fn depth_counting() {
    assert_eq!(depth(&parse("1").unwrap()), 0);
    assert_eq!(depth(&parse(r#""x""#).unwrap()), 0);
    assert_eq!(depth(&parse("[]").unwrap()), 1);
    assert_eq!(depth(&parse(r#"{"a":[1,{"b":[]}],"c":2}"#).unwrap()), 4);
    assert_eq!(MAX_DATA_DEPTH, 64);
}

#[test]
fn vector_files_are_profile_valid() {
    for file in ["profile.json", "profile-bytes.json"] {
        parse(&common::raw(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
    }
}

#[test]
fn escape_cases_contain_escapes() {
    let f = common::load("profile.json");
    for name in [
        "dup-escaped",
        "surrogate-pair-escaped",
        "lone-high",
        "lone-low",
        "escaped-key-canonical",
        "no-unicode-normalization",
    ] {
        let case = f
            .cases
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("missing {name}"));
        assert!(
            case.text.as_ref().unwrap().contains('\\'),
            "{name} must contain a backslash escape"
        );
    }
}

#[test]
fn error_path() {
    let e = parse(r#"{"a":[1,{"b":1,"b":2}]}"#).unwrap_err();
    assert!(matches!(e.kind, JsonErrorKind::DuplicateKey { ref key } if key == "b"));
    assert_eq!(e.path, "/a/1/b");
    let e = parse(r#"{"x/y":{"~":[1e400]}}"#).unwrap_err();
    assert!(matches!(e.kind, JsonErrorKind::NumberRange { .. }));
    assert_eq!(e.path, "/x~1y/~0/0");
    assert_eq!(parse("[").unwrap_err().path, "/0");
    assert_eq!(parse("").unwrap_err().path, "");
}

#[test]
fn integers_are_i64() {
    for t in ["1", "100e-2", "1.0", "-0", "9007199254740991"] {
        assert!(parse(t).unwrap().is_i64(), "{t}");
    }
    assert_eq!(parse("-0.0").unwrap(), Value::from(0));
    assert!(parse("1.5").unwrap().is_f64());
}

#[test]
fn check_value_rejects_noncharacter() {
    let nonchar = char::from_u32(0xFDD0).unwrap().to_string();
    let as_value = Value::String(format!("a{nonchar}"));
    assert!(matches!(
        check_value(&as_value).unwrap_err().kind,
        JsonErrorKind::Noncharacter { .. }
    ));
    let mut m = Map::new();
    m.insert(nonchar.clone(), Value::Null);
    let e = check_value(&Value::Array(vec![Value::Object(m)])).unwrap_err();
    assert!(matches!(e.kind, JsonErrorKind::Noncharacter { .. }));
    assert_eq!(e.path, format!("/0/{nonchar}"));
    let plane1 = char::from_u32(0x1FFFF).unwrap().to_string();
    assert!(check_value(&Value::String(plane1)).is_err());
    let ok = char::from_u32(0xFFFD).unwrap().to_string();
    assert!(check_value(&Value::String(ok)).is_ok());
}

#[test]
fn check_value_numbers_and_depth() {
    assert!(check_value(&Value::from(9_007_199_254_740_991_i64)).is_ok());
    assert!(check_value(&Value::from(9_007_199_254_740_992_i64)).is_err());
    assert!(check_value(&Value::from(-9_007_199_254_740_992_i64)).is_err());
    assert!(check_value(&Value::from(u64::MAX)).is_err());
    assert!(check_value(&Value::Number(Number::from_f64(1e20).unwrap())).is_err());
    assert!(check_value(&Value::Number(Number::from_f64(1.5).unwrap())).is_ok());
    let nest = |n: usize| (0..n).fold(Value::Null, |v, _| Value::Array(vec![v]));
    assert!(check_value(&nest(MAX_DEPTH)).is_ok());
    assert!(matches!(
        check_value(&nest(MAX_DEPTH + 1)).unwrap_err().kind,
        JsonErrorKind::TooDeep
    ));
}
