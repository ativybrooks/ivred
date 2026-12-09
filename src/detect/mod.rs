//! Detection engine: a [`Rule`] trait, a [`Registry`] of rules and the
//! overlap resolution that turns raw findings into [`Match`]es.

use std::ops::Range;

pub mod rules;
pub(crate) mod util;

/// Where the text being scanned came from. OCR text can contain misread
/// characters, so checksum failures are reported as low confidence instead
/// of being dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Text,
    Ocr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidence {
    /// Shown in the panel but unchecked by default.
    Low,
    High,
}

/// A raw hit produced by a rule, before overlap resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// Byte range in the scanned text (always on char boundaries).
    pub range: Range<usize>,
    pub confidence: Confidence,
    /// Sub-type shown in the panel, e.g. "GitHub token". Empty if none.
    pub kind: &'static str,
}

impl Finding {
    pub fn new(range: Range<usize>, confidence: Confidence) -> Self {
        Self { range, confidence, kind: "" }
    }

    pub fn kind(mut self, kind: &'static str) -> Self {
        self.kind = kind;
        self
    }
}

/// A detection category. Implement this and add it to
/// [`Registry::with_default_rules`] to add a new detector.
pub trait Rule: Send + Sync {
    /// Stable identifier, e.g. `"email"`.
    fn id(&self) -> &'static str;
    /// Human readable category name shown in the UI.
    fn label(&self) -> &'static str;
    fn find(&self, text: &str, source: Source) -> Vec<Finding>;
}

/// A resolved match ready for the UI.
#[derive(Clone, Debug)]
pub struct Match {
    pub rule_id: &'static str,
    pub kind: &'static str,
    pub range: Range<usize>,
    pub confidence: Confidence,
    /// Masked preview that never shows the whole secret.
    pub masked: String,
}

pub struct Registry {
    rules: Vec<Box<dyn Rule>>,
}

/// The colour groups of the Marks list: each category gets the dot of its
/// group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Secrets,
    Money,
    Identity,
    Contact,
}

impl Group {
    /// The group of a rule (`None` for a rule not listed here yet).
    pub fn of(rule_id: &str) -> Option<Group> {
        Some(match rule_id {
            "api_keys" | "password" | "combo_list" | "seed_phrase" | "entropy" => Group::Secrets,
            "iban" | "bic" | "card" | "crypto" | "partita_iva" => Group::Money,
            "codice_fiscale" | "mrz" | "id_numbers" | "birth_date" | "plate" | "myinfo" => Group::Identity,
            "email" | "phone" | "url" | "ip" => Group::Contact,
            _ => return None,
        })
    }

    /// Index into the palette's group colours.
    pub fn index(self) -> usize {
        self as usize
    }
}

/// Rules that only flag what no specific rule found. They run last, and a
/// match of theirs is dropped when it overlaps any other match.
const CATCH_ALL: [&str; 1] = ["entropy"];

impl Registry {
    pub fn new(rules: Vec<Box<dyn Rule>>) -> Self {
        Self { rules }
    }

    /// All v1 rules. Order matters: when two findings overlap and have the
    /// same confidence, the rule listed first wins.
    pub fn with_default_rules() -> Self {
        use rules::*;
        Self::new(vec![
            Box::new(keys::ApiKeys),
            // Before passwords: a URL with a password in it is redacted whole.
            Box::new(url::Urls),
            Box::new(password::Passwords),
            Box::new(combo::ComboList),
            Box::new(email::Emails),
            Box::new(iban::Iban),
            Box::new(iban::Bic),
            Box::new(card::CreditCards),
            Box::new(italian::CodiceFiscale),
            Box::new(ids::Mrz),
            Box::new(ids::IdNumbers),
            Box::new(personal::BirthDates),
            Box::new(personal::Plates),
            Box::new(italian::PartitaIva),
            Box::new(crypto::CryptoWallets),
            Box::new(seed::SeedPhrases),
            Box::new(ip::IpAddresses),
            Box::new(phone::PhoneNumbers),
            Box::new(entropy::HighEntropy),
        ])
    }

