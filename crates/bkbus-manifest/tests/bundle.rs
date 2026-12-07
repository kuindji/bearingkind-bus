use std::collections::BTreeMap;
use std::io::{Cursor, Write};

use bkbus_json::{canonical, sha256};
use bkbus_manifest::*;
use bkbus_proto::ErrorCode;
use serde_json::json;
use zip::CompressionMethod;
use zip::write::{FullFileOptions, SimpleFileOptions, ZipWriter};

fn opts(m: CompressionMethod) -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(m)
}

/// A zip of `(name, bytes)` entries, all with one compression method.
fn zip_of(entries: &[(&str, &[u8])], m: CompressionMethod) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        w.start_file(*name, opts(m)).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// Replaces every occurrence of `from` with `to` (same length) in the raw
/// archive, which rewrites names in both the local and the central headers.
fn patch(mut bytes: Vec<u8>, from: &[u8], to: &[u8]) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let mut n = 0;
    let mut i = 0;
    while i + from.len() <= bytes.len() {
        if &bytes[i..i + from.len()] == from {
            bytes[i..i + from.len()].copy_from_slice(to);
            n += 1;
            i += from.len();
        } else {
            i += 1;
        }
    }
    assert!(n >= 2, "expected the name in both headers");
    bytes
}

/// Overwrites the uncompressed size of every entry, in local headers
/// (signature PK\x03\x04, size at +22) and central headers (PK\x01\x02, +24).
fn lie_about_sizes(mut bytes: Vec<u8>, size: u32) -> Vec<u8> {
    let mut i = 0;
    while i + 4 <= bytes.len() {
        let off = match &bytes[i..i + 4] {
            [0x50, 0x4b, 0x03, 0x04] => Some(22),
            [0x50, 0x4b, 0x01, 0x02] => Some(24),
            _ => None,
        };
        if let Some(off) = off {
            bytes[i + off..i + off + 4].copy_from_slice(&size.to_le_bytes());
        }
        i += 1;
    }
    bytes
}

fn rejected(r: Result<Bundle, bkbus_proto::BusError>) -> String {
    let e = r.expect_err("must be rejected");
    assert_eq!(e.code, ErrorCode::InvalidBundle, "{e}");
    e.message.unwrap_or_default()
}

fn from_zip(bytes: &[u8]) -> Result<Bundle, bkbus_proto::BusError> {
    Bundle::from_zip(bytes, &BundleLimits::default())
}

const A: &[u8] = br#"{"a":1}"#;
const C: &[u8] = b"export default {};\n";

#[test]
fn bundle_hash_matches_definition() {
    let b = from_zip(&zip_of(&[("b/c.js", C), ("a.json", A)], CompressionMethod::Deflated)).unwrap();
    let want = sha256(
        canonical(&json!([["a.json", sha256(A).to_string()], ["b/c.js", sha256(C).to_string()]])).as_bytes(),
    );
    assert_eq!(b.hash(), want);
    // The same case `hash.py --self-test` computes.
    assert_eq!(b.hash().to_string(), "afb57fd71cc185aca44e8197978f3790a7c0264acf02bb043692e22c21061a55");
}

#[test]
fn bundle_hash_independent_of_archive() {
    let stored = from_zip(&zip_of(&[("a.json", A), ("b/c.js", C)], CompressionMethod::Stored)).unwrap();
    let deflated = from_zip(&zip_of(&[("b/c.js", C), ("a.json", A)], CompressionMethod::Deflated)).unwrap();
    assert_eq!(stored.hash(), deflated.hash());
    assert_eq!(stored, deflated);
    let files = BTreeMap::from([("a.json".to_owned(), A.to_vec()), ("b/c.js".to_owned(), C.to_vec())]);
    assert_eq!(Bundle::from_files(files, &BundleLimits::default()).unwrap().hash(), stored.hash());
    assert_eq!(stored.get("b/c.js"), Some(C));
}

