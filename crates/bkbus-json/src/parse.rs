//! Strict scanner for the Appendix B JSON profile (I-JSON, RFC 7493).
//!
//! The standard parsers drop duplicate names and round large integers
//! silently, so the rules are checked here on the tokens exactly as written:
//! duplicate member names after unescaping, lone surrogates, noncharacters,
//! numbers by value, and nesting depth.

use serde_json::{Map, Number, Value};

/// Parser nesting limit for arrays and objects (amendment 0005). The
/// TypeScript SDK uses the same value.
pub const MAX_DEPTH: usize = 128;

/// Nesting limit for data that has no schema and is stored and handed back
/// inside a message: KV values and notification `data` (amendment 0005).
/// It keeps every message that carries such data within [`MAX_DEPTH`]. The
/// write paths check it with [`depth`].
pub const MAX_DATA_DEPTH: usize = 64;

/// Largest integer magnitude the profile allows: 2^53 − 1.
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
#[error("{kind} at {path:?}")]
pub struct JsonError {
    pub kind: JsonErrorKind,
    /// RFC 6901 pointer of the value being parsed when the error occurred;
    /// `""` at the root and for `InvalidUtf8` and `Base64`.
    pub path: String,
}

#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum JsonErrorKind {
    #[error("syntax error at byte {offset}: {msg}")]
    Syntax { offset: usize, msg: &'static str },
    #[error("duplicate member name {key:?}")]
    DuplicateKey { key: String },
    #[error("lone surrogate escape at byte {offset}")]
    LoneSurrogate { offset: usize },
    #[error("noncharacter at byte {offset}")]
    Noncharacter { offset: usize },
    #[error("invalid UTF-8")]
    InvalidUtf8,
    #[error("number out of the profile's range at byte {offset}")]
    NumberRange { offset: usize },
    #[error("nesting deeper than {MAX_DEPTH} levels")]
    TooDeep,
    #[error("invalid base64")]
    Base64,
}

impl JsonError {
    pub(crate) fn root(kind: JsonErrorKind) -> Self {
        JsonError {
            kind,
            path: String::new(),
        }
    }
}

/// Parses one JSON text under the profile.
pub fn parse(text: &str) -> Result<Value, JsonError> {
    let mut p = Parser {
        src: text,
        bytes: text.as_bytes(),
        pos: 0,
        path: Vec::new(),
    };
    p.skip_ws();
    let v = p.value(0)?;
    p.skip_ws();
    if p.pos != p.bytes.len() {
        return Err(p.syntax("trailing characters after the value"));
    }
    Ok(v)
}

/// Checks UTF-8, then parses. A byte order mark is not whitespace and is rejected.
pub fn parse_bytes(bytes: &[u8]) -> Result<Value, JsonError> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| JsonError::root(JsonErrorKind::InvalidUtf8))?;
    parse(text)
}

/// Applies the profile to a value built in memory: noncharacters in member
/// names and strings, numbers by value, and nesting depth.
pub fn check_value(v: &Value) -> Result<(), JsonError> {
    let mut path = Vec::new();
    check_inner(v, 0, &mut path)
}

