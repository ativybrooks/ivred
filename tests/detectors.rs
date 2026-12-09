//! End-to-end detection over the fake-data fixture.

use ivred::detect::{Confidence, Registry, Source};
use ivred::redact::redact_text;
use ivred::text_io::decode_text;

fn fixture() -> String {
    let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sample.txt")).unwrap();
    decode_text(&bytes).unwrap().to_string()
}

#[test]
fn every_category_is_found() {
    let text = fixture();
    let matches = Registry::with_default_rules().scan(&text, Source::Text, |_| true);
    let found = |rule: &str, s: &str| {
        matches.iter().any(|m| m.rule_id == rule && &text[m.range.clone()] == s && m.confidence == Confidence::High)
    };
    let expected = [
        ("email", "mario.rossi@example.com"),
        ("phone", "+39 333 123 4567"),
        ("phone", "02 1234 5678"),
        ("iban", "IT60 X054 2811 1010 0000 0123 456"),
        ("card", "4111 1111 1111 1111"),
        ("codice_fiscale", "RSSMRA85T10A562S"),
        ("partita_iva", "12345678903"),
        ("ip", "192.168.10.20"),
        ("ip", "2001:db8::8a2e:370:7334"),
        ("url", "https://example.org/docs?id=42"),
        ("url", "expyuzz4wqqyqhjn.onion"),
        ("api_keys", "AKIAIOSFODNN7EXAMPLE"),
        ("api_keys", "ghp_a1B2a1B2a1B2a1B2a1B2a1B2a1B2a1B2a1B2"),
        ("password", "hunter2"),
        ("crypto", "1BvBMSEYstWetqTFn5Au4m4GFg7xJaNVN2"),
        ("crypto", "0x52908400098527886E0F7030069857D2E4169EE7"),
        ("password", "Fake-Db-Pass1"),
        ("seed_phrase", "legal winner thank year wave sausage worth useful legal winner thank yellow"),
    ];
    for (rule, s) in expected {
        assert!(
            found(rule, s),
            "missing {rule}: {s}\nall: {:#?}",
            matches.iter().map(|m| (m.rule_id, &text[m.range.clone()])).collect::<Vec<_>>()
        );
    }
    // No surprise extra matches (e.g. phone numbers inside the IBAN).
    assert_eq!(
        matches.len(),
        expected.len(),
        "{:#?}",
        matches.iter().map(|m| (m.rule_id, &text[m.range.clone()])).collect::<Vec<_>>()
    );
}

#[test]
fn masked_previews_never_contain_the_secret() {
    let text = fixture();
    for m in Registry::with_default_rules().scan(&text, Source::Text, |_| true) {
        let secret = text[m.range.clone()].to_string();
        assert!(!m.masked.contains(&secret), "{} leaks in preview {}", secret, m.masked);
    }
}

#[test]
fn redacted_text_contains_no_secret() {
    let text = fixture();
    let matches = Registry::with_default_rules().scan(&text, Source::Text, |_| true);
    let ranges: Vec<_> = matches.iter().map(|m| m.range.clone()).collect();
    let out = redact_text(&text, &ranges);
    for m in &matches {
        assert!(!out.contains(&text[m.range.clone()]));
    }
    assert!(out.contains("password=███████"), "key must stay, value must go");
    assert_eq!(out.lines().count(), text.lines().count());
}

#[test]
fn disabled_rules_are_skipped() {
    let text = fixture();
    let matches = Registry::with_default_rules().scan(&text, Source::Text, |id| id != "email");
    assert!(matches.iter().all(|m| m.rule_id != "email"));
}

#[test]
fn checksum_failures_in_plain_text_are_low_confidence_and_unchecked() {
    let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/typos.txt")).unwrap();
    let text = decode_text(&bytes).unwrap();
    let doc = ivred::document::Document::from_text("typos.txt".into(), text, &Registry::with_default_rules(), |_| true);
    let expected = [
        ("iban", "IT61 X054 2811 1010 0000 0123 456"),
        ("card", "4111 1111 1111 1112"),
        ("codice_fiscale", "RSSMRA85T10A562T"),
        ("partita_iva", "12345678904"),
        ("crypto", "1BvBMSEYstWetqTFn5Au4m4GFg7xJaNVN3"),
    ];
    for (rule, s) in expected {
        let item = doc
            .items
            .iter()
            .find(|i| i.m.rule_id == rule && doc.matched_str(i) == s)
            .unwrap_or_else(|| panic!("{rule} with a typo was dropped: {s}"));
        assert_eq!(item.m.confidence, Confidence::Low, "{rule}");
        assert!(!item.checked, "{rule} must start unchecked");
    }
    // Only high-confidence matches (e.g. a phone-like run inside the IBAN)
    // start checked; the low-confidence values stay readable until ticked.
    let out = doc.redacted_text().unwrap();
    for (rule, s) in expected {
        if rule != "iban" {
            assert!(out.contains(s), "{s} was redacted without being ticked");
        }
    }
}

