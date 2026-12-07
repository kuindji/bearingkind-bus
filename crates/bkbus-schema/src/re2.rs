//! The regular-expression dialect of §6.4 (amendment 0004): a subset of RE2
//! syntax with RE2 matching semantics.
//!
//! One recursive-descent parser checks the subset, computes the pattern's
//! weight and RE2's nested-repetition product, and writes an equivalent
//! pattern for Rust's `regex` crate. Rust's parser only ever sees syntax both
//! engines read the same way: Perl classes are written out as ASCII bracket
//! classes, `\b`/`\B` become ASCII boundaries, `\p{^X}` becomes `\P{X}`, and
//! every literal is escaped where Rust gives it a meaning RE2 does not.

/// Per-pattern weight limit.
pub(crate) const MAX_PATTERN_WEIGHT: u64 = 1_000;
/// Weight limit for all patterns of one `compile`.
pub(crate) const MAX_SCHEMA_WEIGHT: u64 = 10_000;
/// RE2's limit on repetition counts and on their product along a nesting.
const MAX_REPEAT: u64 = 1_000;
/// Weight of a Unicode class `\p…`/`\P…`.
const UNICODE_CLASS_WEIGHT: u64 = 64;

/// The Unicode classes the subset allows: general categories and `Any`.
const CATEGORIES: &[&str] = &[
    "Any", "C", "Cc", "Cf", "Co", "Cs", "L", "Ll", "Lm", "Lo", "Lt", "Lu", "M", "Mc", "Me", "Mn",
    "N", "Nd", "Nl", "No", "P", "Pc", "Pd", "Pe", "Pf", "Pi", "Po", "Ps", "S", "Sc", "Sk", "Sm",
    "So", "Z", "Zl", "Zp", "Zs",
];

/// POSIX class names RE2 and Rust share (both ASCII-only).
const POSIX: &[&str] = &[
    "alnum", "alpha", "ascii", "blank", "cntrl", "digit", "graph", "lower", "print", "punct",
    "space", "upper", "word", "xdigit",
];

const DIGIT: &str = "0-9";
const SPACE: &str = "\\t\\n\\x0C\\r ";
const WORD: &str = "0-9A-Za-z_";

/// A checked pattern: the Rust translation and its weight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Translated {
    pub(crate) rust: String,
    pub(crate) weight: u64,
}

pub(crate) fn translate(pattern: &str) -> Result<Translated, String> {
    let mut p = Parser {
        chars: pattern.chars().collect(),
        pos: 0,
        out: String::new(),
        names: Vec::new(),
    };
    let (weight, product) = p.alternation()?;
    if p.pos < p.chars.len() {
        return Err(format!("unmatched `{}` at {}", p.chars[p.pos], p.pos));
    }
    if product > MAX_REPEAT {
        return Err(format!(
            "nested repetition counts multiply to {product}, above {MAX_REPEAT}"
        ));
    }
    if weight > MAX_PATTERN_WEIGHT {
        return Err(format!(
            "pattern weight {weight} exceeds {MAX_PATTERN_WEIGHT}"
        ));
    }
    Ok(Translated {
        rust: p.out,
        weight,
    })
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    out: String,
    names: Vec<String>,
}

