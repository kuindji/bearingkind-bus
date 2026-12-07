//! The regular-expression dialect of §6.4 (amendment 0004): a subset of RE2
//! syntax with RE2 matching semantics.
//!
//! One recursive-descent parser checks the subset, computes the pattern's
//! weight and RE2's nested-repetition product, and writes an equivalent
//! pattern for Rust's `regex` crate. Rust's parser only ever sees syntax both
//! engines read the same way: Perl classes are written out as ASCII bracket
//! classes, `\b`/`\B` become ASCII boundaries, `\p{^X}` becomes `\P{X}`, and
//! every literal is escaped where Rust gives it a meaning RE2 does not.
//! A class is weighed by the UTF-8 byte-range sequences of its code point set
//! (amendment 0007); under `(?i)` that set is folded here and written out, so
//! Rust never folds a wide range one code point at a time.

/// Per-pattern weight limit.
pub(crate) const MAX_PATTERN_WEIGHT: u64 = 1_000;
/// Weight limit for all patterns of one `compile`.
pub(crate) const MAX_SCHEMA_WEIGHT: u64 = 10_000;
/// RE2's limit on repetition counts and on their product along a nesting.
const MAX_REPEAT: u64 = 1_000;
/// Groups nest at most this deep (a portable limit; RE2's is higher).
const MAX_GROUP_DEPTH: usize = 100;
/// A class weighs one unit per this many UTF-8 byte-range sequences.
const SEQUENCES_PER_UNIT: usize = 16;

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

use std::collections::{HashMap, HashSet};

