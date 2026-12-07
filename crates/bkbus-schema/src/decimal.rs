//! Exact `multipleOf` (amendment 0004, decision 5): `x` is a multiple of `m`
//! when `x / m` is an integer, computed on the shortest decimal forms of the
//! two binary64 values, which are their RFC 8785 serializations.

use serde_json::{Number, Value};

/// A decimal `c · 10^e` with `c` holding at most 17 significant digits and
/// no trailing zeros.
#[derive(Debug, PartialEq, Eq)]
struct Decimal {
    c: u64,
    e: i32,
}

/// Parses an RFC 8785 number form (`-0.3`, `1e-7`, `1e+21`, `123`).
fn parse(form: &str) -> Decimal {
    let form = form.strip_prefix('-').unwrap_or(form);
    let (mantissa, exp) = match form.split_once('e') {
        Some((m, e)) => (
            m,
            e.trim_start_matches('+')
                .parse::<i32>()
                .expect("RFC 8785 exponent"),
        ),
        None => (form, 0),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{int}{frac}");
    let digits = digits.trim_start_matches('0');
    let significant = digits.trim_end_matches('0');
    // Trailing zeros move into the exponent before parsing, so an integer
    // form such as `100000000000000000000` still fits.
    let e = exp - frac.len() as i32 + (digits.len() - significant.len()) as i32;
    match significant.parse::<u64>() {
        Ok(c) => Decimal { c, e },
        Err(_) => Decimal { c: 0, e: 0 },
    }
}

fn form(n: &Number) -> String {
    bkbus_json::canonical(&Value::Number(n.clone()))
}

/// `10^k mod m`, by square-and-multiply in `u128`.
fn pow10_mod(mut k: u32, m: u128) -> u128 {
    let mut result = 1 % m;
    let mut base = 10 % m;
    while k > 0 {
        if k & 1 == 1 {
            result = result * base % m;
        }
        base = base * base % m;
        k >>= 1;
    }
    result
}

/// Whether `x` is a multiple of `m` (`m > 0`, guaranteed at registration).
/// The sign of `x` is ignored.
pub(crate) fn multiple_of(x: &Number, m: &Number) -> bool {
    let x = parse(&form(x));
    let m = parse(&form(m));
    if x.c == 0 {
        return true;
    }
    let (cx, cm) = (u128::from(x.c), u128::from(m.c));
    if x.e >= m.e {
        // x / m = cx · 10^(ex − em) / cm.
        let k = (x.e - m.e) as u32;
        ((cx % cm) * pow10_mod(k, cm)).is_multiple_of(cm)
    } else {
        // x / m = cx / (cm · 10^(em − ex)); cx < 10^17, so a larger gap
        // cannot divide it.
        let k = (m.e - x.e) as u32;
        if k > 17 {
            return false;
        }
        let d = cm * 10u128.pow(k);
        cx.is_multiple_of(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str) -> Number {
        match bkbus_json::parse(s).unwrap() {
            Value::Number(n) => n,
            v => panic!("{v}"),
        }
    }

    #[test]
    fn parses_canonical_forms() {
        assert_eq!(parse("0.1"), Decimal { c: 1, e: -1 });
        assert_eq!(
            parse("-0.30000000000000004"),
            Decimal {
                c: 30000000000000004,
                e: -17
            }
        );
        assert_eq!(parse("1e-7"), Decimal { c: 1, e: -7 });
        assert_eq!(parse("1e+21"), Decimal { c: 1, e: 21 });
        assert_eq!(parse("1200"), Decimal { c: 12, e: 2 });
        assert_eq!(parse("0"), Decimal { c: 0, e: 0 });
        assert_eq!(parse("100000000000000000000"), Decimal { c: 1, e: 20 });
    }

    #[test]
    fn multiples() {
        let yes = [
            ("0.3", "0.1"),
            ("0.7", "0.1"),
            ("1", "0.1"),
            ("-0.3", "0.1"),
            ("0", "0.1"),
            ("4.5", "1.5"),
            ("9007199254740990", "3"),
            ("0.1", "1e-308"),
            ("1e-7", "1e-8"),
            ("1", "1e-30"),
        ];
        let no = [
            ("0.35", "0.1"),
            ("0.30000000000000004", "0.1"),
            ("7.5", "2"),
            ("10", "3"),
            ("1e-30", "1"),
        ];
        for (x, m) in yes {
            assert!(multiple_of(&n(x), &n(m)), "{x} / {m}");
        }
        for (x, m) in no {
            assert!(!multiple_of(&n(x), &n(m)), "{x} / {m}");
        }
    }
}
