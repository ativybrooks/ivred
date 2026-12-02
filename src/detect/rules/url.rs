//! URLs with a scheme, www. links and .onion addresses (with or without scheme).

use super::lazy_regex;
use crate::detect::util::{char_before, trim_trailing_punct};
use crate::detect::{Confidence, Finding, Rule, Source};

lazy_regex!(
    RE,
    r#"(?i)\b(?:(?:https?|ftp|wss?)://[^\s<>"'`]+|www\.[a-z0-9\-]+(?:\.[a-z0-9\-]+)+[^\s<>"'`]*|(?:[a-z0-9\-]+\.)*[a-z2-7]{16}(?:[a-z2-7]{40})?\.onion\b[^\s<>"'`]*)"#
);

pub struct Urls;

impl Rule for Urls {
    fn id(&self) -> &'static str {
        "url"
    }
    fn label(&self) -> &'static str {
        "URLs"
    }
    fn find(&self, text: &str, _source: Source) -> Vec<Finding> {
        RE.find_iter(text)
            .filter(|m| !char_before(text, m.start()).is_some_and(|c| c == '@' || c == '.'))
            .filter_map(|m| {
                let end = m.start() + trim_trailing_punct(m.as_str());
                let s = &text[m.start()..end];
                let kind = if s.to_ascii_lowercase().contains(".onion") { "Onion link" } else { "" };
                (s.len() > 4).then(|| Finding::new(m.start()..end, Confidence::High).kind(kind))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::rules::test_util::strs;

    #[test]
    fn finds_urls() {
        let onion = "abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwx.onion";
        let t =
            format!("See https://example.com/a?b=1&c=2. Or (www.example.org/path), and http://{onion}/x and {onion}.");
        assert_eq!(
            strs(&Urls, &t),
            [
                "https://example.com/a?b=1&c=2".to_string(),
                "www.example.org/path".to_string(),
                format!("http://{onion}/x"),
                onion.to_string(),
            ]
        );
    }

    #[test]
    fn v2_onion() {
        assert_eq!(strs(&Urls, "at expyuzz4wqqyqhjn.onion today"), ["expyuzz4wqqyqhjn.onion"]);
    }
}