use regex_syntax::hir::{Class, ClassUnicode, ClassUnicodeRange, HirKind};
use regex_syntax::utf8::Utf8Sequences;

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
        depth: 0,
        directive: false,
        fold: false,
        items: HashMap::new(),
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
    /// Group nesting depth at the cursor.
    depth: usize,
    /// Set by `group` when it parsed a flag directive `(?flags)`, which is
    /// not an operand: a quantifier after it applies to the atom before it.
    directive: bool,
    /// Whether `(?i)` is in effect at the cursor.
    fold: bool,
    /// The sets of named class items (Perl, POSIX and Unicode classes) by
    /// spelling, negation and folding, so a repeated item is computed once.
    items: HashMap<(String, bool, bool), ClassUnicode>,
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
    ///
    /// When there is more than one alternative, each weighs at least 1: the
    /// engine compiles an empty one too, so `(?:|||){1000}` is not free.
    fn alternation(&mut self) -> Result<Sized, String> {
        let (mut weight, mut product) = self.concat()?;
        let mut alternatives = 1u32;
        while self.eat('|') {
            if alternatives == 1 {
                weight = weight.max(1);
            }
            alternatives += 1;
            self.out.push('|');
            let (w, p) = self.concat()?;
            weight = weight.saturating_add(w.max(1));
            product = product.max(p);
        }
        Ok((weight, product))
    }

    /// `concat := (atom quantifier?)*`
    fn concat(&mut self) -> Result<Sized, String> {
        let (mut weight, mut product) = (0u64, 1u64);
        // The last operand, while only flag directives follow it: where its
        // output ends, its size, and whether it is already repeated.
        let mut last: Option<(usize, Sized, bool)> = None;
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            if self.quantifier_ahead() {
                // Only reachable right after a flag directive. RE2 applies the
                // quantifier to the operand before the directive; a repeated
                // operand would make it a stacked repetition.
                match last.take() {
                    None => return self.err("repetition with nothing to repeat"),
                    Some((_, _, true)) => return self.err("stacked repetition operators"),
                    Some((end, atom, false)) => {
                        // Every operand translates to one Rust atom, so the
                        // quantifier can move before the directives (they
                        // cannot change whether the pattern matches).
                        let directives = self.out.split_off(end);
                        let (w, p) = self.quantifier(atom)?;
                        let end = self.out.len();
                        self.out.push_str(&directives);
                        weight = weight.saturating_sub(atom.0).saturating_add(w);
                        product = product.max(p);
                        last = Some((end, (w, p), true));
                    }
                }
                continue;
            }
            self.directive = false;
            let atom = self.atom()?;
            if self.directive {
                continue;
            }
            let before = self.out.len();
            let (w, p) = self.quantifier(atom)?;
            let repeated = self.out.len() != before;
            last = Some((
                self.out.len(),
                if repeated { (w, p) } else { atom },
                repeated,
            ));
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
                    // Weight: the operand counted once per copy compiled. An
                    // exact `{0}` compiles none; `{0,}` compiles one, like
                    // `*`. Product: a bound of 0 counts as 1, as in RE2.
                    let copies = if m == Some(0) { 0 } else { bound.max(1) };
                    (w.saturating_mul(copies), p.saturating_mul(bound.max(1)))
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
        // Flags set inside a group end with it.
        let outer_fold = self.fold;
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
                    let (flags, fold) = self.flags()?;
                    if self.eat(')') {
                        // `(?)` sets no flag: nothing to write. A directive
                        // lasts to the end of the enclosing group.
                        if !flags.is_empty() {
                            self.out.push_str(&format!("(?{flags})"));
                        }
                        self.fold = fold.unwrap_or(outer_fold);
                        self.directive = true;
                        return Ok((0, 1));
                    }
                    self.fold = fold.unwrap_or(outer_fold);
                    self.pos += 1; // `:`
                    self.out.push_str(&format!("(?{flags}:"));
                }
            }
        } else {
            self.out.push('(');
        }
        self.depth += 1;
        if self.depth > MAX_GROUP_DEPTH {
            return self.err("groups nest more than 100 deep");
        }
        let inner = self.alternation()?;
        // A directive inside the group stays inside it: the group itself is
        // an operand.
        self.directive = false;
        self.fold = outer_fold;
        self.depth -= 1;
        if !self.eat(')') {
            return self.err("missing `)`");
        }
        self.out.push(')');
        // A group weighs 1 plus its contents, so empty groups count.
        Ok((inner.0.saturating_add(1), inner.1))
    }

    /// RE2 flags `imsU` with at most one `-`, repeats allowed, at least one
    /// flag after a `-`; up to `:` or `)`. Returns them normalized for Rust
    /// (each named flag once, at its final state), and the state of `i` if
    /// named.
    fn flags(&mut self) -> Result<(String, Option<bool>), String> {
        let mut state: Vec<(char, bool)> = Vec::new();
        let mut negated = false;
        let mut after_dash = 0;
        loop {
            match self.peek() {
                Some(f @ ('i' | 'm' | 's' | 'U')) => {
                    state.retain(|(g, _)| *g != f);
                    state.push((f, !negated));
                    if negated {
                        after_dash += 1;
                    }
                }
                Some('-') if !negated => negated = true,
                Some(':' | ')') => break,
                _ => return self.err("unsupported group syntax or flag"),
            }
            self.pos += 1;
        }
        // `(?-)` and `(?-:` name no flag after the `-`. `(?:` is a plain
        // group, and `(?)` a directive that sets no flag, as in RE2.
        if negated && after_dash == 0 {
            return self.err("bad flags");
        }
        let on: String = state.iter().filter(|(_, v)| *v).map(|(f, _)| *f).collect();
        let off: String = state.iter().filter(|(_, v)| !*v).map(|(f, _)| *f).collect();
        let fold = state.iter().find(|(f, _)| *f == 'i').map(|(_, v)| *v);
        let text = if off.is_empty() {
            on
        } else {
            format!("{on}-{off}")
        };
        Ok((text, fold))
    }

    /// A capture name: RE2's word characters (Unicode L, Nl, Mn, Mc, Nd and
    /// Pc), and the dialect requires an ASCII letter or `_` first. Captures do
    /// not affect matching, so the group is written unnamed, and a repeated
    /// name is accepted, as in RE2.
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
        let first_ok = name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
        if !first_ok || !name_chars().is_match(&name) {
            return self.err(
                "a group name starts with an ASCII letter or `_` and holds only word characters",
            );
        }
        self.out.push('(');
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
            'd' | 'D' | 's' | 'S' | 'w' | 'W' => {
                let chars = match c.to_ascii_lowercase() {
                    'd' => DIGIT,
                    's' => SPACE,
                    _ => WORD,
                };
                let neg = c.is_ascii_uppercase();
                let at = self.out.len();
                self.out
                    .push_str(&format!("[{}{chars}]", if neg { "^" } else { "" }));
                let set = self.named_item(&format!("[{chars}]"), neg);
                return Ok(self.finish_class(at, &set));
            }
            // A group, so a repetition after it (`\b{2}`, as in RE2) never
            // reads as Rust's `\b{start}`; any other `{` is rejected as
            // not beginning a counted repetition.
            'b' | 'B' => self.out.push_str(&format!("(?-u:\\{c})")),
            'A' | 'z' => self.out.push_str(&format!("\\{c}")),
            'p' | 'P' => {
                let at = self.out.len();
                let (name, neg) = self.unicode_class(c == 'P')?;
                let set = self.named_item(&name, neg);
                return Ok(self.finish_class(at, &set));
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
            if !self.eat('}') || d.is_empty() {
                return self.err("bad `\\x{…}` escape");
            }
            // Any number of leading zeros, as in RE2: the value decides.
            let significant = d.trim_start_matches('0');
            match significant.len() {
                0 => "0".to_owned(),
                1..=6 => significant.to_owned(),
                _ => return self.err("`\\x` escape exceeds U+10FFFF"),
            }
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
    /// Writes the class and returns its positive spelling (`\p{Name}`) and
    /// whether it is negated.
    fn unicode_class(&mut self, negated: bool) -> Result<(String, bool), String> {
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
        // RE2's `C` is Cc, Cf, Co and Cs; Rust's also holds the unassigned
        // code points (Cn), so it is written out.
        match (name.as_str(), neg) {
            ("Cs", false) => self.out.push_str("[^\\x{0}-\\x{10FFFF}]"),
            ("Cs", true) => self.out.push_str("[\\x{0}-\\x{10FFFF}]"),
            ("C", false) => self.out.push_str("[\\p{Cc}\\p{Cf}\\p{Co}]"),
            ("C", true) => self.out.push_str("[^\\p{Cc}\\p{Cf}\\p{Co}]"),
            _ => self
                .out
                .push_str(&format!("\\{}{{{name}}}", if neg { 'P' } else { 'p' })),
        }
        Ok((format!("\\p{{{name}}}"), neg))
    }

    /// A named class item, given by its positive spelling (`\p{L}`, `[0-9]`,
    /// `[[:alpha:]]`): its set, case-folded under `(?i)` and then negated if
    /// it is, as RE2 and Rust build items.
    fn named_item(&mut self, positive: &str, negated: bool) -> ClassUnicode {
        let key = (positive.to_owned(), negated, self.fold);
        if let Some(set) = self.items.get(&key) {
            return set.clone();
        }
        let mut set = match positive {
            // RE2's `C` is Cc, Cf, Co and Cs; nothing in UTF-8 is a `Cs`.
            r"\p{Cs}" => ClassUnicode::empty(),
            r"\p{C}" => rust_set(r"[\p{Cc}\p{Cf}\p{Co}]"),
            _ => rust_set(positive),
        };
        if self.fold {
            fold(&mut set);
        }
        if negated {
            set.negate();
        }
        self.items.insert(key, set.clone());
        set
    }

    /// Ends a class written from `at`: under `(?i)` it is rewritten as its
    /// folded set, so Rust does not fold it again (Rust folds a range one
    /// code point at a time). Returns the class's weight.
    fn finish_class(&mut self, at: usize, set: &ClassUnicode) -> u64 {
        if self.fold {
            self.out.truncate(at);
            self.out.push_str("(?-i:");
            write_set(&mut self.out, set);
            self.out.push(')');
        }
        class_weight(set)
    }

    /// A bracket class; the cursor is after `[`.
    fn class(&mut self) -> Result<u64, String> {
        self.check_class_operators()?;
        let at = self.out.len();
        self.out.push('[');
        let negated = self.eat('^');
        if negated {
            self.out.push('^');
        }
        // Characters and ranges, folded together at the end; named items once
        // each, folded and negated on their own.
        let mut plain: Vec<ClassUnicodeRange> = Vec::new();
        let mut named: Vec<ClassUnicode> = Vec::new();
        let mut seen: HashSet<(String, bool)> = HashSet::new();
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
                    let from = self.out.len();
                    self.posix_class()?;
                    let text = &self.out[from..];
                    let neg = text.starts_with("[:^");
                    let positive = format!(
                        "[[:{}]",
                        text.trim_start_matches("[:^").trim_start_matches("[:")
                    );
                    if seen.insert((positive.clone(), neg)) {
                        named.push(self.named_item(&positive, neg));
                    }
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
                        let chars = match k.to_ascii_lowercase() {
                            'd' => DIGIT,
                            's' => SPACE,
                            _ => WORD,
                        };
                        let neg = k.is_ascii_uppercase();
                        if neg {
                            self.out.push_str(&format!("[^{chars}]"));
                        } else {
                            self.out.push_str(chars);
                        }
                        let positive = format!("[{chars}]");
                        if seen.insert((positive.clone(), neg)) {
                            named.push(self.named_item(&positive, neg));
                        }
                        continue;
                    }
                    Some(k @ ('p' | 'P')) => {
                        self.pos += 2;
                        let (positive, neg) = self.unicode_class(k == 'P')?;
                        if seen.insert((positive.clone(), neg)) {
                            named.push(self.named_item(&positive, neg));
                        }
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
                plain.push(ClassUnicodeRange::new(lo, hi));
            } else {
                push_class_char(&mut self.out, lo);
                plain.push(ClassUnicodeRange::new(lo, lo));
            }
        }
        self.out.push(']');
        let mut set = ClassUnicode::new(plain);
        if self.fold {
            fold(&mut set);
        }
        for item in &named {
            set.union(item);
        }
        if negated {
            set.negate();
        }
        Ok(self.finish_class(at, &set))
    }

    /// Rejects an unescaped `&&`, `--` or `~~` anywhere in the bracket class
    /// that starts at the cursor (after `[`), before any range consumes one.
    fn check_class_operators(&self) -> Result<(), String> {
        let mut i = self.pos;
        if self.chars.get(i) == Some(&'^') {
            i += 1;
        }
        if self.chars.get(i) == Some(&']') {
            i += 1;
        }
        while let Some(&c) = self.chars.get(i) {
            match c {
                ']' => return Ok(()),
                '\\' => i += 2,
                '[' if self.chars.get(i + 1) == Some(&':') => {
                    while self.chars.get(i).is_some_and(|c| *c != ']') {
                        i += 1;
                    }
                    i += 1;
                }
                '&' | '-' | '~' if self.chars.get(i + 1) == Some(&c) => {
                    return Err(format!("unescaped `{c}{c}` in a bracket class at {i}"));
                }
                _ => i += 1,
            }
        }
        Ok(())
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

    /// `[:name:]` or `[:^name:]`; the cursor is at `[`. Reads only up to the
    /// first `:]` (Sol round 4 #2: it once copied the rest of the pattern).
    fn posix_class(&mut self) -> Result<(), String> {
        let body = self.pos + 2;
        let Some(len) = self.chars[body..].windows(2).position(|w| w == [':', ']']) else {
            return self.err("unterminated POSIX class");
        };
        let inner: String = self.chars[body..body + len].iter().collect();
        let name = inner.strip_prefix('^').unwrap_or(&inner);
        if !POSIX.contains(&name) {
            return self.err("unknown POSIX class");
        }
        self.out.push_str(&format!("[:{inner}:]"));
        self.pos = body + len + 2;
        Ok(())
    }
}

