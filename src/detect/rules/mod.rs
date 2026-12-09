//! v1 detection rules, one module per category.

pub mod card;
pub mod combo;
pub mod crypto;
pub mod email;
pub mod entropy;
pub mod iban;
pub mod ids;
pub mod ip;
pub mod italian;
pub mod keys;
pub mod password;
pub mod personal;
pub mod phone;
pub mod seed;
pub mod url;

/// Compiles a regex once, on first use.
macro_rules! lazy_regex {
    ($name:ident, $re:expr) => {
        static $name: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new($re).expect("valid regex"));
    };
}
pub(crate) use lazy_regex;

#[cfg(test)]
pub(crate) mod test_util {
    use crate::detect::{Confidence, Rule, Source};

    /// Returns the matched substrings with their confidence.
    pub fn hits(rule: &dyn Rule, text: &str, source: Source) -> Vec<(String, Confidence)> {
        rule.find(text, source).into_iter().map(|f| (text[f.range].to_string(), f.confidence)).collect()
    }

    pub fn strs(rule: &dyn Rule, text: &str) -> Vec<String> {
        hits(rule, text, Source::Text).into_iter().map(|h| h.0).collect()
    }
}
