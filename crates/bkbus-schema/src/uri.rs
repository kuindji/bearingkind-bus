//! `bundle:` URIs: reference syntax, RFC 3986 §5.2 resolution restricted to
//! the `bundle:` scheme, percent-decoding, RFC 6901 pointers and the
//! canonical key encoding of amendment 0004 (decision 3).

use crate::SchemaError;

/// A location in the resource map: a raw (decoded) bundle path and a decoded
/// JSON pointer.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Loc {
    pub(crate) path: String,
    pub(crate) pointer: Vec<String>,
}

impl Loc {
    pub(crate) fn root(path: &str) -> Loc {
        Loc {
            path: path.to_owned(),
            pointer: Vec::new(),
        }
    }

    /// The location one token further down.
    #[allow(dead_code)] // used by validate (Task 3)
    pub(crate) fn child(&self, token: &str) -> Loc {
        let mut pointer = self.pointer.clone();
        pointer.push(token.to_owned());
        Loc {
            path: self.path.clone(),
            pointer,
        }
    }
}

fn is_unreserved(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~')
}

fn is_sub_delim(b: u8) -> bool {
    matches!(
        b,
        b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'='
    )
}

/// Bytes a key keeps as they are: unreserved, sub-delims, `:`, `@` and `/`.
fn is_key_safe(b: u8) -> bool {
    is_unreserved(b) || is_sub_delim(b) || matches!(b, b':' | b'@' | b'/')
}

/// Percent-encodes every byte outside the key-safe set, with uppercase hex.
pub(crate) fn encode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for &b in raw.as_bytes() {
        if is_key_safe(b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// RFC 6901 escaping of one pointer token.
fn escape_token(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

/// The canonical key: `bundle:/<encoded path>#<encoded pointer>`.
pub(crate) fn key(loc: &Loc) -> String {
    let mut out = String::from("bundle:/");
    out.push_str(&encode(&loc.path));
    out.push('#');
    for token in &loc.pointer {
        out.push('/');
        out.push_str(&encode(&escape_token(token)));
    }
    out
}

/// Parses the URI `insert` takes: `bundle:/` followed by a raw path.
pub(crate) fn parse_insert_uri(uri: &str) -> Result<String, SchemaError> {
    match uri.strip_prefix("bundle:/") {
        Some(rest) if !rest.starts_with('/') && !rest.is_empty() => Ok(rest.to_owned()),
        _ => Err(SchemaError::BadUri(uri.to_owned())),
    }
}

/// Checks RFC 3986 URI-reference syntax at the character level: every byte
/// is allowed somewhere in a URI reference, every `%` starts a valid escape,
/// and there is at most one `#`.
fn check_syntax(reference: &str) -> Result<(), SchemaError> {
    let bad = || SchemaError::BadUri(reference.to_owned());
    let bytes = reference.as_bytes();
    let mut i = 0;
    let mut hashes = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%' {
            let ok = i + 2 < bytes.len()
                && bytes[i + 1].is_ascii_hexdigit()
                && bytes[i + 2].is_ascii_hexdigit();
            if !ok {
                return Err(bad());
            }
            i += 3;
            continue;
        }
        if b == b'#' {
            hashes += 1;
        } else if !(is_key_safe(b) || b == b'?') {
            return Err(bad());
        }
        i += 1;
    }
    if hashes > 1 {
        return Err(bad());
    }
    Ok(())
}

/// Decodes `%XX` escapes. The result must be UTF-8.
fn percent_decode(s: &str, reference: &str) -> Result<String, SchemaError> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).expect("checked ASCII hex");
            out.push(u8::from_str_radix(hex, 16).expect("checked hex digits"));
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| SchemaError::BadUri(reference.to_owned()))
}

/// RFC 3986 §5.2.4.
fn remove_dot_segments(input: &str) -> String {
    let mut input = input.to_owned();
    let mut output = String::new();
    while !input.is_empty() {
        if let Some(rest) = input.strip_prefix("../") {
            input = rest.to_owned();
        } else if let Some(rest) = input.strip_prefix("./") {
            input = rest.to_owned();
        } else if input.starts_with("/./") {
            input = input[2..].to_owned();
        } else if input == "/." {
            input = "/".to_owned();
        } else if input.starts_with("/../") || input == "/.." {
            input = if input == "/.." {
                "/".to_owned()
            } else {
                input[3..].to_owned()
            };
            match output.rfind('/') {
                Some(pos) => output.truncate(pos),
                None => output.clear(),
            }
        } else if input == "." || input == ".." {
            input.clear();
        } else {
            let start = usize::from(input.starts_with('/'));
            let end = input[start..].find('/').map_or(input.len(), |p| p + start);
            output.push_str(&input[..end]);
            input = input[end..].to_owned();
        }
    }
    output
}

