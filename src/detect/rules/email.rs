use super::lazy_regex;
use crate::detect::util::standalone;
use crate::detect::{Confidence, Finding, Rule, Source};

lazy_regex!(
    RE,
    r"(?i)[a-z0-9][a-z0-9._%+\-]{0,63}@[a-z0-9](?:[a-z0-9\-]{0,61}[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9\-]{0,61}[a-z0-9])?)*\.[a-z]{2,24}"
);

pub struct Emails;

impl Rule for Emails {
    fn id(&self) -> &'static str {
        "email"
    }
    fn label(&self) -> &'static str {
        "Email addresses"
    }
    fn find(&self, text: &str, _source: Source) -> Vec<Finding> {
        RE.find_iter(text)
            .map(|m| m.range())
            .filter(|r| standalone(text, r, |c| c.is_alphanumeric() || "._%+-@".contains(c)))
            .map(|r| Finding::new(r, Confidence::High))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::rules::test_util::strs;

    #[test]
    fn finds_emails() {
        let t = "Write to mario.rossi+test@example.it or <info@sub.example.com>.";
        assert_eq!(strs(&Emails, t), ["mario.rossi+test@example.it", "info@sub.example.com"]);
    }

    #[test]
    fn ignores_non_emails() {
        assert!(strs(&Emails, "user@localhost and @handle and a@b").is_empty());
    }
}
