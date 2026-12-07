use bkbus_manifest::*;
use bkbus_proto::ErrorCode;

fn ok(kind: IdKind, s: &str) -> bool {
    match check_identifier(kind, s) {
        Ok(()) => true,
        Err(e) => {
            assert_eq!(e.code, ErrorCode::InvalidManifest);
            false
        }
    }
}

#[test]
fn participant_ids() {
    for good in ["com.bearingkind.tasktray", "A1.b_c-d", "dev.taskflow", &format!("a.{}", "b".repeat(126))] {
        assert!(ok(IdKind::ParticipantId, good), "{good}");
    }
    let long = format!("a.{}", "b".repeat(127));
    for bad in ["bus", "owner", "com", ".com", "com.", "com..x", "com.bear/x", "com.ü", "a_b.c", "@a.b", "a.b c", "", &long] {
        assert!(!ok(IdKind::ParticipantId, bad), "{bad}");
    }
}

#[test]
fn local_names() {
    for good in ["task.created", "agent.run", "a", "0", "a-b_c.d", &"a".repeat(64)] {
        assert!(ok(IdKind::LocalName, good), "{good}");
    }
    let long = "a".repeat(65);
    for bad in ["Task", ".x", "-x", "_x", "a/b", "a b", "", "é", "a\u{0}", &long] {
        assert!(!ok(IdKind::LocalName, bad), "{bad:?}");
    }
}

#[test]
fn topic_names() {
    for good in ["com.bearingkind.gmailtray/mail.received", "owner/lupe-mail/x", "bus/loop.detected"] {
        assert!(ok(IdKind::TopicName, good), "{good}");
    }
    for bad in ["owner/x", "bus/", "com.x/", "com/x", "owner/x/y/z", "owner/X/y", "a.b/c/d", "/x", "a.b/C"] {
        assert!(!ok(IdKind::TopicName, bad), "{bad}");
    }
    assert_eq!(split_topic("bus/loop.detected"), Some(TopicOwner::Bus { local: "loop.detected" }));
    assert_eq!(split_topic("owner/lupe-mail/x"), Some(TopicOwner::Automation { id: "lupe-mail", local: "x" }));
    assert_eq!(
        split_topic("com.bearingkind.gmailtray/mail.received"),
        Some(TopicOwner::Participant { id: "com.bearingkind.gmailtray", local: "mail.received" })
    );
    assert_eq!(split_topic("owner/x"), None);
}

#[test]
fn wake_targets() {
    assert!(ok(IdKind::WakeTarget, "dev.taskflow/agent.run"));
    for bad in ["owner/x/y", "owner/x", "bus/x", "dev.taskflow", "dev.taskflow/", "dev.taskflow/a/b"] {
        assert!(!ok(IdKind::WakeTarget, bad), "{bad}");
    }
}

#[test]
fn sanitize_strips_controls_and_bidi() {
    assert_eq!(sanitize_display("a\u{202E}b\u{0007}c\u{2066}", 64), "abc");
    assert_eq!(sanitize_display("x\u{061C}\u{200E}\u{200F}\u{202A}\u{2069}\n\u{7F}\u{85}y", 64), "xy");
    let s: String = "é".repeat(70);
    assert_eq!(sanitize_display(&s, 64).chars().count(), 64);
    assert!(check_display("name", &"é".repeat(64), 64).is_ok());
    let e = check_display("name", &"é".repeat(65), 64).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidManifest);
}