/// Whether `s` starts with an RFC 3986 scheme followed by `:`.
fn scheme_of(s: &str) -> Option<&str> {
    let colon = s.find(':')?;
    let scheme = &s[..colon];
    let mut chars = scheme.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        Some(scheme)
    } else {
        None
    }
}

/// Parses an RFC 6901 pointer (already percent-decoded) into tokens.
fn parse_pointer(p: &str, reference: &str, at: &str) -> Result<Vec<String>, SchemaError> {
    if p.is_empty() {
        return Ok(Vec::new());
    }
    let Some(rest) = p.strip_prefix('/') else {
        // A plain-name fragment (`#foo`) would need `$anchor`, which v1 rejects.
        return Err(SchemaError::BadRefTarget {
            reference: reference.to_owned(),
            at: at.to_owned(),
        });
    };
    rest.split('/')
        .map(|t| {
            let mut out = String::with_capacity(t.len());
            let mut chars = t.chars();
            while let Some(c) = chars.next() {
                if c == '~' {
                    match chars.next() {
                        Some('0') => out.push('~'),
                        Some('1') => out.push('/'),
                        _ => return Err(SchemaError::BadUri(reference.to_owned())),
                    }
                } else {
                    out.push(c);
                }
            }
            Ok(out)
        })
        .collect()
}

