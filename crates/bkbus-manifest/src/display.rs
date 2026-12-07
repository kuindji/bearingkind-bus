//! Display strings of §5.3: names, descriptions, reasons and docs come from
//! participants and are untrusted.

use bkbus_proto::{BusError, ErrorCode};

pub const MAX_NAME: usize = 64;
pub const MAX_DESCRIPTION: usize = 500;
pub const MAX_REASON: usize = 200;
pub const MAX_DOC: usize = 2_000;

/// Bidirectional formatting characters (§5.3): ALM, LRM, RLM, LRE–RLO, LRI–PDI.
fn is_bidi_format(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// For rendering: control and bidi formatting characters removed, then cut
/// to `max_chars` Unicode scalar values.
pub fn sanitize_display(s: &str, max_chars: usize) -> String {
    s.chars().filter(|&c| !c.is_control() && !is_bidi_format(c)).take(max_chars).collect()
}

/// A manifest display string over its limit is rejected (`invalid-manifest`),
/// not cut (gap #7). The limit counts Unicode scalar values as written.
pub fn check_display(field: &'static str, s: &str, max_chars: usize) -> Result<(), BusError> {
    let n = s.chars().count();
    if n > max_chars {
        return Err(BusError::new(
            ErrorCode::InvalidManifest,
            format!("{field} is {n} characters; the limit is {max_chars}"),
        ));
    }
    Ok(())
}

/// A name prepared for the uniqueness and reserved-name checks of §5.3
/// ("unique after case folding and Unicode confusable folding (UTS #39
/// skeletons)"; 07a, 08b; spec-gaps #73).
///
/// Two names collide when, choosing for **each character** of each name one
/// of its case forms (as written, lowercase, uppercase, case-folded), the two
/// names can be made to have the same case-folded skeleton. Each character
/// contributes the set of pieces `skeleton(casefold(skeleton(v)))` over its
/// forms `v`, so a name is a small automaton over those pieces, and two names
/// collide when their automata share a string. Choosing per character, not
/// per name, is what makes mixed capitalization irrelevant (`тaſile` and
/// `Tafile` meet through `Т` and `ſ`), and choosing among a character's own
/// forms keeps unrelated letters apart (`sile` and `file` stay distinct,
/// although `ſile` meets each). The relation is not transitive, so it is a
/// pairwise test, not a key: 04 returns the shown names and 07a and 08b test
/// each with [`NameKeys::collides`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameKeys {
    /// A unit had more case-form combinations than the cap: the name is not
    /// analysed and collides with every name (fails closed).
    overlong: bool,
    /// Per unit (after NFD, a starter and the combining marks after it), its
    /// distinct pieces.
    positions: Vec<Vec<Vec<char>>>,
}

impl NameKeys {
    pub fn collides(&self, other: &NameKeys) -> bool {
        if self.overlong || other.overlong {
            return true;
        }
        intersects(&Nfa::new(&self.positions), &Nfa::new(&other.positions))
    }
}

/// The automaton of one name: node `k` is the boundary before character `k`;
/// each piece of character `k` is a chain of edges from node `k` to `k + 1`
/// (an empty piece is an epsilon edge).
struct Nfa {
    edges: Vec<Vec<(char, usize)>>,
    eps: Vec<Vec<usize>>,
    accept: usize,
}

impl Nfa {
    fn new(positions: &[Vec<Vec<char>>]) -> Nfa {
        let accept = positions.len();
        let mut edges = vec![Vec::new(); accept + 1];
        let mut eps = vec![Vec::new(); accept + 1];
        for (k, pieces) in positions.iter().enumerate() {
            for piece in pieces {
                if piece.is_empty() {
                    eps[k].push(k + 1);
                    continue;
                }
                let mut from = k;
                for (n, &c) in piece.iter().enumerate() {
                    let to = if n + 1 == piece.len() {
                        k + 1
                    } else {
                        edges.push(Vec::new());
                        eps.push(Vec::new());
                        edges.len() - 1
                    };
                    edges[from].push((c, to));
                    from = to;
                }
            }
        }
        Nfa { edges, eps, accept }
    }
}

