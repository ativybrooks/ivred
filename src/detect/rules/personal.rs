//! Dates of birth and licence plates, only next to their labels: a date or
//! a short code alone says nothing about a person.

use super::lazy_regex;
use crate::detect::util::label_before;
use crate::detect::{Confidence, Finding, Rule, Source};

lazy_regex!(
    DOB_LABEL,
    // Words may be joined by '_' (JSON keys: "date_of_birth_0"); then any
    // of : ; , = " before the date (CSV cells, key/value pairs).
    r#"(?i)\b(?:nat[oa](?:/a)?[\s_]+(?:il|a\s+\S+\s+il)|data[\s_]+(?:di[\s_]+)?nascita|d\.o\.b\.?|dob|date[\s_]+of[\s_]+birth|birth[\s_]*date|born(?:\s+on)?|geboren(?:\s+am)?|geburtsdatum|fecha[\s_]+de[\s_]+nacimiento|date[\s_]+de[\s_]+naissance|n[ée]e?\s+le)(?:_\d+)?\b[\s:;,.=\-"']*"#
);
const MONTHS: &str = "gen(?:naio)?|feb(?:braio)?|mar(?:zo)?|apr(?:ile)?|mag(?:gio)?|giu(?:gno)?|lug(?:lio)?|ago(?:sto)?|set(?:tembre)?|ott(?:obre)?|nov(?:embre)?|dic(?:embre)?|jan(?:uary)?|february|march|april|may|june?|july?|aug(?:ust)?|sep(?:t(?:ember)?)?|oct(?:ober)?|november|dec(?:ember)?";
static DATE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(&format!(
        r"(?i)^(?:\d{{1,2}}[/.\-]\d{{1,2}}[/.\-]\d{{2,4}}|\d{{4}}[/.\-]\d{{1,2}}[/.\-]\d{{1,2}}|\d{{1,2}}\s+(?:{MONTHS})\.?\s+\d{{4}}|(?:{MONTHS})\.?\s+\d{{1,2}},?\s+\d{{4}})\b"
    ))
    .expect("valid regex")
});

pub struct BirthDates;

impl Rule for BirthDates {
    fn id(&self) -> &'static str {
        "birth_date"
    }
    fn label(&self) -> &'static str {
        "Dates of birth"
    }
    fn find(&self, text: &str, _source: Source) -> Vec<Finding> {
        DOB_LABEL
            .find_iter(text)
            .filter_map(|l| {
                // Right after the label, or (form layout) at the start of the next line.
                DATE.find(&text[l.end()..]).map(|d| l.end() + d.start()..l.end() + d.end())
            })
            .map(|r| Finding::new(r, Confidence::High))
            .collect()
    }
}

// Italian plates since 1994 ("AB 123 CD"); older and foreign plates vary
// too much to tell from other codes.
lazy_regex!(PLATE, r"\b[A-HJ-NPR-TV-Z]{2}[ \-]?\d{3}[ \-]?[A-HJ-NPR-TV-Z]{2}\b");
lazy_regex!(
    PLATE_LABEL,
    r"(?i)\b(?:targa|targhe|plate|licen[cs]e\s+plate|kennzeichen|immatricolazione|matricula|immatriculation)\b"
);

pub struct Plates;

impl Rule for Plates {
    fn id(&self) -> &'static str {
        "plate"
    }
    fn label(&self) -> &'static str {
        "Licence plates"
    }
    fn find(&self, text: &str, _source: Source) -> Vec<Finding> {
        PLATE
            .find_iter(text)
            .filter(|m| label_before(&PLATE_LABEL, text, m.start(), 1))
            .map(|m| Finding::new(m.range(), Confidence::High))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::rules::test_util::strs;

    #[test]
    fn birth_dates_after_labels() {
        for (t, want) in [
            ("Mario Rossi, nato il 12/03/1985 a Roma", "12/03/1985"),
            ("Data di nascita: 1985-03-12", "1985-03-12"),
            ("DOB 12.03.85", "12.03.85"),
            ("Date of birth:\n12 March 1985", "12 March 1985"),
            ("nata a Bari il 3 mag 1990", "3 mag 1990"),
            ("Geburtsdatum: 12.03.1985", "12.03.1985"),
            ("born on March 12, 1985", "March 12, 1985"),
            ("Rossi;Date of birth;1991-03-22", "1991-03-22"),
            (r#""date_of_birth_0": "30/03/1977","#, "30/03/1977"),
        ] {
            assert_eq!(strs(&BirthDates, t), [want], "{t}");
        }
        // Other dates are not birth dates.
        for t in ["Data: 12/03/2024", "Scadenza 12/03/2030", "DOB:\nsee attached", "nato il giorno dopo"] {
            assert!(strs(&BirthDates, t).is_empty(), "{t}");
        }
    }

    #[test]
    fn plates_after_labels() {
        assert_eq!(strs(&Plates, "Targa: AB 123 CD"), ["AB 123 CD"]);
        assert_eq!(strs(&Plates, "veicolo targato\nTarga\nFX-456-KL"), ["FX-456-KL"]);
        assert_eq!(strs(&Plates, r#""targa_7": "LJ692WH""#), ["LJ692WH"]);
        assert!(strs(&Plates, "Codice AB123CD").is_empty());
        // I, O, Q and U are not used.
        assert!(strs(&Plates, "Targa IO 123 QU").is_empty());
    }
}