/// RE2's capture-name characters.
fn name_chars() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"^[\p{L}\p{Nl}\p{Mn}\p{Mc}\p{Nd}\p{Pc}]+$").expect("static pattern")
    })
}

/// The set of a class Rust parses without case folding.
fn rust_set(text: &str) -> ClassUnicode {
    let hir = regex_syntax::ParserBuilder::new()
        .build()
        .parse(text)
        .expect("the translator writes valid classes");
    match hir.kind() {
        HirKind::Class(Class::Unicode(c)) => c.clone(),
        HirKind::Literal(lit) => {
            let c = std::str::from_utf8(&lit.0)
                .ok()
                .and_then(|s| s.chars().next())
                .expect("a one-character class");
            range(c, c)
        }
        other => unreachable!("{text} parsed as {other:?}"),
    }
}

fn range(lo: char, hi: char) -> ClassUnicode {
    ClassUnicode::new([ClassUnicodeRange::new(lo, hi)])
}

/// A superset of the characters with a simple case folding partner
/// (`CaseFolding.txt` `C` and `S`, through Rust's tables), closed under
/// folding. `Changes_When_Casefolded` alone is not enough: it is defined on
/// NFD, so U+0390 and U+1FD3, a simple folding pair, are not in it. A test
/// checks every code point.
fn fold_domain() -> &'static ClassUnicode {
    static SET: std::sync::OnceLock<ClassUnicode> = std::sync::OnceLock::new();
    SET.get_or_init(|| {
        let mut set = rust_set(r"\p{Cased}");
        set.union(&rust_set(r"\p{Changes_When_Casemapped}"));
        set.union(&rust_set(r"\p{Changes_When_Casefolded}"));
        set.case_fold_simple();
        set
    })
}

