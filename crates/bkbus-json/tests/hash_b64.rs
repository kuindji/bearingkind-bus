//! Hashes, base64 encodings and ULIDs.

use std::str::FromStr;

use bkbus_json::{Hash, b64, canonical_hash, new_ulid, parse, sha256};

#[test]
fn sha256_abc() {
    assert_eq!(
        sha256(b"abc").to_string(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn canonical_hash_ignores_key_order() {
    let a = canonical_hash(&parse(r#"{"b":1,"a":2}"#).unwrap());
    let b = canonical_hash(&parse(r#"{"a":2,"b":1}"#).unwrap());
    assert_eq!(a, b);
    assert_eq!(a, sha256(br#"{"a":2,"b":1}"#));
}

#[test]
fn hash_hex_round_trip() {
    let h = sha256(b"abc");
    assert_eq!(Hash::from_str(&h.to_string()).unwrap(), h);
    assert_eq!(h.as_bytes(), &h.0);
    let upper = h.to_string().to_uppercase();
    assert!(Hash::from_str(&upper).is_err(), "uppercase hex is rejected");
    assert!(Hash::from_str(&h.to_string()[..62]).is_err(), "short");
    assert!(Hash::from_str(&format!("{h}00")).is_err(), "long");
    assert!(
        Hash::from_str(&format!("{}g", &h.to_string()[..63])).is_err(),
        "non-hex"
    );
    let json = serde_json::to_string(&h).unwrap();
    assert_eq!(json, format!("\"{h}\""));
    assert_eq!(serde_json::from_str::<Hash>(&json).unwrap(), h);
    assert!(serde_json::from_str::<Hash>(&format!("\"{upper}\"")).is_err());
}

#[test]
fn b64_url_unpadded() {
    assert_eq!(b64::url_encode(&[0xfb, 0xff]), "-_8");
    assert_eq!(b64::url_decode("-_8").unwrap(), vec![0xfb, 0xff]);
    assert!(b64::url_decode("-_8=").is_err(), "padding not allowed");
    assert!(
        b64::url_decode("+/8").is_err(),
        "standard alphabet not allowed"
    );
    assert!(b64::url_decode("-_9").is_err(), "non-zero trailing bits");
}

#[test]
fn b64_std_padded() {
    assert_eq!(b64::std_encode(&[0xfb, 0xff]), "+/8=");
    assert!(b64::std_decode("+/8").is_err(), "padding required");
    assert_eq!(b64::std_decode("+/8=").unwrap(), vec![0xfb, 0xff]);
    assert!(b64::std_decode("-_8=").is_err(), "url alphabet not allowed");
    assert!(b64::std_decode("+/9=").is_err(), "non-zero trailing bits");
    assert!(b64::std_decode("+/8==").is_err(), "extra padding");
    assert_eq!(b64::std_decode("").unwrap(), Vec::<u8>::new());
}

#[test]
fn ulid_shape() {
    let a = new_ulid();
    let b = new_ulid();
    for u in [&a, &b] {
        assert_eq!(u.len(), 26);
        assert!(
            u.bytes()
                .all(|c| c.is_ascii_digit() || (c.is_ascii_uppercase() && !b"ILOU".contains(&c))),
            "{u} is not Crockford base32"
        );
    }
    assert_ne!(a, b);
}

#[test]
fn b64_std_complete_group_has_no_padding() {
    assert_eq!(b64::std_encode(&[1, 2, 3]), "AQID");
    assert_eq!(b64::std_decode("AQID").unwrap(), vec![1, 2, 3]);
    assert!(b64::std_decode("AQID=").is_err());
    assert_eq!(b64::std_encode(&[1]), "AQ==");
    assert!(b64::std_decode("AQ=").is_err());
}