/// Whether two automata accept a common string: a search over pairs of
/// states, taking epsilon edges on either side alone.
fn intersects(a: &Nfa, b: &Nfa) -> bool {
    let mut seen = std::collections::HashSet::new();
    let mut todo = vec![(0usize, 0usize)];
    while let Some((x, y)) = todo.pop() {
        if !seen.insert((x, y)) {
            continue;
        }
        if x == a.accept && y == b.accept {
            return true;
        }
        todo.extend(a.eps[x].iter().map(|&x2| (x2, y)));
        todo.extend(b.eps[y].iter().map(|&y2| (x, y2)));
        for &(c, x2) in &a.edges[x] {
            for &(d, y2) in &b.edges[y] {
                if c == d {
                    todo.push((x2, y2));
                }
            }
        }
    }
    false
}

/// The case forms of one character, each a string (`ß` uppercases to `SS`).
fn case_forms(c: char) -> Vec<String> {
    let mut v = vec![c.to_string(), c.to_lowercase().collect(), c.to_uppercase().collect(), fold(&c.to_string())];
    v.sort();
    v.dedup();
    v
}

/// Every combination of its characters' case forms, for one unit; `None`
/// past 256 combinations. Real marks rarely have more than one form, so only
/// a name built to defeat the check gets there, and its caller then fails
/// closed instead of comparing fewer forms.
fn unit_forms(unit: &[char]) -> Option<Vec<String>> {
    let mut out = vec![String::new()];
    for &c in unit {
        let forms = case_forms(c);
        if out.len() * forms.len() > 256 {
            return None;
        }
        out = out.iter().flat_map(|p| forms.iter().map(move |f| format!("{p}{f}"))).collect();
    }
    Some(out)
}

/// Full Unicode case folding (`ß` folds to `ss`), not lowercasing.
fn fold(s: &str) -> String {
    caseless::default_case_fold_str(s)
}

fn skeleton(s: &str) -> String {
    unicode_security::skeleton(s).collect()
}

/// A name as the owner sees it, prepared for [`NameKeys::collides`]: computed from the sanitized
/// name (§5.3, control and bidi formatting characters removed), so `Sys\ntem`
/// and `System` are the same name.
pub fn name_keys(s: &str) -> NameKeys {
    let shown = sanitize_display(s, usize::MAX);
    use unicode_normalization::UnicodeNormalization;
    use unicode_normalization::char::canonical_combining_class;
    // Units: a starter with the combining marks after it. A skeleton can
    // change a mark's combining class, and canonical ordering then moves it,
    // but never past a starter, so a unit is the smallest piece whose
    // skeleton does not depend on its neighbours (Sol 03 round 26 #1). A
    // character is a boundary only if it stays a starter after mapping: every
    // case form's piece is non-empty and begins with a starter. One the
    // skeleton deletes (a default-ignorable such as U+034F) or turns into a
    // mark joins the unit before it (Sol 03 round 27 #1).
    let boundary = |c: char| {
        canonical_combining_class(c) == 0
            && case_forms(c).iter().all(|v| {
                skeleton(&fold(&skeleton(v))).chars().next().is_some_and(|f| canonical_combining_class(f) == 0)
            })
    };
    let mut units: Vec<Vec<char>> = Vec::new();
    for c in shown.nfd() {
        match units.last_mut() {
            Some(u) if !boundary(c) => u.push(c),
            _ => units.push(vec![c]),
        }
    }
    let mut positions = Vec::with_capacity(units.len());
    for u in &units {
        let Some(forms) = unit_forms(u) else {
            return NameKeys { overlong: true, positions: Vec::new() };
        };
        let mut pieces: Vec<Vec<char>> = forms.iter().map(|v| skeleton(&fold(&skeleton(v))).chars().collect()).collect();
        pieces.sort();
        pieces.dedup();
        positions.push(pieces);
    }
    NameKeys { overlong: false, positions }
}

/// Names resembling the bus itself or the system, refused for participants
/// and automations alike (§5.3). 07a (proposals, renames) and 08b (pairing)
/// both call `is_reserved_name`.
pub const RESERVED_NAMES: &[&str] = &["bearingkind-bus", "bearingkind bus", "bus", "owner", "system", "macos", "linux"];

pub fn is_reserved_name(s: &str) -> bool {
    let keys = name_keys(s);
    RESERVED_NAMES.iter().any(|r| name_keys(r).collides(&keys))
}
