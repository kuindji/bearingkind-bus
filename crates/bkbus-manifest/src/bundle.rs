//! Bundles (§9.5): a set of files by path, from a zip archive or from files,
//! with the §9.5 limits and path rules, and the bundle hash.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use bkbus_json::{Hash, canonical, sha256};
use bkbus_proto::{BusError, ErrorCode};
use serde_json::Value;

use crate::ident::shown;

/// The §9.5 limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BundleLimits {
    /// The archive's own length.
    pub max_compressed: u64,
    /// The files' total length, declared and actual.
    pub max_expanded: u64,
    /// Archive entries, directory entries included (§9.5); for `from_files`, files.
    pub max_entries: usize,
}

impl Default for BundleLimits {
    fn default() -> Self {
        BundleLimits { max_compressed: 2 << 20, max_expanded: 4 << 20, max_entries: 256 }
    }
}

/// The files of a bundle, by path. Paths sort in UTF-8 byte order (`String`'s order).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bundle {
    files: BTreeMap<String, Vec<u8>>,
}

fn invalid(msg: impl Into<String>) -> BusError {
    BusError::new(ErrorCode::InvalidBundle, msg)
}

const S_IFMT: u32 = 0o170000;
const S_IFREG: u32 = 0o100000;
const S_IFDIR: u32 = 0o040000;

/// The path rules of §9.5 and 00: UTF-8 (the caller has a `&str`), no
/// leading `/`, no `\`, no empty, `.` or `..` segment, not under
/// `.manifest/`, and no control character.
fn check_path(path: &str) -> Result<(), BusError> {
    let bad = |why: &str| Err(invalid(format!("bundle path {}: {why}", shown(path))));
    if path.is_empty() {
        return bad("empty");
    }
    if path.starts_with('/') {
        return bad("absolute");
    }
    if path.contains('\\') {
        return bad("contains a backslash");
    }
    if path.chars().any(char::is_control) {
        return bad("contains a control character");
    }
    for seg in path.split('/') {
        match seg {
            "" => return bad("has an empty segment"),
            "." | ".." => return bad("has a `.` or `..` segment"),
            _ => {}
        }
    }
    if path.starts_with(".manifest/") {
        return bad("`.manifest/` is reserved for inline schemas (§6.4)");
    }
    Ok(())
}

impl Bundle {
    /// Reads a zip archive under the §9.5 limits: the archive length, then the
    /// central directory (entry count, declared expanded total, paths, entry
    /// types, duplicates), then each file while counting the bytes actually
    /// produced, stopping past `max_expanded`.
    pub fn from_zip(bytes: &[u8], limits: &BundleLimits) -> Result<Bundle, BusError> {
        if bytes.len() as u64 > limits.max_compressed {
            return Err(invalid(format!(
                "the archive is {} bytes; the limit is {}",
                bytes.len(),
                limits.max_compressed
            )));
        }
        let mut archive =
            zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| invalid(format!("not a zip archive: {e}")))?;
        if archive.has_duplicate_names() {
            return Err(invalid("the archive has duplicate entries"));
        }
        // §9.5 counts entries, directory entries included.
        if archive.len() > limits.max_entries {
            return Err(invalid(format!("{} entries; the limit is {}", archive.len(), limits.max_entries)));
        }
        // Every local header must agree with its central-directory entry, so
        // the names checked and hashed below are the archive's only names.
        archive.validate_header_consistency().map_err(|e| invalid(format!("inconsistent archive: {e}")))?;

        // Pass 1: the central directory only, nothing decompressed.
        let mut entries: Vec<(usize, String, u64)> = Vec::new();
        let mut dirs: Vec<(usize, String)> = Vec::new();
        let mut declared: u64 = 0;
        for i in 0..archive.len() {
            let f = archive.by_index_raw(i).map_err(|e| invalid(format!("entry {i}: {e}")))?;
            // An Info-ZIP Unicode Path field makes the reader replace the
            // header's name with the field's, so `name_raw` would no longer be
            // the header's bytes: a CP437 name could pass the UTF-8 check
            // below. Bundle paths are UTF-8 in the header itself (spec-gaps
            // #68), so the field is refused, whatever it says. Local and
            // central headers agree on it (checked above).
            if f.extra_data_fields().any(|x| matches!(x, zip::ExtraField::UnicodePath(_))) {
                return Err(invalid(format!("entry {i}: a Unicode Path extra field (bundle paths are UTF-8 in the header)")));
            }
            let name = std::str::from_utf8(f.name_raw())
                .map_err(|_| invalid(format!("entry {i}: the path is not UTF-8")))?
                .to_owned();
            if f.encrypted() {
                return Err(invalid(format!("bundle path {}: encrypted", shown(&name))));
            }
            let kind = f.unix_mode().map_or(0, |m| m & S_IFMT);
            if f.is_dir() {
                // A directory entry adds no file, but it is an entry like any
                // other (§9.5): one trailing `/`, a path inside the bundle, no
                // data, and a directory or unspecified type, never a symlink.
                let Some(dir) = name.strip_suffix('/') else {
                    return Err(invalid(format!("bundle path {}: a directory entry ends in `/`", shown(&name))));
                };
                check_path(dir)?;
                if (kind != 0 && kind != S_IFDIR) || f.size() != 0 {
                    return Err(invalid(format!("bundle path {}: not a plain directory entry", shown(&name))));
                }
                dirs.push((i, dir.to_owned()));
                continue;
            }
            check_path(&name)?;
            if kind != 0 && kind != S_IFREG {
                return Err(invalid(format!("bundle path {}: not a regular file (a symlink?)", shown(&name))));
            }
            declared = declared.saturating_add(f.size());
            if declared > limits.max_expanded {
                return Err(invalid(format!("the files declare more than {} bytes", limits.max_expanded)));
            }
            entries.push((i, name, f.size()));
        }