#[test]
fn bundle_hash_sorts_by_utf8_bytes() {
    // U+FF61 sorts before U+1F600 in UTF-8 bytes, after it in UTF-16 units.
    let hi = format!("{}.json", char::from_u32(0xFF61).unwrap());
    let astral = format!("{}.json", char::from_u32(0x1F600).unwrap());
    let files = BTreeMap::from([(astral.clone(), b"x".to_vec()), (hi.clone(), b"y".to_vec())]);
    let b = Bundle::from_files(files, &BundleLimits::default()).unwrap();
    let want = sha256(
        canonical(&json!([[hi, sha256(b"y").to_string()], [astral, sha256(b"x").to_string()]])).as_bytes(),
    );
    assert_eq!(b.hash(), want);
}

#[test]
fn empty_bundle_hash_is_hash_of_empty_array() {
    assert_eq!(empty_bundle_hash(), sha256(b"[]"));
    assert_eq!(empty_bundle_hash().to_string(), "4f53cda18c2baa0c0354bb5f9a3ecbe5ed12ab4d8e11ba873c2f11161202b945");
    assert_eq!(from_zip(&zip_of(&[], CompressionMethod::Stored)).unwrap().hash(), empty_bundle_hash());
}

#[test]
fn zip_dotdot_rejected() {
    let z = patch(zip_of(&[("a/xx/b.js", C)], CompressionMethod::Stored), b"a/xx/b.js", b"a/../b.js");
    rejected(from_zip(&z));
    let z = patch(zip_of(&[("x/./b.js", C)], CompressionMethod::Stored), b"x/./b.js", b"x/./b.js");
    rejected(from_zip(&z));
}

#[test]
fn zip_absolute_rejected() {
    let z = patch(zip_of(&[("Xabs.js", C)], CompressionMethod::Stored), b"Xabs.js", b"/abs.js");
    rejected(from_zip(&z));
}

#[test]
fn zip_backslash_rejected() {
    let z = patch(zip_of(&[("a#..#b", C)], CompressionMethod::Stored), b"a#..#b", b"a\\..\\b");
    rejected(from_zip(&z));
}

#[test]
fn zip_symlink_rejected() {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    w.start_file("a.js", opts(CompressionMethod::Stored)).unwrap();
    w.write_all(C).unwrap();
    w.add_symlink("link.js", "/etc/passwd", opts(CompressionMethod::Stored)).unwrap();
    let z = w.finish().unwrap().into_inner();
    let msg = rejected(from_zip(&z));
    assert!(msg.contains("link.js"), "{msg}");
}

#[test]
fn zip_duplicate_rejected() {
    let z = patch(zip_of(&[("a.json", A), ("b.json", A)], CompressionMethod::Stored), b"b.json", b"a.json");
    rejected(from_zip(&z));
}

#[test]
fn zip_case_variants_allowed() {
    let b = from_zip(&zip_of(&[("A.json", A), ("a.json", C)], CompressionMethod::Stored)).unwrap();
    assert_eq!(b.files().len(), 2);
    assert_eq!(b.get("A.json"), Some(A));
}

#[test]
fn zip_directory_entries_skipped() {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    w.add_directory("schemas/", opts(CompressionMethod::Stored)).unwrap();
    w.start_file("schemas/a.json", opts(CompressionMethod::Stored)).unwrap();
    w.write_all(A).unwrap();
    let b = from_zip(&w.finish().unwrap().into_inner()).unwrap();
    assert_eq!(b.files().keys().collect::<Vec<_>>(), vec!["schemas/a.json"]);
}

#[test]
fn zip_257_entries_rejected() {
    let names: Vec<String> = (0..257).map(|i| format!("f{i}.txt")).collect();
    let entries: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), b"x".as_slice())).collect();
    rejected(from_zip(&zip_of(&entries, CompressionMethod::Stored)));
    assert!(from_zip(&zip_of(&entries[..256], CompressionMethod::Stored)).is_ok());
}

#[test]
fn zip_lying_sizes_stopped() {
    let big = vec![0u8; 5 << 20];
    let z = zip_of(&[("big.bin", &big)], CompressionMethod::Deflated);
    assert!(z.len() < 1 << 20);
    let msg = rejected(from_zip(&lie_about_sizes(z, 1024)));
    assert!(!msg.is_empty());
}

#[test]
fn zip_declared_over_4mib_rejected() {
    let big = vec![0u8; (4 << 20) + 1];
    let msg = rejected(from_zip(&zip_of(&[("big.bin", &big)], CompressionMethod::Deflated)));
    assert!(msg.contains("declare"), "{msg}");
    let at_limit = vec![0u8; 4 << 20];
    assert!(from_zip(&zip_of(&[("big.bin", &at_limit)], CompressionMethod::Deflated)).is_ok());
}

