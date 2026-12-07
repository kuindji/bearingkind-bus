//! RFC 8785 canonical form against the shared vectors.

mod common;

use bkbus_json::{canonical, parse, serialized_len};

fn accepted_with_canonical() -> Vec<(String, common::Case)> {
    let mut all = Vec::new();
    for file in ["jcs.json", "profile.json", "profile-bytes.json"] {
        for case in common::load(file).cases {
            if case.accept {
                all.push((file.to_string(), case));
            }
        }
    }
    all
}

#[test]
fn jcs_cases_are_all_accepted_with_canonical() {
    for case in common::load("jcs.json").cases {
        assert!(case.accept && case.canonical.is_some(), "{}", case.name);
    }
}

#[test]
fn canonical_matches_vectors() {
    let mut failures = Vec::new();
    for (file, case) in accepted_with_canonical() {
        let want = case
            .canonical
            .as_deref()
            .unwrap_or_else(|| panic!("{file} {}: accepted without canonical", case.name));
        let v = case
            .parse()
            .unwrap_or_else(|e| panic!("{file} {}: {e}", case.name));
        let got = canonical(&v);
        if got != want {
            failures.push(format!("{file} {}: want {want:?}, got {got:?}", case.name));
        }
        assert_eq!(serialized_len(&v), got.len());
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn round_trip_is_stable() {
    for (file, case) in accepted_with_canonical() {
        let v = case.parse().unwrap();
        let c = canonical(&v);
        let again = parse(&c)
            .unwrap_or_else(|e| panic!("{file} {}: canonical does not parse: {e}", case.name));
        assert_eq!(again, v, "{file} {}: value changed", case.name);
        assert_eq!(
            canonical(&again),
            c,
            "{file} {}: canonical changed",
            case.name
        );
    }
}

#[test]
fn equality_key_is_equality_by_value() {
    use bkbus_json::equality_key;
    let key = |s: &str| equality_key(&parse(s).unwrap());
    // Member order and number spelling do not matter.
    assert_eq!(
        key(r#"{"b":1,"a":[1.0,{"y":0,"x":-0}]}"#),
        key(r#"{"a":[1,{"x":0,"y":0}],"b":1}"#)
    );
    // UTF-8 and UTF-16 orders differ for U+E000 and U+10000: either way the
    // key is the same for the same members.
    let (e, s) = ("\u{e000}", "\u{10000}");
    assert_eq!(
        key(&format!(r#"{{"{e}":1,"{s}":2}}"#)),
        key(&format!(r#"{{"{s}":2,"{e}":1}}"#))
    );
    for (a, b) in [
        ("1", "\"1\""),
        ("[1,2]", "[2,1]"),
        (r#"{"a":1}"#, r#"{"a":2}"#),
        ("{}", "[]"),
    ] {
        assert_ne!(key(a), key(b), "{a} {b}");
    }
    // The fast path: maps iterate sorted by UTF-8 bytes (no `preserve_order`).
    let v = parse(&format!(r#"{{"b":0,"{s}":0,"{e}":0,"a":0}}"#)).unwrap();
    let names: Vec<&String> = v.as_object().unwrap().keys().collect();
    assert!(names.windows(2).all(|w| w[0] < w[1]), "{names:?}");
}