        // Pass 2: extract, counting the bytes actually written.
        let mut files = BTreeMap::new();
        let mut total: u64 = 0;
        for (i, path, size) in entries {
            let f = archive.by_index(i).map_err(|e| invalid(format!("bundle path {}: {e}", shown(&path))))?;
            let remaining = limits.max_expanded - total;
            let mut data = Vec::with_capacity(size.min(remaining) as usize);
            f.take(remaining + 1)
                .read_to_end(&mut data)
                .map_err(|e| invalid(format!("bundle path {}: {e}", shown(&path))))?;
            total += data.len() as u64;
            if total > limits.max_expanded {
                return Err(invalid(format!("the files expand to more than {} bytes", limits.max_expanded)));
            }
            if data.len() as u64 != size {
                return Err(invalid(format!(
                    "bundle path {}: {} bytes, but the directory declares {size}",
                    shown(&path),
                    data.len()
                )));
            }
            if files.insert(path.clone(), data).is_some() {
                return Err(invalid(format!("bundle path {}: duplicate entry", shown(&path))));
            }
        }
        // A directory marker produces no data, whatever its header says.
        for (i, dir) in &dirs {
            let f = archive.by_index(*i).map_err(|e| invalid(format!("bundle path {}: {e}", shown(dir))))?;
            let mut probe = Vec::new();
            f.take(1).read_to_end(&mut probe).map_err(|e| invalid(format!("bundle path {}: {e}", shown(dir))))?;
            if !probe.is_empty() {
                return Err(invalid(format!("bundle path {}: a directory entry holds data", shown(dir))));
            }
        }
        let dirs: Vec<String> = dirs.into_iter().map(|(_, d)| d).collect();
        Bundle::checked(files, &dirs)
    }

    /// The same path rules and size limits, for files that come without an
    /// archive (an automation directory, the Owner UI, tests).
    pub fn from_files(files: BTreeMap<String, Vec<u8>>, limits: &BundleLimits) -> Result<Bundle, BusError> {
        if files.len() > limits.max_entries {
            return Err(invalid(format!("more than {} files", limits.max_entries)));
        }
        let mut total: u64 = 0;
        for (path, data) in &files {
            check_path(path)?;
            total = total.saturating_add(data.len() as u64);
        }
        if total > limits.max_expanded {
            return Err(invalid(format!("the files hold more than {} bytes", limits.max_expanded)));
        }
        Bundle::checked(files, &[])
    }

    /// Rules over the whole set: no path is both a file and a directory
    /// (`a` and `a/b`, or a file `a` and a directory entry `a/` or `a/b/`), so
    /// every bundle can be written out as a directory.
    fn checked(files: BTreeMap<String, Vec<u8>>, dirs: &[String]) -> Result<Bundle, BusError> {
        let clash = |dir: &str| invalid(format!("bundle path {} is both a file and a directory", shown(dir)));
        for d in dirs {
            if files.contains_key(d) {
                return Err(clash(d));
            }
        }
        for path in files.keys().chain(dirs) {
            for (i, _) in path.match_indices('/') {
                if files.contains_key(&path[..i]) {
                    return Err(clash(&path[..i]));
                }
            }
        }
        Ok(Bundle { files })
    }

    /// The §9.5 bundle hash: SHA-256 over JCS of `[[path, lowercase hex
    /// SHA-256(file)], …]`, sorted by path in UTF-8 byte order.
    pub fn hash(&self) -> Hash {
        let pairs: Vec<Value> = self
            .files
            .iter()
            .map(|(p, b)| Value::Array(vec![Value::String(p.clone()), Value::String(sha256(b).to_string())]))
            .collect();
        sha256(canonical(&Value::Array(pairs)).as_bytes())
    }

    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(Vec::as_slice)
    }

    pub fn files(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.files
    }
}

/// The hash of a bundle with no files, `sha256("[]")`.
pub fn empty_bundle_hash() -> Hash {
    Bundle::default().hash()
}
