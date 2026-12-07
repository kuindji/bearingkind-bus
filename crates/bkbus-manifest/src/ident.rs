//! Identifier grammars of §5.3, as hand-written matchers.

use bkbus_proto::{BusError, ErrorCode};

pub const MAX_PARTICIPANT_ID: usize = 128;
pub const MAX_LOCAL_NAME: usize = 64;

/// Which grammar of §5.3 an identifier must match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdKind {
    /// `[A-Za-z0-9]+(\.[A-Za-z0-9_-]+)+`, at most 128 characters.
    ParticipantId,
    /// `[a-z0-9][a-z0-9._-]*`, at most 64 characters: topic local names, wake
    /// entry names, view names, listener IDs, automation IDs, component keys.
    LocalName,
    /// `<participant ID>/<local>`, `owner/<automation ID>/<local>` or `bus/<local>`.
    TopicName,
    /// `<participant ID>/<entry>`; automations declare no entries.
    WakeTarget,
}

impl IdKind {
    fn label(self) -> &'static str {
        match self {
            IdKind::ParticipantId => "participant ID",
            IdKind::LocalName => "name",
            IdKind::TopicName => "topic name",
            IdKind::WakeTarget => "wake target",
        }
    }
}

/// Who a topic name belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopicOwner<'a> {
    Participant { id: &'a str, local: &'a str },
    Automation { id: &'a str, local: &'a str },
    Bus { local: &'a str },
}

pub(crate) fn is_participant_id(s: &str) -> bool {
    if s.is_empty() || s.len() > MAX_PARTICIPANT_ID {
        return false;
    }
    let mut segments = s.split('.');
    let first = segments.next().unwrap_or_default();
    if first.is_empty() || !first.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return false;
    }
    let mut more = 0;
    for seg in segments {
        if seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
            return false;
        }
        more += 1;
    }
    more >= 1
}

pub(crate) fn is_local_name(s: &str) -> bool {
    let b = s.as_bytes();
    let lower_digit = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    !b.is_empty()
        && b.len() <= MAX_LOCAL_NAME
        && lower_digit(b[0])
        && b[1..].iter().all(|&c| lower_digit(c) || matches!(c, b'.' | b'_' | b'-'))
}

/// Splits a topic name by its owner; `None` when it matches no topic grammar.
pub fn split_topic(name: &str) -> Option<TopicOwner<'_>> {
    if let Some(rest) = name.strip_prefix("owner/") {
        let (id, local) = rest.split_once('/')?;
        return (is_local_name(id) && is_local_name(local)).then_some(TopicOwner::Automation { id, local });
    }
    if let Some(local) = name.strip_prefix("bus/") {
        return is_local_name(local).then_some(TopicOwner::Bus { local });
    }
    let (id, local) = name.split_once('/')?;
    (is_participant_id(id) && is_local_name(local)).then_some(TopicOwner::Participant { id, local })
}

/// Checks `s` against a grammar of §5.3. Callers check before forming any
/// path or filename from an identifier. Failure is `invalid-manifest`.
pub fn check_identifier(kind: IdKind, s: &str) -> Result<(), BusError> {
    let ok = match kind {
        IdKind::ParticipantId => is_participant_id(s),
        IdKind::LocalName => is_local_name(s),
        IdKind::TopicName => split_topic(s).is_some(),
        IdKind::WakeTarget => s.split_once('/').is_some_and(|(p, e)| is_participant_id(p) && is_local_name(e)),
    };
    if ok {
        Ok(())
    } else {
        Err(BusError::new(ErrorCode::InvalidManifest, format!("invalid {} {}", kind.label(), shown(s))))
    }
}

/// An untrusted string for an error message: quoted, escaped, at most 80 characters.
pub(crate) fn shown(s: &str) -> String {
    const MAX: usize = 80;
    if s.chars().count() <= MAX {
        format!("{s:?}")
    } else {
        let cut: String = s.chars().take(MAX).collect();
        format!("{cut:?}…")
    }
}