/// Nesting depth as amendment 0005 counts it: the outermost array or object
/// is level 1, each array or object inside another adds one, scalars add none.
pub fn depth(v: &Value) -> usize {
    match v {
        Value::Array(items) => 1 + items.iter().map(depth).max().unwrap_or(0),
        Value::Object(map) => 1 + map.values().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

fn check_inner(v: &Value, depth: usize, path: &mut Vec<String>) -> Result<(), JsonError> {
    let err = |kind, path: &Vec<String>| JsonError {
        kind,
        path: pointer(path),
    };
    match v {
        Value::Null | Value::Bool(_) => Ok(()),
        Value::Number(n) => {
            if number_in_profile(n) {
                Ok(())
            } else {
                Err(err(JsonErrorKind::NumberRange { offset: 0 }, path))
            }
        }
        Value::String(s) => match first_noncharacter(s) {
            Some(offset) => Err(err(JsonErrorKind::Noncharacter { offset }, path)),
            None => Ok(()),
        },
        Value::Array(items) => {
            if depth + 1 > MAX_DEPTH {
                return Err(err(JsonErrorKind::TooDeep, path));
            }
            for (i, item) in items.iter().enumerate() {
                path.push(i.to_string());
                check_inner(item, depth + 1, path)?;
                path.pop();
            }
            Ok(())
        }
        Value::Object(map) => {
            if depth + 1 > MAX_DEPTH {
                return Err(err(JsonErrorKind::TooDeep, path));
            }
            for (key, item) in map {
                path.push(key.clone());
                if let Some(offset) = first_noncharacter(key) {
                    return Err(err(JsonErrorKind::Noncharacter { offset }, path));
                }
                check_inner(item, depth + 1, path)?;
                path.pop();
            }
            Ok(())
        }
    }
}

fn number_in_profile(n: &Number) -> bool {
    if let Some(i) = n.as_i64() {
        return (i as i128).abs() <= MAX_SAFE_INTEGER as i128;
    }
    if n.as_u64().is_some() {
        // Not representable as i64, so above 2^63 − 1.
        return false;
    }
    match n.as_f64() {
        Some(f) => f.is_finite() && !(f.fract() == 0.0 && f.abs() > MAX_SAFE_INTEGER),
        None => false,
    }
}

/// RFC 7493 §2.1: U+FDD0–U+FDEF and every code point ending in FFFE or FFFF.
pub(crate) fn is_noncharacter(c: u32) -> bool {
    (0xFDD0..=0xFDEF).contains(&c) || (c & 0xFFFE) == 0xFFFE
}

fn first_noncharacter(s: &str) -> Option<usize> {
    s.char_indices()
        .find(|(_, c)| is_noncharacter(*c as u32))
        .map(|(i, _)| i)
}

/// RFC 6901: `~` becomes `~0` and `/` becomes `~1`.
fn pointer(path: &[String]) -> String {
    let mut out = String::new();
    for seg in path {
        out.push('/');
        for c in seg.chars() {
            match c {
                '~' => out.push_str("~0"),
                '/' => out.push_str("~1"),
                c => out.push(c),
            }
        }
    }
    out
}

struct Parser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    /// Pointer segments of the value being parsed.
    path: Vec<String>,
}

impl Parser<'_> {
    fn error(&self, kind: JsonErrorKind) -> JsonError {
        JsonError {
            kind,
            path: pointer(&self.path),
        }
    }

    fn syntax(&self, msg: &'static str) -> JsonError {
        self.error(JsonErrorKind::Syntax {
            offset: self.pos,
            msg,
        })
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.peek() {
            self.pos += 1;
        }
    }

    fn expect_literal(&mut self, lit: &'static str, v: Value) -> Result<Value, JsonError> {
        if self.bytes[self.pos..].starts_with(lit.as_bytes()) {
            self.pos += lit.len();
            Ok(v)
        } else {
            Err(self.syntax("invalid literal"))
        }
    }

    /// `depth` is the number of containers around this value.
    fn value(&mut self, depth: usize) -> Result<Value, JsonError> {
        match self.peek() {
            None => Err(self.syntax("unexpected end of input")),
            Some(b'{') => self.object(depth + 1),
            Some(b'[') => self.array(depth + 1),
            Some(b'"') => Ok(Value::String(self.string()?)),
            Some(b't') => self.expect_literal("true", Value::Bool(true)),
            Some(b'f') => self.expect_literal("false", Value::Bool(false)),
            Some(b'n') => self.expect_literal("null", Value::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.syntax("unexpected character")),
        }
    }

    fn array(&mut self, depth: usize) -> Result<Value, JsonError> {
        if depth > MAX_DEPTH {
            return Err(self.error(JsonErrorKind::TooDeep));
        }
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Value::Array(items));
        }
        loop {
            self.path.push(items.len().to_string());
            self.skip_ws();
            items.push(self.value(depth)?);
            self.path.pop();
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Value::Array(items));
                }
                _ => return Err(self.syntax("expected ',' or ']'")),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, JsonError> {
        if depth > MAX_DEPTH {
            return Err(self.error(JsonErrorKind::TooDeep));
        }
        self.pos += 1; // '{'
        let mut map = Map::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Value::Object(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.syntax("expected a member name"));
            }
            let key = self.string()?;
            self.path.push(key.clone());
            if map.contains_key(&key) {
                return Err(self.error(JsonErrorKind::DuplicateKey { key }));
            }
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.syntax("expected ':'"));
            }
            self.pos += 1;
            self.skip_ws();
            let v = self.value(depth)?;
            self.path.pop();
            map.insert(key, v);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Value::Object(map));
                }
                _ => return Err(self.syntax("expected ',' or '}'")),
            }
        }
    }

    /// Reads four hex digits after a `\u`, with `self.pos` on the first digit.
    fn hex4(&mut self) -> Result<u32, JsonError> {
        let digits = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| self.syntax("truncated unicode escape"))?;
        let mut v = 0u32;
        for &d in digits {
            let n = (d as char)
                .to_digit(16)
                .ok_or_else(|| self.syntax("invalid unicode escape"))?;
            v = v * 16 + n;
        }
        self.pos += 4;
        Ok(v)
    }

    /// Reads a string token, with `self.pos` on the opening quote, and returns
    /// its decoded value.
    fn string(&mut self) -> Result<String, JsonError> {
        self.pos += 1; // '"'
        let mut out = String::new();
        loop {
            // Copy a run of plain characters in one step.
            let start = self.pos;
            while let Some(b) = self.peek() {
                if b == b'"' || b == b'\\' || b < 0x20 {
                    break;
                }
                self.pos += 1;
            }
            if self.pos > start {
                let run = &self.src[start..self.pos];
                if let Some(off) = first_noncharacter(run) {
                    return Err(self.error(JsonErrorKind::Noncharacter {
                        offset: start + off,
                    }));
                }
                out.push_str(run);
            }
            match self.peek() {
                None => return Err(self.syntax("unterminated string")),
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some(b'\\') => self.escape(&mut out)?,
                Some(_) => return Err(self.syntax("control character in string")),
            }
        }
    }

    /// Decodes one escape, with `self.pos` on the backslash.
    fn escape(&mut self, out: &mut String) -> Result<(), JsonError> {
        let at = self.pos;
        self.pos += 1;
        let c = match self.peek() {
            Some(b'"') => '"',
            Some(b'\\') => '\\',
            Some(b'/') => '/',
            Some(b'b') => '\u{8}',
            Some(b'f') => '\u{c}',
            Some(b'n') => '\n',
            Some(b'r') => '\r',
            Some(b't') => '\t',
            Some(b'u') => {
                self.pos += 1;
                let hi = self.hex4()?;
                let cp = if (0xD800..0xDC00).contains(&hi) {
                    // A high surrogate must be followed at once by an escaped low one.
                    let lone = JsonErrorKind::LoneSurrogate { offset: at };
                    if !self.bytes[self.pos..].starts_with(b"\\u") {
                        return Err(self.error(lone));
                    }
                    self.pos += 2;
                    let lo = self.hex4()?;
                    if !(0xDC00..0xE000).contains(&lo) {
                        return Err(self.error(lone));
                    }
                    0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
                } else if (0xDC00..0xE000).contains(&hi) {
                    return Err(self.error(JsonErrorKind::LoneSurrogate { offset: at }));
                } else {
                    hi
                };
                if is_noncharacter(cp) {
                    return Err(self.error(JsonErrorKind::Noncharacter { offset: at }));
                }
                // Surrogates were handled above, so this is a scalar value.
                out.push(char::from_u32(cp).expect("scalar value"));
                return Ok(());
            }
            _ => return Err(self.syntax("invalid escape")),
        };
        self.pos += 1;
        out.push(c);
        Ok(())
    }

    /// Reads a number token (RFC 8259 grammar) and judges it by value.
    fn number(&mut self) -> Result<Value, JsonError> {
        let start = self.pos;
        let digits = |p: &mut Self| {
            let s = p.pos;
            while let Some(b'0'..=b'9') = p.peek() {
                p.pos += 1;
            }
            p.pos - s
        };
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if let Some(b'0'..=b'9') = self.peek() {
                    return Err(self.syntax("leading zero"));
                }
            }
            Some(b'1'..=b'9') => {
                digits(self);
            }
            _ => return Err(self.syntax("expected a digit")),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if digits(self) == 0 {
                return Err(self.syntax("expected a digit after '.'"));
            }
        }
        if let Some(b'e' | b'E') = self.peek() {
            self.pos += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.pos += 1;
            }
            if digits(self) == 0 {
                return Err(self.syntax("expected a digit in the exponent"));
            }
        }
        let token = &self.src[start..self.pos];
        let range = || self.error(JsonErrorKind::NumberRange { offset: start });
        // Rust's float parsing is correctly rounded, so this is the value the
        // token denotes as a binary64.
        let v: f64 = token.parse().map_err(|_| range())?;
        if !v.is_finite() {
            return Err(range());
        }
        if v.fract() == 0.0 {
            if v.abs() > MAX_SAFE_INTEGER {
                return Err(range());
            }
            // Exact: |v| ≤ 2^53 − 1. `-0` becomes the integer 0.
            return Ok(Value::Number(Number::from(v as i64)));
        }
        Ok(Value::Number(Number::from_f64(v).ok_or_else(range)?))
    }
}