/// A parsed construct: its weight, and the largest product of counted
/// repetition bounds along any nesting inside it (a bound of 0 counts as 1,
/// as in RE2).
type Sized = (u64, u64);

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, off: usize) -> Option<char> {
        self.chars.get(self.pos + off).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn err<T>(&self, what: &str) -> Result<T, String> {
        Err(format!("{what} at {}", self.pos))
    }

    /// `alt := concat ('|' concat)*`
    fn alternation(&mut self) -> Result<Sized, String> {
        let (mut weight, mut product) = self.concat()?;
        while self.eat('|') {
            self.out.push('|');
            let (w, p) = self.concat()?;
            weight = weight.saturating_add(w);
            product = product.max(p);
        }
        Ok((weight, product))
    }

    /// `concat := (atom quantifier?)*`
    fn concat(&mut self) -> Result<Sized, String> {
        let (mut weight, mut product) = (0u64, 1u64);
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            if self.quantifier_ahead() {
                return self.err("repetition with nothing to repeat");
            }
            let atom = self.atom()?;
            let (w, p) = self.quantifier(atom)?;
            weight = weight.saturating_add(w);
            product = product.max(p);
        }
        Ok((weight, product))
    }

    fn quantifier_ahead(&self) -> bool {
        matches!(self.peek(), Some('*' | '+' | '?')) || self.parse_counts(self.pos).is_some()
    }

    /// Parses `{n}`, `{n,}` or `{n,m}` at `at` (no leading zeros, RE2):
    /// returns (min, max, end position).
    fn parse_counts(&self, at: usize) -> Option<(u64, Option<u64>, usize)> {
        if self.chars.get(at) != Some(&'{') {
            return None;
        }
        let (n, i) = self.number(at + 1)?;
        match self.chars.get(i) {
            Some('}') => Some((n, Some(n), i + 1)),
            Some(',') if self.chars.get(i + 1) == Some(&'}') => Some((n, None, i + 2)),
            Some(',') => {
                let (m, next) = self.number(i + 1)?;
                (self.chars.get(next) == Some(&'}')).then_some((n, Some(m), next + 1))
            }
            _ => None,
        }
    }

    fn number(&self, mut i: usize) -> Option<(u64, usize)> {
        let start = i;
        while self.chars.get(i).is_some_and(char::is_ascii_digit) {
            i += 1;
        }
        let digits: String = self.chars[start..i].iter().collect();
        if digits.is_empty() || (digits.len() > 1 && digits.starts_with('0')) || digits.len() > 9 {
            return None;
        }
        Some((digits.parse().ok()?, i))
    }

    /// An optional quantifier after an atom.
    fn quantifier(&mut self, (w, p): Sized) -> Result<Sized, String> {
        let sized = match self.peek() {
            Some(c @ ('*' | '+' | '?')) => {
                self.pos += 1;
                self.out.push(c);
                (w, p)
            }
            Some('{') => match self.parse_counts(self.pos) {
                Some((n, m, end)) => {
                    if n > MAX_REPEAT || m.is_some_and(|m| m > MAX_REPEAT) {
                        return self.err("repetition count above 1000");
                    }
                    if m.is_some_and(|m| m < n) {
                        return self.err("repetition {n,m} with m < n");
                    }
                    let bound = m.unwrap_or(n);
                    let text: String = self.chars[self.pos..end].iter().collect();
                    self.out.push_str(&text);
                    self.pos = end;
                    (w.saturating_mul(bound), p.saturating_mul(bound.max(1)))
                }
                None => return self.err("`{` that does not begin a counted repetition"),
            },
            _ => return Ok((w, p)),
        };
        if self.eat('?') {
            self.out.push('?');
        }
        if self.quantifier_ahead() {
            return self.err("stacked repetition operators");
        }
        Ok(sized)
    }

    fn atom(&mut self) -> Result<Sized, String> {
        let c = self.peek().expect("caller checked");
        match c {
            '(' => self.group(),
            '[' => {
                self.pos += 1;
                Ok((self.class()?, 1))
            }
            '.' | '^' | '$' => {
                self.pos += 1;
                self.out.push(c);
                Ok((1, 1))
            }
            '\\' => Ok((self.escape_outside()?, 1)),
            '{' => self.err("`{` that does not begin a counted repetition"),
            _ => {
                self.pos += 1;
                push_literal(&mut self.out, c);
                Ok((1, 1))
            }
        }
    }

    fn group(&mut self) -> Result<Sized, String> {
        self.pos += 1; // `(`
        if self.eat('?') {
            match self.peek() {
                Some('P') if self.peek_at(1) == Some('<') => {
                    self.pos += 2;
                    self.group_name()?;
                }
                Some('<') if !matches!(self.peek_at(1), Some('=' | '!')) => {
                    self.pos += 1;
                    self.group_name()?;
                }
                _ => {
                    // Flags: `(?flags)` or `(?flags:…)`, flags from `imsU`, one `-`.
                    let mut flags = String::new();
                    loop {
                        match self.peek() {
                            Some(f @ ('i' | 'm' | 's' | 'U')) if !flags.contains(f) => {
                                flags.push(f)
                            }
                            Some('-') if !flags.contains('-') => flags.push('-'),
                            Some(':') | Some(')') => break,
                            _ => return self.err("unsupported group syntax or flag"),
                        }
                        self.pos += 1;
                    }
                    if flags.ends_with('-') {
                        return self.err("bad flags");
                    }
                    if self.eat(')') {
                        if flags.is_empty() {
                            return self.err("empty flags");
                        }
                        self.out.push_str(&format!("(?{flags})"));
                        return Ok((0, 1));
                    }
                    self.pos += 1; // `:`
                    self.out.push_str(&format!("(?{flags}:"));
                }
            }
        } else {
            self.out.push('(');
        }
        let inner = self.alternation()?;
        if !self.eat(')') {
            return self.err("missing `)`");
        }
        self.out.push(')');
        Ok(inner)
    }

    fn group_name(&mut self) -> Result<(), String> {
        let mut name = String::new();
        while let Some(c) = self.peek() {
            if c == '>' {
                break;
            }
            name.push(c);
            self.pos += 1;
        }
        if !self.eat('>') {
            return self.err("unterminated group name");
        }
        let mut chars = name.chars();
        let ok = chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !ok {
            return self.err("a group name starts with an ASCII letter or `_` and holds only letters, digits and `_`");
        }
        if self.names.contains(&name) {
            return self.err("duplicate group name");
        }
        self.out.push_str(&format!("(?P<{name}>"));
        self.names.push(name);
        Ok(())
    }

    /// An escape outside a bracket class.
    fn escape_outside(&mut self) -> Result<u64, String> {
        self.pos += 1;
        let Some(c) = self.peek() else {
            return self.err("trailing `\\`");
        };
        self.pos += 1;
        match c {
            'd' => self.out.push_str(&format!("[{DIGIT}]")),
            'D' => self.out.push_str(&format!("[^{DIGIT}]")),
            's' => self.out.push_str(&format!("[{SPACE}]")),
            'S' => self.out.push_str(&format!("[^{SPACE}]")),
            'w' => self.out.push_str(&format!("[{WORD}]")),
            'W' => self.out.push_str(&format!("[^{WORD}]")),
            'b' | 'B' => {
                if self.peek() == Some('{') {
                    return self.err("`\\b{…}` is not RE2 syntax");
                }
                self.out.push_str(&format!("(?-u:\\{c})"));
            }
            'A' | 'z' => self.out.push_str(&format!("\\{c}")),
            'p' | 'P' => {
                self.unicode_class(c == 'P')?;
                return Ok(UNICODE_CLASS_WEIGHT);
            }
            _ => {
                let lit = self.escaped_char(c)?;
                push_literal(&mut self.out, lit);
            }
        }
        Ok(1)
    }

    /// A literal escape (shared by both contexts): control escapes, `\x`,
    /// and escaped ASCII punctuation.
    fn escaped_char(&mut self, c: char) -> Result<char, String> {
        Ok(match c {
            'a' => '\u{7}',
            'f' => '\u{C}',
            't' => '\t',
            'n' => '\n',
            'r' => '\r',
            'v' => '\u{B}',
            'x' => return self.hex_escape(),
            'C' => return self.err("`\\C` is left out of the v1 dialect"),
            'Q' | 'E' => return self.err("`\\Q…\\E` is left out of the v1 dialect"),
            '0'..='9' => return self.err("octal escapes and backreferences are not allowed"),
            '<' | '>' => return self.err("`\\<` and `\\>` are not RE2 syntax"),
            c if c.is_ascii_punctuation() || c == ' ' => c,
            _ => return self.err("unknown escape"),
        })
    }

    fn hex_escape(&mut self) -> Result<char, String> {
        let digits: String = if self.eat('{') {
            let mut d = String::new();
            while let Some(c) = self.peek() {
                if c == '}' {
                    break;
                }
                d.push(c);
                self.pos += 1;
            }
            if !self.eat('}') || d.is_empty() || d.len() > 8 {
                return self.err("bad `\\x{…}` escape");
            }
            d
        } else {
            let d: String = self.chars.iter().skip(self.pos).take(2).collect();
            if d.chars().count() != 2 {
                return self.err("`\\x` takes two hex digits");
            }
            self.pos += 2;
            d
        };
        if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
            return self.err("bad hex escape");
        }
        let v = u32::from_str_radix(&digits, 16)
            .map_err(|_| format!("bad hex escape at {}", self.pos))?;
        char::from_u32(v).ok_or_else(|| {
            format!(
                "`\\x` escape names a surrogate or exceeds U+10FFFF at {}",
                self.pos
            )
        })
    }

    /// `\pX`, `\p{Name}`, `\p{^Name}` (and `\P…`); the cursor is after `p`/`P`.
    fn unicode_class(&mut self, negated: bool) -> Result<(), String> {
        let (mut neg, name) = if self.eat('{') {
            let mut n = String::new();
            while let Some(c) = self.peek() {
                if c == '}' {
                    break;
                }
                n.push(c);
                self.pos += 1;
            }
            if !self.eat('}') {
                return self.err("unterminated `\\p{`");
            }
            match n.strip_prefix('^') {
                Some(rest) => (true, rest.to_owned()),
                None => (false, n),
            }
        } else {
            let Some(c) = self.peek() else {
                return self.err("`\\p` without a name");
            };
            self.pos += 1;
            (false, c.to_string())
        };
        if negated {
            neg = !neg;
        }
        if !CATEGORIES.contains(&name.as_str()) {
            return self.err("only general categories and `Any` are allowed in `\\p{…}`");
        }
        // Rust's `regex` has no `Cs`. In UTF-8 text no character is a
        // surrogate, so `\p{Cs}` matches nothing and `\P{Cs}` everything.
        match (name.as_str(), neg) {
            ("Cs", false) => self.out.push_str("[^\\x{0}-\\x{10FFFF}]"),
            ("Cs", true) => self.out.push_str("[\\x{0}-\\x{10FFFF}]"),
            _ => self
                .out
                .push_str(&format!("\\{}{{{name}}}", if neg { 'P' } else { 'p' })),
        }
        Ok(())
    }

    /// A bracket class; the cursor is after `[`.
    fn class(&mut self) -> Result<u64, String> {
        self.out.push('[');
        if self.eat('^') {
            self.out.push('^');
        }
        let mut weight = 0u64;
        let mut first = true;
        loop {
            let Some(c) = self.peek() else {
                return self.err("missing `]`");
            };
            if c == ']' && !first {
                self.pos += 1;
                break;
            }
            first = false;
            if matches!(
                (c, self.peek_at(1)),
                ('&', Some('&')) | ('-', Some('-')) | ('~', Some('~'))
            ) {
                return self.err("unescaped `&&`, `--` or `~~` in a bracket class");
            }
            if c == '[' {
                if self.peek_at(1) == Some(':') {
                    self.posix_class()?;
                    weight += 1;
                    continue;
                }
                return self.err("unescaped `[` in a bracket class");
            }
            // One item: a perl or unicode class, or a character possibly
            // starting a range.
            if c == '\\' {
                match self.peek_at(1) {
                    Some(k @ ('d' | 'D' | 's' | 'S' | 'w' | 'W')) => {
                        self.pos += 2;
                        let set = match k.to_ascii_lowercase() {
                            'd' => DIGIT,
                            's' => SPACE,
                            _ => WORD,
                        };
                        if k.is_ascii_uppercase() {
                            self.out.push_str(&format!("[^{set}]"));
                        } else {
                            self.out.push_str(set);
                        }
                        weight += 1;
                        continue;
                    }
                    Some(k @ ('p' | 'P')) => {
                        self.pos += 2;
                        self.unicode_class(k == 'P')?;
                        weight += UNICODE_CLASS_WEIGHT;
                        continue;
                    }
                    _ => {}
                }
            }
            let lo = self.class_char()?;
            if self.peek() == Some('-') && self.peek_at(1).is_some_and(|n| n != ']') {
                self.pos += 1;
                if self.peek() == Some('\\')
                    && matches!(
                        self.peek_at(1),
                        Some('d' | 'D' | 's' | 'S' | 'w' | 'W' | 'p' | 'P')
                    )
                {
                    return self.err("a range cannot end in a class");
                }
                if self.peek() == Some('[') {
                    return self.err("unescaped `[` in a bracket class");
                }
                let hi = self.class_char()?;
                if hi < lo {
                    return self.err("range out of order");
                }
                push_class_char(&mut self.out, lo);
                self.out.push('-');
                push_class_char(&mut self.out, hi);
            } else {
                push_class_char(&mut self.out, lo);
            }
            weight += 1;
        }
        self.out.push(']');
        Ok(weight.max(1))
    }

    /// One character in a class: a literal or a literal escape.
    fn class_char(&mut self) -> Result<char, String> {
        let c = self.peek().expect("caller checked");
        self.pos += 1;
        if c == '\\' {
            let Some(k) = self.peek() else {
                return self.err("trailing `\\`");
            };
            self.pos += 1;
            if matches!(k, 'b' | 'B' | 'A' | 'z') {
                return self.err("assertion inside a bracket class");
            }
            return self.escaped_char(k);
        }
        Ok(c)
    }

    /// `[:name:]` or `[:^name:]`; the cursor is at `[`.
    fn posix_class(&mut self) -> Result<(), String> {
        let rest: String = self.chars[self.pos..].iter().collect();
        let Some(end) = rest.find(":]") else {
            return self.err("unterminated POSIX class");
        };
        let inner = &rest[2..end];
        let name = inner.strip_prefix('^').unwrap_or(inner);
        if !POSIX.contains(&name) {
            return self.err("unknown POSIX class");
        }
        self.out.push_str(&rest[..end + 2]);
        self.pos += end + 2;
        Ok(())
    }
}