/// Adds every character's simple case folding partners to `set`, in work
/// bounded by the fold domain (Rust's own folding visits each code point of
/// each range).
fn fold(set: &mut ClassUnicode) {
    let mut cased = set.clone();
    cased.intersect(fold_domain());
    cased.case_fold_simple();
    set.union(&cased);
}

/// The number of UTF-8 byte-range sequences that encode `set`, as RE2 and
/// Rust compile it: each range is split where the encoding length changes
/// and wherever a continuation byte would not cover its full range.
fn utf8_sequences(set: &ClassUnicode) -> usize {
    set.ranges()
        .iter()
        .map(|r| Utf8Sequences::new(r.start(), r.end()).count())
        .sum()
}

/// A class weighs one unit per 16 byte-range sequences, at least 1.
fn class_weight(set: &ClassUnicode) -> u64 {
    utf8_sequences(set).div_ceil(SEQUENCES_PER_UNIT).max(1) as u64
}

/// Writes `set` as a Rust bracket class.
fn write_set(out: &mut String, set: &ClassUnicode) {
    if set.ranges().is_empty() {
        out.push_str("[^\\x{0}-\\x{10FFFF}]");
        return;
    }
    out.push('[');
    for r in set.ranges() {
        out.push_str(&format!("\\x{{{:X}}}", r.start() as u32));
        if r.end() != r.start() {
            out.push_str(&format!("-\\x{{{:X}}}", r.end() as u32));
        }
    }
    out.push(']');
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
        // A class weighs one unit per 16 UTF-8 byte-range sequences of its
        // set (Sol round 4 #1): `\p{L}` has 827.
        assert_eq!(weight(r"\p{L}{15}"), 780);
        // A group weighs 1 plus its contents (Sol round 2 #8).
        assert_eq!(weight(r"(?:\p{L}|[a-z]){15}"), 810);
        assert_eq!(weight("a*"), 1);
        assert_eq!(weight("[a-z0-9_]"), 1);
        assert_eq!(weight("(?:a{10}){90}"), 990);
        assert!(translate("(?:a{10}){100}").is_err());
        assert_eq!(weight("()"), 1);
        assert_eq!(weight("(?P<n>a)"), 2);
        assert_eq!(weight("(?i:a)"), 2);
        assert_eq!(weight("(?i)x"), 1, "a directive weighs nothing");
        // 4 000 empty groups inside `{1000}`: zero before, so RE2's compile
        // limit decided.
        assert!(translate(&format!("(?:{}){{1000}}", "()".repeat(4_000))).is_err());
        assert_eq!(weight(&format!("(?:{})", "()".repeat(998))), 999);
        // Every alternative of an alternation weighs at least 1 (Sol round 3
        // #1): 1 001 empty alternatives inside `{1000}` weighed 1 000.
        assert_eq!(weight("a|b"), 2);
        assert_eq!(weight("a|"), 2);
        assert_eq!(weight("|"), 2);
        assert_eq!(weight("(?:(?i)|a)"), 3, "a directive alone is empty");
        assert_eq!(weight(""), 0, "one empty alternative is not an alternation");
        assert!(translate(&format!("(?:{}){{1000}}", "|".repeat(1_000))).is_err());
        assert_eq!(weight(&format!("(?:{}){{2}}", "|".repeat(9))), 22);
        assert_eq!(weight(r"\p{L}{19}"), 988);
        assert!(translate(r"\p{L}{20}").is_err());
    }

    #[test]
    fn class_weight_follows_compiled_size() {
        // Sol round 4 #1: equal weights, 1 004 and 42 004 RE2 instructions.
        assert_eq!(weight(r"[A-Z]{1000}"), 1_000);
        assert_eq!(weight(r"(?i)[\x{80}-\x{1e00}]"), 2);
        assert!(translate(r"(?i)[\x{80}-\x{1e00}]{1000}").is_err());
        assert!(translate(r"(?i)[\x{80}-\x{1e00}]{500}").is_ok());
        assert_eq!(weight(r"[\x{80}-\x{1e00}]"), 1, "4 sequences unfolded");
        // Sol round 5 #1: an ASCII range is one sequence, so printable ASCII
        // and 15 separate two-byte letters make 16, weight 1.
        let letters: String = (0..15u32)
            .map(|i| char::from_u32(0x100 + 2 * i).unwrap())
            .collect();
        assert_eq!(weight(&format!("[ -~{letters}]")), 1);
        for (p, w) in [
            (r"\p{Lu}", 42),
            (r"\P{L}", 52),
            (r"(?i)\p{Lu}", 14),
            (r"[\p{L}\p{N}_]", 59),
            (r"\p{N}", 10),
            (r"\p{Nd}", 5),
            (r"\p{C}", 3),
            (r"\p{Cs}", 1),
            (r"[^a]", 1),
            (r"\pL", 52),
        ] {
            assert_eq!(weight(p), w, "{p}");
        }
        // A directive lasts to the end of its group; `(?i:…)` only inside.
        assert_eq!(weight(r"(?:(?i)[\x{80}-\x{1e00}])[\x{80}-\x{1e00}]"), 4);
        assert_eq!(weight(r"(?i:[\x{80}-\x{1e00}])[\x{80}-\x{1e00}]"), 4);
        assert_eq!(weight(r"(?i)a|[\x{80}-\x{1e00}]"), 3, "it crosses `|`");
        assert_eq!(weight(r"(?i)(?-i)[\x{80}-\x{1e00}]"), 1);
        // `.` weighs 1 with or without `s`: it needs at most 16 sequences.
        for p in [".", "(?s)."] {
            assert!(utf8_sequences(&rust_set(p)) <= 16, "{p}");
        }
        // Perl classes are classes: `(?i)\W` leaves out U+017F and U+212A.
        assert_eq!(weight(r"\W"), 1);
        assert_eq!(weight(r"(?i)\W"), 2);
        assert_eq!(weight(r"(?i)\w"), 1);
    }

    #[test]
    fn posix_items_read_once() {
        // Sol round 4 #2: 6 000 `[:digit:]` in one class with `{0}` read
        // about 162 million characters.
        let started = std::time::Instant::now();
        let p = format!("[{}]{{0}}", "[:digit:]".repeat(6_000));
        assert_eq!(weight(&p), 0);
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        assert_eq!(rust("[[:^alpha:]x]"), "[[:^alpha:]x]");
        assert!(translate("[[:alpha]").is_err());
        assert!(translate("[[:alpah:]]").is_err());
    }

    #[test]
    fn repeated_class_items_are_computed_once() {
        // Automated security review: a class repeating a named item weighs
        // what one item weighs, so the work must not grow per repetition.
        let started = std::time::Instant::now();
        for p in [r"\p{L}", r"\P{L}", r"\W", "[:^alpha:]"] {
            let class = format!("(?i)[{}a-z]", p.repeat(60_000 / p.len()));
            assert!(translate(&class).is_ok(), "{p}");
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn folded_classes_match_rust_folding() {
        // Under `(?i)` a class is written as its folded set. The set is what
        // Rust's own folding gives, for items that fold, negate or both.
        for p in [
            r"[\x{80}-\x{1e00}]",
            r"[^a]",
            r"[a-z\W]",
            r"[^\D\p{Lu}]",
            r"[[:^alpha:]k]",
            r"[[:upper:]]",
            r"\P{L}",
            r"\p{Lu}",
            r"[\P{Cs}]",
            r"\p{Cs}",
            r"[^\p{C}]",
            r"[\x{0}-\x{10ffff}]",
            r"[\x{1c80}-\x{1c8a}]",
        ] {
            let ours = translate(&format!("(?i){p}")).unwrap().rust;
            let set = |r: &str| {
                let hir = regex_syntax::ParserBuilder::new().build().parse(r).unwrap();
                match hir.kind() {
                    HirKind::Class(Class::Unicode(c)) => c.ranges().to_vec(),
                    HirKind::Class(Class::Bytes(b)) if b.ranges().is_empty() => vec![],
                    HirKind::Literal(_) => rust_set(r).ranges().to_vec(),
                    k => panic!("{r}: {k:?}"),
                }
            };
            let theirs = format!("(?i){}", translate(p).unwrap().rust);
            assert_eq!(set(&ours), set(&theirs), "{p}: {ours}");
            assert!(ours.starts_with("(?i)(?-i:["), "{ours}");
        }
    }

    #[test]
    fn fold_domain_holds_every_folding_character() {
        // Every character of Rust's fold table span either has no partner or
        // is in the domain, so folding only the domain loses nothing.
        let dom = fold_domain();
        let inside = |c: char| {
            dom.ranges()
                .binary_search_by(|r| {
                    if r.end() < c {
                        std::cmp::Ordering::Less
                    } else if r.start() > c {
                        std::cmp::Ordering::Greater
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .is_ok()
        };
        for c in (0..=0x1_FFFFu32).filter_map(char::from_u32) {
            let mut one = range(c, c);
            one.case_fold_simple();
            if one.ranges() != [ClassUnicodeRange::new(c, c)] {
                assert!(inside(c), "U+{:04X}", c as u32);
            }
        }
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
    fn sol_02_review_cases() {
        // #3: RE2's `C` has no unassigned code points (U+0378).
        let c = regex::bytes::Regex::new(&rust(r"^\p{C}$")).unwrap();
        assert!(!c.is_match("\u{378}".as_bytes()));
        assert!(c.is_match("\u{200B}".as_bytes()));
        let nc = regex::bytes::Regex::new(&rust(r"^\P{C}$")).unwrap();
        assert!(nc.is_match("\u{378}".as_bytes()));
        // #5: a range cannot swallow a raw class operator.
        for p in [r"[!--]", r"[!-&&]", r"[a~~]", r"[--a]"] {
            assert!(translate(p).is_err(), "{p}");
        }
        for p in [r"[!-\-]", r"[!-&\&]", r"[a~\~]", r"[a-]", r"[[:alpha:]-]"] {
            assert!(translate(p).is_ok(), "{p}");
        }
        // #6: spellings RE2 accepts.
        assert_eq!(rust("(?ii)a"), "(?i)a");
        assert_eq!(rust("(?i-i)a"), "(?-i)a");
        assert_eq!(rust("(?im-s:a)"), "(?im-s:a)");
        assert!(translate("(?P<n>a)(?P<n>b)").is_ok());
        assert_eq!(rust(r"\x{000000061}"), "a");
        assert!(translate(r"\x{0110000}").is_err());
        assert!(
            translate("(?P<xé>a)").is_ok(),
            "RE2 word characters after the first"
        );
        assert!(
            translate("(?P<éx>a)").is_err(),
            "the first is an ASCII letter or `_`"
        );
        assert!(translate("(?P<a-b>a)").is_err());
        for p in ["(?-)", "(?i-)", "(?-:a)"] {
            assert!(translate(p).is_err(), "{p}");
        }
        // Round 2 #6: RE2 spellings. `(?)` sets no flag; `\<` and `\>` are
        // literals (Rust reads them as word boundaries); an assertion may be
        // repeated, and `\b{start}` stays rejected as a bad `{`.
        assert_eq!(rust("(?)a"), "a");
        assert_eq!(rust("a(?)*"), "a*");
        assert_eq!(rust(r"\<\>"), "<>");
        assert_eq!(rust(r"[\<\>]"), "[<>]");
        assert_eq!(rust(r"\b{2}a"), r"(?-u:\b){2}a");
        assert!(translate(r"\b{start}").is_err());
        assert!(translate(r"\B{,2}").is_err());
        // #6: a quantifier after a flag directive repeats the operand before it.
        let t = translate("a(?i){2}").unwrap();
        assert_eq!((t.rust.as_str(), t.weight), ("a{2}(?i)", 2));
        assert!(
            regex::bytes::Regex::new(&rust("^a(?i){2}$"))
                .unwrap()
                .is_match(b"aa")
        );
        for p in ["(?i)*", "a|(?i)*", "a*(?i)*", "a{2}(?i){3}"] {
            assert!(translate(p).is_err(), "{p}");
        }
        // A directive nested in a group does not make the group a directive.
        let t = translate(r"x(\p{L}(?i)){10}").unwrap();
        assert_eq!((t.rust.as_str(), t.weight), (r"x(\p{L}(?i)){10}", 1 + 530));
        assert!(
            translate(r"x(\p{L}(?i)){20}").is_err(),
            "the group's weight counts"
        );
        assert_eq!(rust("((?i))a"), "((?i))a");
        // #7: `{0,}` weighs like `*`; an exact `{0}` weighs nothing.
        assert!(translate(r"(?:\p{L}{1000}){0,}").is_err());
        assert_eq!(weight(r"(?:\p{L}{15}){0,}"), 781);
        assert_eq!(weight(r"(?:\p{L}{15}){0}"), 0);
        // #8: group depth is limited before Rust's parser sees it.
        let deep = |n: usize| format!("{}a{}", "(?:".repeat(n), ")".repeat(n));
        assert!(translate(&deep(100)).is_ok());
        assert!(translate(&deep(101)).is_err());
        assert!(
            translate(&"(".repeat(40_000)).is_err(),
            "no recursion overflow"
        );
    }

    #[test]
    fn nested_product_and_zero_bound() {
        // Product 1 000 at weight 100: the `{0}` copy weighs nothing.
        assert!(translate("(?:(?:a{10}){0}){100}").is_ok());
        assert!(translate("(?:(?:a{10}){0}){101}").is_err());
        assert!(translate("(?:a{10}){101}").is_err());
        // A bound of 0 counts as 1 in the product, as in RE2.
        assert!(translate("(?:(?:a{100}){0}){11}").is_err());
    }
}