#[test]
fn zip_directory_entries_count_and_are_checked() {
    // 255 directories and one file fit; 256 directories and one file do not (§9.5 counts entries).
    let build = |dirs: usize| {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..dirs {
            w.add_directory(format!("d{i}/"), opts(CompressionMethod::Stored)).unwrap();
        }
        w.start_file("a.json", opts(CompressionMethod::Stored)).unwrap();
        w.write_all(A).unwrap();
        w.finish().unwrap().into_inner()
    };
    assert!(from_zip(&build(255)).is_ok());
    let msg = rejected(from_zip(&build(256)));
    assert!(msg.contains("257 entries"), "{msg}");
    // A directory entry's path must stay inside the bundle too.
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    w.add_directory("xx/", opts(CompressionMethod::Stored)).unwrap();
    let z = patch(w.finish().unwrap().into_inner(), b"xx/", b"../");
    rejected(from_zip(&z));
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    w.add_directory("ab/", opts(CompressionMethod::Stored)).unwrap();
    let z = patch(w.finish().unwrap().into_inner(), b"ab/", b"ab\\");
    rejected(from_zip(&z));
}

#[test]
fn zip_directory_markers_are_plain() {
    // A slash-suffixed entry with symlink mode is not a directory marker.
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    w.add_symlink("x/", "/etc", opts(CompressionMethod::Stored)).unwrap();
    let msg = rejected(from_zip(&w.finish().unwrap().into_inner()));
    assert!(msg.contains("not a plain directory entry"), "{msg}");
    // A file `a` and a directory entry `a/` cannot both exist.
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    w.start_file("a", opts(CompressionMethod::Stored)).unwrap();
    w.write_all(A).unwrap();
    w.add_directory("a/", opts(CompressionMethod::Stored)).unwrap();
    let msg = rejected(from_zip(&w.finish().unwrap().into_inner()));
    assert!(msg.contains("both a file and a directory"), "{msg}");
    // ... nor a deeper directory entry `a/b/`.
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    w.start_file("a", opts(CompressionMethod::Stored)).unwrap();
    w.write_all(A).unwrap();
    w.add_directory("a/b/", opts(CompressionMethod::Stored)).unwrap();
    let msg = rejected(from_zip(&w.finish().unwrap().into_inner()));
    assert!(msg.contains("both a file and a directory"), "{msg}");
    // A directory entry holds no data, even when its header says size 0:
    // a deflated "d/" with data, its uncompressed size rewritten to 0, gets
    // past the header checks and is caught by the read.
    let mut lied = lie_about_sizes(zip_of(&[("d/", b"xxxxxxxx")], CompressionMethod::Deflated), 0);
    // Directory mode in the central header's external attributes (PK\x01\x02, +38, high 16 bits).
    let c = lied.windows(4).position(|w| w == [0x50, 0x4b, 0x01, 0x02]).unwrap();
    lied[c + 38..c + 42].copy_from_slice(&(0o040755u32 << 16).to_le_bytes());
    let msg = rejected(from_zip(&lied));
    assert!(msg.contains("holds data") || msg.contains("larger than its declared"), "the read must catch it: {msg}");
}

