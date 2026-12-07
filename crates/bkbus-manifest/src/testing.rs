//! Fixture loaders (feature `testing`) for the shared fixtures under
//! `conformance/fixtures/`, following the bundle rules of its README:
//! a participant's bundle is the files under `schemas/`, at `schemas/<file>`;
//! an automation's bundle is every regular file in its directory except
//! `expected.json`, `Cargo.toml`, `Cargo.lock` and anything under `src/` or
//! `target/`. They panic on any problem: they are for tests only.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::bundle::{Bundle, BundleLimits};

const EXCLUDED_FILES: [&str; 3] = ["expected.json", "Cargo.toml", "Cargo.lock"];
const EXCLUDED_DIRS: [&str; 2] = ["src", "target"];

/// `conformance/fixtures` of this repository.
pub fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/fixtures")
}

/// Regular files under `dir`, recursively, keyed by `/`-separated relative
/// path. `skip(key, is_dir)` leaves an entry out before it is read or entered.
fn walk(dir: &Path, rel: &str, out: &mut BTreeMap<String, Vec<u8>>, skip: &dyn Fn(&str, bool) -> bool) {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()))
        .map(|e| e.unwrap().file_name().into_string().expect("fixture names are UTF-8"))
        .collect();
    names.sort();
    for name in names {
        let path = dir.join(&name);
        let key = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        let meta = std::fs::symlink_metadata(&path).unwrap();
        if skip(&key, meta.is_dir()) {
            continue;
        }
        assert!(!meta.file_type().is_symlink(), "fixture symlink {}", path.display());
        if meta.is_dir() {
            walk(&path, &key, out, skip);
        } else if meta.is_file() {
            out.insert(key, std::fs::read(&path).unwrap());
        }
    }
}

/// `participants/<name>/manifest.json`, parsed, and the bundle of its `schemas/`.
pub fn participant_fixture(name: &str) -> (Value, Bundle) {
    let dir = fixtures_dir().join("participants").join(name);
    let manifest = bkbus_json::parse_bytes(&std::fs::read(dir.join("manifest.json")).unwrap())
        .unwrap_or_else(|e| panic!("participants/{name}/manifest.json: {e}"));
    let mut files = BTreeMap::new();
    let schemas = dir.join("schemas");
    if schemas.is_dir() {
        walk(&schemas, "schemas", &mut files, &|_, _| false);
    }
    let bundle = Bundle::from_files(files, &BundleLimits::default()).unwrap();
    (manifest, bundle)
}

/// The bundle of `automations/<name>/` by the fixture bundle rule.
pub fn automation_fixture(name: &str) -> Bundle {
    let dir = fixtures_dir().join("automations").join(name);
    let mut files = BTreeMap::new();
    // Top-level exclusions apply before reading, so a crate's build output is never walked.
    walk(&dir, "", &mut files, &|key, is_dir| {
        !key.contains('/') && if is_dir { EXCLUDED_DIRS.contains(&key) } else { EXCLUDED_FILES.contains(&key) }
    });
    Bundle::from_files(files, &BundleLimits::default()).unwrap()
}
