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

/// The keys under which two names are "the same" for the uniqueness and
/// reserved-name checks of §5.3 (case folding and UTS #39 confusable
/// folding; 07a, 08b; spec-gaps #73). Two names collide when their key sets
/// share a key, whichever key it is.
///
/// No single key can do both foldings: the skeleton maps capital `I` to `l`
/// while case folding maps it to `i`; folding Cyrillic `Т` first gives `т`,
/// whose prototype is `ᴛ`, not `t`; and `ſ` folds to `s` but its prototype is
/// `f`. So the set holds `skeleton(casefold(s))` and, for each case form `t`
/// of the name (as written, lowercase, uppercase, case-folded),
/// `skeleton(casefold(skeleton(t)))`. Every case variant of a name has the
/// same lowercase, uppercase and folded forms, so whether two names collide
/// does not depend on how either is capitalized beyond what one written form
/// adds. The relation is not transitive (`sile` and `file` must stay distinct
/// although `ſile` matches each), so it is a set test, not an equality.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NameKeys(pub std::collections::BTreeSet<String>);

impl NameKeys {
    pub fn collides(&self, other: &NameKeys) -> bool {
        self.0.iter().any(|k| other.0.contains(k))
    }
}

/// Full Unicode case folding (`ß` folds to `ss`), not lowercasing.
fn fold(s: &str) -> String {
    caseless::default_case_fold_str(s)
}

fn skeleton(s: &str) -> String {
    unicode_security::skeleton(s).collect()
}

/// The keys of a name as the owner sees it: computed from the sanitized
/// name (§5.3, control and bidi formatting characters removed), so `Sys\ntem`
/// and `System` are the same name.
pub fn name_keys(s: &str) -> NameKeys {
    let shown = sanitize_display(s, usize::MAX);
    let forms = [shown.clone(), shown.to_lowercase(), shown.to_uppercase(), fold(&shown)];
    let mut keys: std::collections::BTreeSet<String> = forms.iter().map(|t| skeleton(&fold(&skeleton(t)))).collect();
    keys.insert(skeleton(&fold(&shown)));
    NameKeys(keys)
}

/// Names resembling the bus itself or the system, refused for participants
/// and automations alike (§5.3). 07a (proposals, renames) and 08b (pairing)
/// both call `is_reserved_name`.
pub const RESERVED_NAMES: &[&str] = &["bearingkind-bus", "bearingkind bus", "bus", "owner", "system", "macos", "linux"];

pub fn is_reserved_name(s: &str) -> bool {
    let keys = name_keys(s);
    RESERVED_NAMES.iter().any(|r| name_keys(r).collides(&keys))
}
