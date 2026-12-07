//! RFC 8785 (JSON Canonicalization Scheme) serialization.

use serde_json::{Number, Value};

/// Serializes `v` in RFC 8785 canonical form.
///
/// Values from [`crate::parse`] are within the profile. A value built in
/// memory should pass [`crate::check_value`] first: this function trusts that
/// numbers are finite and that nesting is bounded.
pub fn canonical(v: &Value) -> String {
    let mut out = String::new();
    write_value(v, &mut out, Order::Utf16);
    out
}

/// Byte length of `canonical(v)`, for size limits.
///
/// The length does not depend on member order, so nothing is sorted or
/// written: the work is linear in the length.
pub fn serialized_len(v: &Value) -> usize {
    match v {
        Value::Null | Value::Bool(true) => 4,
        Value::Bool(false) => 5,
        Value::Number(n) => number_len(n),
        Value::String(s) => string_len(s),
        Value::Array(items) => {
            2 + items.len().saturating_sub(1) + items.iter().map(serialized_len).sum::<usize>()
        }
        Value::Object(map) => {
            2 + map.len().saturating_sub(1)
                + map
                    .iter()
                    .map(|(k, v)| string_len(k) + 1 + serialized_len(v))
                    .sum::<usize>()
        }
    }
}

/// A string that two profile values share exactly when they are equal by
/// value (numbers by their value, objects whatever their member order), built
/// in work linear in the value's length.
///
/// It is the canonical form with members in the map's own order, which is
/// sorted by UTF-8 bytes (`serde_json` without `preserve_order`), so no
/// comparison sort runs. Should a map not iterate sorted, it is sorted by
/// UTF-8 bytes instead.
pub fn equality_key(v: &Value) -> String {
    let mut out = String::with_capacity(serialized_len(v));
    write_value(v, &mut out, Order::Utf8);
    out
}

/// The member order of a serialization.
#[derive(Clone, Copy)]
enum Order {
    /// RFC 8785 §3.2.3: by UTF-16 code units.
    Utf16,
    /// By UTF-8 bytes, the map's iteration order.
    Utf8,
}

fn write_value(v: &Value, out: &mut String, order: Order) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => write_number(n, out),
        Value::String(s) => write_string(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(item, out, order);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            match order {
                // §3.2.3: member names sorted by their UTF-16 code units.
                Order::Utf16 => {
                    entries.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
                }
                // Checking consecutive names reads each at most once.
                Order::Utf8 => {
                    if !entries.windows(2).all(|w| w[0].0 < w[1].0) {
                        entries.sort_by(|a, b| a.0.cmp(b.0));
                    }
                }
            }
            out.push('{');
            for (i, (key, item)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(key, out);
                out.push(':');
                write_value(item, out, order);
            }
            out.push('}');
        }
    }
}

/// §3.2.2.3: the ECMAScript `Number.prototype.toString` form.
fn write_number(n: &Number, out: &mut String) {
    if let Some(i) = n.as_i64() {
        out.push_str(&i.to_string());
    } else if let Some(u) = n.as_u64() {
        out.push_str(&u.to_string());
    } else if let Some(f) = n.as_f64() {
        // `format_finite` prints -0 as "0", as ECMAScript does.
        out.push_str(ryu_js::Buffer::new().format_finite(f));
    }
}

/// Byte length of `write_number(n)`.
fn number_len(n: &Number) -> usize {
    let digits = |u: u64| u.checked_ilog10().map_or(1, |d| d as usize + 1);
    if let Some(i) = n.as_i64() {
        usize::from(i < 0) + digits(i.unsigned_abs())
    } else if let Some(u) = n.as_u64() {
        digits(u)
    } else if let Some(f) = n.as_f64() {
        ryu_js::Buffer::new().format_finite(f).len()
    } else {
        0
    }
}

/// Byte length of `write_string(s)`.
fn string_len(s: &str) -> usize {
    2 + s
        .bytes()
        .map(|b| match b {
            b'"' | b'\\' | 0x08 | 0x0C | b'\n' | b'\r' | b'\t' => 2,
            b if b < 0x20 => 6,
            _ => 1,
        })
        .sum::<usize>()
}

/// §3.2.2.2: escape `"`, `\` and U+0000–U+001F (short forms where JSON has
/// them, else lowercase `\u00xx`); everything else is written literally.
fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                const HEX: &[u8; 16] = b"0123456789abcdef";
                let b = c as u8;
                out.push('\\');
                out.push('u');
                out.push('0');
                out.push('0');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0xf) as usize] as char);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