/// Writes a literal outside a class, escaped where Rust gives it meaning.
fn push_literal(out: &mut String, c: char) {
    if "\\.+*?()|[]{}^$#&-~".contains(c) {
        out.push('\\');
        out.push(c);
    } else if c.is_whitespace() || c.is_control() {
        out.push_str(&format!("\\x{{{:X}}}", c as u32));
    } else {
        out.push(c);
    }
}

/// Writes a literal inside a class.
fn push_class_char(out: &mut String, c: char) {
    if "\\[]^-&~".contains(c) {
        out.push('\\');
        out.push(c);
    } else if c.is_whitespace() || c.is_control() {
        out.push_str(&format!("\\x{{{:X}}}", c as u32));
    } else {
        out.push(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rust(p: &str) -> String {
        translate(p).unwrap().rust
    }

    fn weight(p: &str) -> u64 {
        translate(p).unwrap().weight
    }

    #[test]
    fn perl_classes_become_ascii() {
        assert_eq!(rust(r"^\d$"), r"^[0-9]$");
        assert_eq!(rust(r"\W"), r"[^0-9A-Za-z_]");
        assert_eq!(rust(r"[\d_]"), r"[0-9_]");
        assert_eq!(rust(r"[\D]"), r"[[^0-9]]");
        assert_eq!(rust(r"\b"), r"(?-u:\b)");
        assert_eq!(rust(r"\p{^Lu}"), r"\P{Lu}");
        assert_eq!(rust(r"\PN"), r"\P{N}");
        assert_eq!(rust(r"\p{Cs}"), r"[^\x{0}-\x{10FFFF}]");
        assert_eq!(rust(r"[a\P{Cs}]"), r"[a[\x{0}-\x{10FFFF}]]");
    }

    #[test]
    fn literals_escaped_for_rust() {
        assert_eq!(rust(r"a\&b"), r"a\&b");
        assert_eq!(rust("a}b]"), r"a\}b\]");
        assert_eq!(rust(r"[a\&\&b]"), r"[a\&\&b]");
        assert_eq!(rust(r"\{01\}"), r"\{01\}");
    }

    #[test]
    fn weights() {
        assert_eq!(weight("abc"), 3);
        assert_eq!(weight(r"\p{L}{15}"), 960);
        assert_eq!(weight(r"(?:\p{L}|[a-z]){15}"), 975);
        assert_eq!(weight("a*"), 1);
        assert_eq!(weight("[a-z0-9_]"), 3);
        assert_eq!(weight("(?:a{10}){100}"), 1000);
        assert_eq!(weight("(?i)x"), 1);
        assert!(translate(r"\p{L}{16}").is_err());
    }

    #[test]
    fn every_allowed_category_compiles_in_rust() {
        for name in CATEGORIES {
            for p in [
                format!(r"\p{{{name}}}"),
                format!(r"\P{{{name}}}"),
                format!(r"(?i)[a\p{{^{name}}}]"),
            ] {
                let t = translate(&p).unwrap();
                assert!(regex::Regex::new(&t.rust).is_ok(), "{p} -> {}", t.rust);
            }
        }
    }

    #[test]
    fn nested_product_and_zero_bound() {
        assert!(translate("(?:a{10}){100}").is_ok());
        assert!(translate("(?:a{10}){101}").is_err());
        // A bound of 0 counts as 1 in the product, as in RE2.
        assert!(translate("(?:(?:a{100}){0}){11}").is_err());
    }
}