#[test]
fn skeleton_folds_confusables() {
    let latin = name_keys("TaskTray");
    assert!(name_keys("\u{0422}askTray").collides(&latin), "Cyrillic capital Te");
    assert!(name_keys("tasktray").collides(&latin));
    assert!(!name_keys("TaskTrap").collides(&latin));
    // Full case folding, not lowercasing: ß folds to ss.
    assert!(name_keys("Straße").collides(&name_keys("STRASSE")));
    // Case alone: the skeleton maps capital I to l, case folding to i.
    assert!(name_keys("Invoice").collides(&name_keys("invoice")));
    assert!(name_keys("lnvoice").collides(&name_keys("Invoice")), "I and l are confusable");
    assert!(!name_keys("Invoices").collides(&name_keys("invoice")));
    // Collision never depends on capitalization (Sol 03 round 22 #1).
    assert!(name_keys("INVOICE").collides(&name_keys("lnvoice")));
    assert!(name_keys("invoice").collides(&name_keys("lnvoice")));
    assert!(name_keys("rnail").collides(&name_keys("MAIL")), "rn and m, in either case");
    assert!(name_keys("\u{0442}asktray").collides(&latin), "Cyrillic small te");
    assert!(!name_keys("Taskflow").collides(&latin));
    // Long s: folds to s, but its UTS #39 prototype is f (Sol 03 round 23 #1).
    assert!(name_keys("\u{017F}ile").collides(&name_keys("file")));
    assert!(!name_keys("sile").collides(&name_keys("file")));
    // Capitalizing part of a name changes nothing (Sol 03 round 24 #1).
    for v in ["\u{017F}ILE", "\u{017F}iLE", "\u{017F}Ile"] {
        assert!(name_keys(v).collides(&name_keys("file")), "{v}");
        assert!(name_keys(v).collides(&name_keys("FILE")), "{v}");
    }
    assert!(!name_keys("SILE").collides(&name_keys("file")));
    // Mixed capitalization within a name (Sol 03 round 25 #1): Cyrillic small te
    // and long s together.
    for v in ["\u{0422}a\u{017F}ile", "\u{0442}a\u{017F}ile", "\u{0442}A\u{017F}ILE"] {
        assert!(name_keys(v).collides(&name_keys("Tafile")), "{v}");
        assert!(name_keys("Tafile").collides(&name_keys(v)), "symmetric: {v}");
    }
    assert!(!name_keys("Tasile").collides(&name_keys("Tafile")));
    // A skeleton can change a mark's combining class; canonical ordering then
    // moves it (Sol 03 round 26 #1): C with cedilla and horn, c with horn and
    // comma below.
    assert!(name_keys("\u{00C7}\u{031B}").collides(&name_keys("c\u{031B}\u{0326}")));
    assert!(name_keys("c\u{031B}\u{0326}").collides(&name_keys("\u{00C7}\u{031B}")));
    // A starter the skeleton deletes (U+034F) is no boundary (Sol 03 round 27 #1).
    assert!(name_keys("\u{00C7}\u{034F}\u{031B}").collides(&name_keys("c\u{031B}\u{0326}")));
    assert!(name_keys("c\u{031B}\u{0326}").collides(&name_keys("\u{00C7}\u{034F}\u{031B}")));
    assert!(!name_keys("Tasile").collides(&name_keys("Tafile")));
    // A unit with too many case-form combinations is refused like a reserved
    // name (fails closed; spec-gaps #73): U+0345 (a combining mark with upper-
    // and lowercase forms) stacked on one letter.
    let stacked = format!("Notes{}", "\u{0345}".repeat(12));
    assert!(name_keys(&stacked).collides(&name_keys("Anything")));
    assert!(is_reserved_name(&stacked));
    assert!(!name_keys("Sile").collides(&name_keys("FILE")));
    let names = ["Invoice", "INVOICE", "invoice", "lnvoice", "LNVOICE", "1nvoice"];
    for a in names {
        for b in names {
            assert!(name_keys(a).collides(&name_keys(b)), "{a} / {b}");
        }
    }
    // Keys come from the name as shown: controls and bidi formatting are removed first.
    assert!(name_keys("Sys\ntem").collides(&name_keys("System")));
    assert!(name_keys("Sys\u{202E}tem").collides(&name_keys("System")));
}

#[test]
fn reserved_names() {
    for r in ["System", "SYSTEM", "Sys\ntem", "macOS", "MacOS", "bearingkind-bus", "BearingKind Bus", "Bus", "owner", "L1NUX", "Llnux", "0wner"] {
        assert!(is_reserved_name(r), "{r:?}");
    }
    for ok in ["TaskTray", "GmailTray", "Systems Monitor", "Taskflow"] {
        assert!(!is_reserved_name(ok), "{ok:?}");
    }
}