#[test]
fn high_confidence_overlap_does_not_hide_low_confidence_match() {
    // The IBAN has a typo (low); a phone-like run inside it is high. Both must be listed.
    let text = "IBAN: IT61 X054 2811 1010 0000 0123 456";
    let matches = Registry::with_default_rules().scan(text, Source::Text, |_| true);
    assert!(matches.iter().any(|m| m.rule_id == "iban" && m.confidence == Confidence::Low), "{matches:?}");
}

/// Random-looking strings are only flagged where no specific rule matched:
/// a known token, a labelled password or a JWT is reported by its own rule,
/// even when the catch-all match would reach past it.
#[test]
fn random_strings_never_duplicate_a_specific_rule() {
    let text = "token ghp_R7kQ2mXv9LpT4zWb8NcY3hJs6dFa1GuE5oKi/Xq7vL2pT9mRk\n\
                db_password: Kp9xL2vQ7mZt4RwBz8Yc\n\
                auth eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U\n\
                other Xq7vL2pT9mRk4sWzA1bN8cYd\n";
    let matches = Registry::with_default_rules().scan(text, Source::Text, |_| true);
    let got: Vec<_> = matches.iter().map(|m| (m.rule_id, &text[m.range.clone()])).collect();
    let entropy: Vec<_> = got.iter().filter(|(r, _)| *r == "entropy").map(|(_, s)| *s).collect();
    assert_eq!(entropy, ["Xq7vL2pT9mRk4sWzA1bN8cYd"], "{got:#?}");
    assert!(got.iter().any(|(r, _)| *r == "password"), "{got:#?}");
    assert_eq!(got.iter().filter(|(r, _)| *r == "api_keys").count(), 2, "{got:#?}");
}

/// A ticked value printed again where no rule finds it (here a password
/// repeated without its label) is listed as a ticked copy and redacted too.
#[test]
fn other_copies_of_ticked_values_are_redacted() {
    use ivred::document::Document;
    let registry = Registry::with_default_rules();
    let text = "db_password: Kp9xL2vQ7mZt\nReminder: the code is Kp9xL2vQ7mZt (in the log as kp9xl2vq7mztOK).\n";
    let mut doc = Document::from_text("a.txt".into(), zeroize::Zeroizing::new(text.into()), &registry, |_| true);
    let pw = doc.items.iter().position(|i| i.m.rule_id == "password" && i.copy_of.is_none()).unwrap();
    let copies: Vec<&str> =
        doc.items.iter().filter(|i| i.copy_of == Some(pw)).map(|i| &text[i.m.range.clone()]).collect();
    // 12 characters: also found inside a longer word.
    assert_eq!(copies, ["Kp9xL2vQ7mZt", "kp9xl2vq7mzt"]);
    assert!(doc.items.iter().filter(|i| i.copy_of.is_some()).all(|i| i.checked && i.m.rule_id == "password"));
    let out = doc.redacted_text().unwrap();
    assert!(!out.to_lowercase().contains("kp9xl2vq7mzt"), "{}", out.as_str());

    // A copy the user unticks stays unticked; unticking the value itself
    // drops its copies.
    let first = doc.items.iter().position(|i| i.copy_of.is_some()).unwrap();
    doc.items[first].checked = false;
    doc.refresh_copies();
    let states: Vec<bool> = doc.items.iter().filter(|i| i.copy_of.is_some()).map(|i| i.checked).collect();
    assert_eq!(states, [false, true]);
    doc.items[pw].checked = false;
    doc.refresh_copies();
    assert!(doc.items.iter().all(|i| i.copy_of.is_none()));
}