/// CRC-32 (IEEE), as the Info-ZIP Unicode Path field records it.
fn crc32(bytes: &[u8]) -> u32 {
    let mut c = !0u32;
    for b in bytes {
        c ^= u32::from(*b);
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

#[test]
fn zip_unicode_path_field_refused() {
    // A CP437 header name ("caf\x82.txt") with a matching Unicode Path field
    // ("café.txt") in both headers: the reader would report the UTF-8 name.
    let header = b"caf\x82.txt";
    let mut field = vec![1u8];
    field.extend_from_slice(&crc32(header).to_le_bytes());
    field.extend_from_slice("café.txt".as_bytes());
    let mut options = FullFileOptions::default();
    options.add_extra_field(0x7075, field, false).unwrap();
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    w.start_file("cafX.txt", options).unwrap();
    w.write_all(b"x").unwrap();
    let bytes = patch(w.finish().unwrap().into_inner(), b"cafX.txt", header);
    let msg = rejected(from_zip(&bytes));
    assert!(msg.contains("Unicode Path"), "{msg}");
    // Even a field that only repeats a UTF-8 name is refused.
    let mut field = vec![1u8];
    field.extend_from_slice(&crc32(b"a.txt").to_le_bytes());
    field.extend_from_slice(b"a.txt");
    let mut options = FullFileOptions::default();
    options.add_extra_field(0x7075, field, false).unwrap();
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    w.start_file("a.txt", options).unwrap();
    w.write_all(b"x").unwrap();
    assert!(rejected(from_zip(&w.finish().unwrap().into_inner())).contains("Unicode Path"));
}

#[test]
fn zip_local_and_central_names_must_agree() {
    // Rename only the first occurrence (the local header): the central directory still says a.json.
    let mut z = zip_of(&[("a.json", A)], CompressionMethod::Stored);
    let i = z.windows(6).position(|w| w == b"a.json").unwrap();
    z[i..i + 6].copy_from_slice(b"b.json");
    let msg = rejected(from_zip(&z));
    assert!(msg.contains("inconsistent"), "{msg}");
}

#[test]
fn zip_over_2mib_rejected() {
    // Incompressible bytes, stored: the archive itself exceeds 2 MiB.
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    let noise: Vec<u8> = (0..(2 << 20) + 1024)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect();
    let z = zip_of(&[("noise.bin", &noise)], CompressionMethod::Stored);
    assert!(z.len() > 2 << 20);
    let msg = rejected(from_zip(&z));
    assert!(msg.contains("archive"), "{msg}");
}

#[test]
fn manifest_prefix_rejected() {
    let files = BTreeMap::from([(".manifest/x.json".to_owned(), A.to_vec())]);
    rejected(Bundle::from_files(files, &BundleLimits::default()));
    rejected(from_zip(&zip_of(&[(".manifest/x.json", A)], CompressionMethod::Stored)));
    // `.manifest` alone, and a name that merely starts with it, are not the reserved prefix.
    let files = BTreeMap::from([(".manifest".to_owned(), A.to_vec()), (".manifests/x".to_owned(), A.to_vec())]);
    assert!(Bundle::from_files(files, &BundleLimits::default()).is_ok());
}

#[test]
fn from_files_applies_path_rules() {
    for bad in ["", "/a", "a\\b", "a//b", "a/", "./a", "a/..", "a\u{0}b", "a\nb"] {
        let files = BTreeMap::from([(bad.to_owned(), A.to_vec())]);
        rejected(Bundle::from_files(files, &BundleLimits::default()));
    }
    let files = BTreeMap::from([("a".to_owned(), A.to_vec()), ("a/b".to_owned(), A.to_vec())]);
    let msg = rejected(Bundle::from_files(files, &BundleLimits::default()));
    assert!(msg.contains("both a file and a directory"), "{msg}");
    let many: BTreeMap<String, Vec<u8>> = (0..257).map(|i| (format!("f{i}"), vec![])).collect();
    rejected(Bundle::from_files(many, &BundleLimits::default()));
    let big = BTreeMap::from([("a".to_owned(), vec![0u8; 3 << 20]), ("b".to_owned(), vec![0u8; 2 << 20])]);
    rejected(Bundle::from_files(big, &BundleLimits::default()));
}

#[test]
fn zip_non_utf8_name_rejected() {
    let z = patch(zip_of(&[("aXb.js", C)], CompressionMethod::Stored), b"aXb.js", b"a\xffb.js");
    rejected(from_zip(&z));
}

#[cfg(feature = "testing")]
#[test]
fn fixture_loaders_follow_bundle_rules() {
    use bkbus_manifest::testing::*;
    let (m, b) = participant_fixture("gmailtray-starred");
    assert_eq!(m["id"], json!("com.bearingkind.gmailtray"));
    assert_eq!(
        b.files().keys().collect::<Vec<_>>(),
        vec!["schemas/mail.received.json", "schemas/mail.starred.json"]
    );
    let a = automation_fixture("lupe-mail-js");
    assert_eq!(a.files().keys().collect::<Vec<_>>(), vec!["automation.json", "index.js"]);
}