/// Resolves `reference` against `base` (RFC 3986 §5.2 on the encoded forms,
/// then percent-decoding of path and fragment, then RFC 6901 parsing).
pub(crate) fn resolve_ref(base: &Loc, reference: &str) -> Result<Loc, SchemaError> {
    check_syntax(reference)?;
    let remote = || SchemaError::RemoteRef(reference.to_owned());
    let (before, fragment) = match reference.split_once('#') {
        Some((b, f)) => (b, f),
        None => (reference, ""),
    };
    if before.contains('?') {
        return Err(SchemaError::BadUri(reference.to_owned()));
    }
    let path = if let Some(scheme) = scheme_of(before) {
        if !scheme.eq_ignore_ascii_case("bundle") {
            return Err(remote());
        }
        let rest = &before[scheme.len() + 1..];
        if rest.starts_with("//") {
            return Err(remote());
        }
        if !rest.starts_with('/') {
            return Err(SchemaError::BadUri(reference.to_owned()));
        }
        remove_dot_segments(rest)
    } else if before.starts_with("//") {
        return Err(remote());
    } else if before.is_empty() {
        format!("/{}", encode(&base.path))
    } else if before.starts_with('/') {
        remove_dot_segments(before)
    } else {
        // RFC 3986 §4.2 path-noscheme: a relative path's first segment has no `:`.
        if before
            .split('/')
            .next()
            .is_some_and(|seg| seg.contains(':'))
        {
            return Err(SchemaError::BadUri(reference.to_owned()));
        }
        let base_path = format!("/{}", encode(&base.path));
        let dir = &base_path[..=base_path.rfind('/').expect("starts with /")];
        remove_dot_segments(&format!("{dir}{before}"))
    };
    // One path per target (amendment 0004): no encoded separator, and no dot
    // segment that decoding would reveal.
    if path.to_ascii_uppercase().contains("%2F") {
        return Err(SchemaError::BadUri(reference.to_owned()));
    }
    let raw_path = percent_decode(path.strip_prefix('/').unwrap_or(&path), reference)?;
    if raw_path.split('/').any(|seg| seg == "." || seg == "..") {
        return Err(SchemaError::BadUri(reference.to_owned()));
    }
    let at = key(base);
    let pointer = parse_pointer(&percent_decode(fragment, reference)?, reference, &at)?;
    Ok(Loc {
        path: raw_path,
        pointer,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Loc {
        Loc::root("schemas/task.json")
    }

    fn tokens(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn relative_and_absolute_refs() {
        let l = resolve_ref(&base(), "common.json#/$defs/id").unwrap();
        assert_eq!(l.path, "schemas/common.json");
        assert_eq!(l.pointer, tokens(&["$defs", "id"]));
        assert_eq!(
            resolve_ref(&base(), "/schemas/x.json").unwrap().path,
            "schemas/x.json"
        );
        let l = resolve_ref(&base(), "#/a~1b").unwrap();
        assert_eq!(l.path, "schemas/task.json");
        assert_eq!(l.pointer, tokens(&["a/b"]));
        assert_eq!(
            resolve_ref(&base(), "../top.json").unwrap().path,
            "top.json"
        );
        assert_eq!(
            resolve_ref(&base(), "#/a%20b").unwrap().pointer,
            tokens(&["a b"])
        );
        assert_eq!(
            resolve_ref(&base(), "bundle:/x/./y/../z.json#").unwrap(),
            Loc::root("x/z.json")
        );
        assert_eq!(resolve_ref(&base(), "#").unwrap(), base());
        assert_eq!(resolve_ref(&base(), "").unwrap(), base());
    }

    #[test]
    fn remote_ref_rejected() {
        for r in [
            "https://example.com/s.json",
            "bundle://host/x",
            "urn:x",
            "other:/x",
            "//host/x",
        ] {
            assert_eq!(
                resolve_ref(&base(), r),
                Err(SchemaError::RemoteRef(r.to_owned())),
                "{r}"
            );
        }
    }

    #[test]
    fn bad_reference_syntax() {
        for r in [
            "#/a b",
            "#/é",
            "a%2",
            "a%zz.json",
            "a#b#c",
            "x.json?q=1",
            "bundle:x.json",
            "#/~2",
        ] {
            assert_eq!(
                resolve_ref(&base(), r),
                Err(SchemaError::BadUri(r.to_owned())),
                "{r}"
            );
        }
        assert!(matches!(
            resolve_ref(&base(), "#foo"),
            Err(SchemaError::BadRefTarget { .. })
        ));
    }

    #[test]
    fn key_format() {
        assert_eq!(key(&Loc::root("s.json")), "bundle:/s.json#");
        assert_eq!(
            key(&Loc {
                path: "s.json".into(),
                pointer: tokens(&["properties", "a/b"])
            }),
            "bundle:/s.json#/properties/a~1b"
        );
        for (t, k) in [
            ("a b", "a%20b"),
            ("50%", "50%25"),
            ("é", "%C3%A9"),
            ("$ref", "$ref"),
            ("a~b", "a~0b"),
            ("q?#", "q%3F%23"),
        ] {
            assert_eq!(
                key(&Loc {
                    path: "s.json".into(),
                    pointer: vec![t.into()]
                }),
                format!("bundle:/s.json#/{k}")
            );
        }
        assert_eq!(
            key(&Loc::root("schemas/a b é.json")),
            "bundle:/schemas/a%20b%20%C3%A9.json#"
        );
    }

    #[test]
    fn decoding_comes_before_pointer_unescaping() {
        for r in ["#/~1", "#/%7E1"] {
            let l = resolve_ref(&base(), r).unwrap();
            assert_eq!(l.pointer, tokens(&["/"]), "{r}");
            assert_eq!(key(&l), "bundle:/schemas/task.json#/~1");
        }
    }

    #[test]
    fn encoded_base_path_resolves_relative_refs() {
        // A raw `%` or space in the base path is encoded before merging.
        let b = Loc::root("dir 1/50%.json");
        assert_eq!(resolve_ref(&b, "x.json").unwrap().path, "dir 1/x.json");
        assert_eq!(resolve_ref(&b, "#/a").unwrap().path, "dir 1/50%.json");
    }

    #[test]
    fn lookup_rules() {
        for r in [
            "x.json?rev=1",
            "dir%2Fx.json",
            "dir%2fx.json",
            "a/%2E%2E/x.json",
            "%2e/x.json",
        ] {
            assert_eq!(
                resolve_ref(&base(), r),
                Err(SchemaError::BadUri(r.to_owned())),
                "{r}"
            );
        }
        // path-noscheme: `1:x.json` is not a relative reference; these are.
        assert_eq!(
            resolve_ref(&base(), "1:x.json"),
            Err(SchemaError::BadUri("1:x.json".into()))
        );
        assert_eq!(
            resolve_ref(&base(), "./1:x.json").unwrap(),
            Loc::root("schemas/1:x.json")
        );
        assert_eq!(
            resolve_ref(&base(), "1%3Ax.json").unwrap(),
            Loc::root("schemas/1:x.json")
        );
        // A literal `%` in a file name is encoded in its key and in references to it.
        let lit = Loc::root("schemas/a%20b.json");
        assert_eq!(key(&lit), "bundle:/schemas/a%2520b.json#");
        assert_eq!(resolve_ref(&base(), "a%2520b.json").unwrap(), lit);
        assert_eq!(
            resolve_ref(&base(), "a%20b.json").unwrap(),
            Loc::root("schemas/a b.json")
        );
    }

    #[test]
    fn insert_uri() {
        assert_eq!(
            parse_insert_uri("bundle:/schemas/a b.json").unwrap(),
            "schemas/a b.json"
        );
        for u in ["file:/x", "bundle://h/x", "bundle:/", "bundle:x"] {
            assert_eq!(
                parse_insert_uri(u),
                Err(SchemaError::BadUri(u.to_owned())),
                "{u}"
            );
        }
    }
}