/// Undo puts back ticks, including those of copies; copies follow the
/// value they copy.
#[test]
fn edits_are_put_back_with_their_copies() {
    use ivred::document::Document;
    let registry = Registry::with_default_rules();
    let text = "db_password: Kp9xL2vQ7mZt
Reminder: the code is Kp9xL2vQ7mZt (in the log as kp9xl2vq7mztOK).
";
    let mut doc = Document::from_text("a.txt".into(), zeroize::Zeroizing::new(text.into()), &registry, |_| true);
    let ticks = |d: &Document| d.items.iter().map(|i| (i.copy_of.is_some(), i.checked)).collect::<Vec<_>>();
    let start = (doc.edits(), ticks(&doc));

    // A copy unticked by hand, then the value itself: its copies go.
    let copy = doc.items.iter().position(|i| i.copy_of.is_some()).unwrap();
    doc.items[copy].checked = false;
    doc.refresh_copies();
    let one_copy_off = (doc.edits(), ticks(&doc));
    let pw = doc.items.iter().position(|i| i.m.rule_id == "password" && i.copy_of.is_none()).unwrap();
    doc.items[pw].checked = false;
    doc.refresh_copies();
    assert!(doc.items.iter().all(|i| i.copy_of.is_none()));

    // Undo, undo: the copies come back, with the hand-made untick.
    doc.restore(&one_copy_off.0);
    assert_eq!(ticks(&doc), one_copy_off.1);
    doc.restore(&start.0);
    assert_eq!(ticks(&doc), start.1);
    assert_eq!(doc.edits(), start.0);

    // Edits of marks that aren't there change nothing.
    let other =
        Document::from_text("b.txt".into(), zeroize::Zeroizing::new("nothing here".into()), &registry, |_| true);
    doc.restore(&other.edits());
    assert_eq!(ticks(&doc), start.1);
}

/// Same for a text file: low-confidence items start unticked, a URL ticked.
#[test]
fn low_confidence_items_start_unticked_in_a_text_file() {
    use ivred::document::Document;
    let text = "Docs: https://example.org/docs?id=42\n\
                ref Xq7vL2pT9mRk4sWzA1bN8cYd for the build\n\
                Card 4111 1111 1111 1112\n\
                again ref Xq7vL2pT9mRk4sWzA1bN8cYd\n";
    let doc = Document::from_text(
        "a.txt".into(),
        zeroize::Zeroizing::new(text.into()),
        &Registry::with_default_rules(),
        |_| true,
    );
    let all: Vec<_> = doc.items.iter().map(|i| (i.m.rule_id, doc.matched_str(i), i.m.confidence, i.checked)).collect();
    assert!(doc.items.iter().any(|i| i.m.rule_id == "url" && i.checked), "{all:#?}");
    for rule in ["entropy", "card"] {
        let low: Vec<_> = doc.items.iter().filter(|i| i.m.rule_id == rule).collect();
        assert!(!low.is_empty(), "no {rule} item: {all:#?}");
        assert!(low.iter().all(|i| i.m.confidence == Confidence::Low && !i.checked), "{all:#?}");
    }
    assert!(doc.items.iter().all(|i| i.copy_of.is_none()), "{all:#?}");
}

/// My info saved while a document is open: re-running detection on it (what
/// the app does after Save) finds the new values without reopening it.
#[test]
fn my_info_added_after_opening_is_found_on_rescan() {
    use ivred::document::Document;
    use ivred::myinfo::{Entry, RULE_ID};
    let text = "Conduttrice: Giulia Ferraresi\nEmail: giulia.ferraresi@example.com  Tel: +39 347 555 0192\n\
                Variante: FERRARESI GIULIA, 0039 347 555 0192\n";
    let mut doc =
        Document::from_text("a.txt".into(), zeroize::Zeroizing::new(text.into()), &Registry::with_my_info(&[]), |_| {
            true
        });
    let mine = |d: &Document| -> Vec<String> {
        d.items.iter().filter(|i| i.m.rule_id == RULE_ID).map(|i| d.matched_str(i).to_string()).collect()
    };
    assert!(mine(&doc).is_empty());
    // Typed with stray spaces and a line break, as the old editor allowed.
    let entries = [Entry::new("Name", " Giulia Ferraresi \n"), Entry::new("Phone", "+39 347 555 0192  ")];
    doc.rescan(&Registry::with_my_info(&entries), |_| true);
    // The name inside the email address isn't a My info mark of its own:
    // the whole address is an email (ticked), so it is covered anyway.
    assert_eq!(mine(&doc), ["Giulia Ferraresi", "+39 347 555 0192", "FERRARESI GIULIA", "0039 347 555 0192"]);
    assert!(doc.items.iter().any(|i| i.m.rule_id == "email" && i.checked));
    assert!(doc.items.iter().filter(|i| i.m.rule_id == RULE_ID).all(|i| i.checked));
    let out = doc.redacted_text().unwrap();
    assert!(!out.contains("Ferraresi") && !out.contains("FERRARESI") && !out.contains("555 0192"), "{}", out.as_str());
}

/// Every rule, My info included, has a colour group in the Marks list.
#[test]
fn every_rule_has_a_group() {
    use ivred::detect::Group;
    let registry = Registry::with_my_info(&[]);
    for rule in registry.rules() {
        assert!(Group::of(rule.id()).is_some(), "no group for {}", rule.id());
    }
}
