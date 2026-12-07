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

/// The UTS #39 skeleton of the case-folded string, for the name uniqueness and
/// reserved-name checks of §5.3 (07a): skeleton, full Unicode case folding
/// (`ß` folds to `ss`), skeleton. The first skeleton maps an uppercase
/// confusable to its prototype before folding (Cyrillic `Т` becomes `T`, then
/// `t`); folding first would give `т`, whose prototype is `ᴛ`, and the names
/// would never meet.
pub fn name_skeleton(s: &str) -> String {
    let once: String = unicode_security::skeleton(s).collect();
    unicode_security::skeleton(&caseless::default_case_fold_str(&once)).collect()
}
