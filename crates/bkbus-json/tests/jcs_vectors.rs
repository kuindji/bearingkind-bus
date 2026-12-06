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