    /// The default rules with the user's "My info" details first. A value
    /// that is both (an email address in My info) is listed under both.
    pub fn with_my_info(entries: &[crate::myinfo::Entry]) -> Self {
        let mut r = Self::with_default_rules();
        r.rules.insert(0, Box::new(crate::myinfo::MyInfo::new(entries)));
        r
    }

    pub fn rules(&self) -> &[Box<dyn Rule>] {
        &self.rules
    }

    /// Catch-all rules (random-looking strings) give way to any other rule.
    pub fn is_catch_all(id: &str) -> bool {
        CATCH_ALL.contains(&id)
    }

    pub fn label_of(&self, id: &str) -> &'static str {
        self.rules.iter().find(|r| r.id() == id).map_or("", |r| r.label())
    }

    /// Runs every enabled rule and resolves overlaps. Matches come back sorted
    /// by start position. Only a low-confidence match can overlap another
    /// (a high-confidence one), never fully inside it.
    pub fn scan(&self, text: &str, source: Source, enabled: impl Fn(&str) -> bool) -> Vec<Match> {
        let mut all: Vec<(usize, &'static str, Finding)> = Vec::new();
        for (prio, rule) in self.rules.iter().enumerate() {
            if !enabled(rule.id()) {
                continue;
            }
            for f in rule.find(text, source) {
                if !f.range.is_empty() {
                    all.push((prio, rule.id(), f));
                }
            }
        }

        // High confidence first, then rule priority, then position, then longest.
        all.sort_by(|a, b| {
            b.2.confidence
                .cmp(&a.2.confidence)
                .then(a.0.cmp(&b.0))
                .then(a.2.range.start.cmp(&b.2.range.start))
                .then(b.2.range.len().cmp(&a.2.range.len()))
        });

        // Matches of the same confidence never overlap. A low-confidence match
        // may partly overlap a high-confidence one: it is kept (unchecked) so
        // e.g. a phone-like run inside an IBAN with a typo can't hide the IBAN.
        // It is only dropped when a high-confidence match fully covers it.
        // Catch-all rules (random-looking strings) give way to any match of
        // another rule they touch: that string is already caught.
        // My info is the user's own list, not a kind of value: its matches
        // and other rules' don't push each other out, so an email address
        // in My info is also listed as an email address.
        let overlaps = |a: &Range<usize>, b: &Range<usize>| a.start < b.end && b.start < a.end;
        let mine = |id: &str| id == crate::myinfo::RULE_ID;
        let mut accepted: Vec<(&'static str, Finding)> = Vec::new();
        for (_, id, f) in all {
            let conflict = accepted.iter().any(|(gid, g)| {
                if mine(id) != mine(gid) && !CATCH_ALL.contains(&id) && !CATCH_ALL.contains(gid) {
                    false
                } else if CATCH_ALL.contains(&id) || g.confidence == f.confidence {
                    overlaps(&f.range, &g.range)
                } else {
                    g.range.start <= f.range.start && f.range.end <= g.range.end
                }
            });
            if !conflict {
                accepted.push((id, f));
            }
        }
        // A My info value inside a longer match of another rule is part of
        // something else ("giulia.ferraresi" in giulia.ferraresi@example.org,
        // someone else's address): that rule already covers it.
        let inside = |f: &Finding| {
            accepted.iter().any(|(gid, g)| {
                !mine(gid)
                    && !CATCH_ALL.contains(gid)
                    && g.range.start <= f.range.start
                    && f.range.end <= g.range.end
                    && g.range != f.range
            })
        };
        let drop: Vec<bool> = accepted.iter().map(|(id, f)| mine(id) && inside(f)).collect();
        let mut drop = drop.into_iter();
        accepted.retain(|_| !drop.next().unwrap_or(false));
        accepted.sort_by_key(|(_, f)| f.range.start);

        accepted
            .into_iter()
            .map(|(rule_id, f)| Match {
                rule_id,
                kind: f.kind,
                masked: crate::mask::mask(rule_id, f.kind, &text[f.range.clone()]),
                range: f.range,
                confidence: f.confidence,
            })
            .collect()
    }
}
