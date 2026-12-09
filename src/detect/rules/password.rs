//! Passwords in `key=value` / `key: value` patterns. Only the value is
//! redacted; the key stays visible.

use super::lazy_regex;
use crate::detect::{Confidence, Finding, Rule, Source};

// The key may have a prefix ("db_password", "client-secret") or a numeric
// suffix ("password_2"); other suffixes ("password_hash") are not values.
lazy_regex!(
    KEY,
    r#"(?i)\b(?:[a-z0-9]+[_-])*(?:pass(?:word|wd|phrase)?|pwd|psw|pw|secret)(?:[_-]?\d+)?\b["']?[ \t]*([:=])[ \t]*"#
);
lazy_regex!(URL_CREDENTIALS, r#"(?i)\b[a-z][a-z0-9+.\-]{1,30}://[^\s:/@"'<>]*:([^\s/"'<>]+)@[a-z0-9\[]"#);

pub struct Passwords;

impl Rule for Passwords {
    fn id(&self) -> &'static str {
        "password"
    }
    fn label(&self) -> &'static str {
        "Passwords"
    }
    fn find(&self, text: &str, _source: Source) -> Vec<Finding> {
        let mut out = Vec::new();
        for c in KEY.captures_iter(text) {
            let start = c.get(0).expect("whole match").end();
            let rest = &text[start..];
            let line = rest.split(['\r', '\n']).next().unwrap_or("");

            let range = if let Some(q) = line.chars().next().filter(|q| *q == '"' || *q == '\'') {
                // Quoted: up to the closing quote, or end of line if unterminated.
                let inner = &line[1..];
                let len = inner.find(q).unwrap_or(inner.len());
                start + 1..start + 1 + len
            } else if &c[1] == ":" {
                // "password: ..." usually runs to the end of the line. Over-redacting
                // beats leaking a passphrase with spaces.
                start..start + line.trim_end().len()
            } else {
                // key=value: stops at whitespace or common delimiters (JSON),
                // and at & or ; only where another key=value follows (URL
                // query, connection string): "Tr0ub4dor&3xq" is one password.
                start..start + value_len(line)
            };
            if !range.is_empty() {
                out.push(Finding::new(range, Confidence::High));
            }
        }
        // scheme://user:password@host (database URLs, connection strings).
        // The password may itself contain ':' or '@'; the host follows the
        // last '@' before any '/', whitespace or quote.
        for c in URL_CREDENTIALS.captures_iter(text) {
            out.push(Finding::new(c.get(1).expect("group 1").range(), Confidence::High).kind("URL password"));
        }
        out
    }
}

/// The length of an unquoted `key=value` value at the start of `line`.
fn value_len(line: &str) -> usize {
    lazy_regex!(NEXT_KEY, r"^[A-Za-z0-9_.\-]+=");
    for (i, c) in line.char_indices() {
        match c {
            ' ' | '\t' | ',' | '"' | '\'' | ')' | ']' | '}' | '<' => return i,
            '&' | ';' => {
                let after = &line[i + 1..];
                if after.is_empty() || after.starts_with([' ', '\t']) || NEXT_KEY.is_match(after) {
                    return i;
                }
            }
            _ => {}
        }
    }
    line.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::rules::test_util::strs;

    #[test]
    fn value_only() {
        let t = "user=bob password=hunter2 next\nPassword: correct horse battery\n\
                 {\"password\": \"s3cr3t!\"}\nhttps://x.y/?pwd=abc&x=1\nServer=db;Pwd=p@ss;";
        assert_eq!(strs(&Passwords, t), ["hunter2", "correct horse battery", "s3cr3t!", "abc", "p@ss"]);
    }

    #[test]
    fn ampersand_and_semicolon_inside_a_value() {
        let t =
            "db_password=Tr0ub4dor&3xq\nPWD=a;b;c next\nhttps://x.y/?pwd=abc&user=bob\nServer=db;Pwd=p@ss;Database=x";
        assert_eq!(strs(&Passwords, t), ["Tr0ub4dor&3xq", "a;b;c", "abc", "p@ss"]);
    }

    #[test]
    fn prefixed_and_numbered_keys() {
        let t = "{\"db_password\": \"a1\", \"password_2\": \"b2\"}\nSMTP-PASS=c3\nclient_secret: d4";
        assert_eq!(strs(&Passwords, t), ["a1", "b2", "c3", "d4"]);
    }

    #[test]
    fn ignores_labels_without_value() {
        assert!(strs(&Passwords, "Password:\nUsername: bob\npassword_hash=xyz").is_empty());
    }

    #[test]
    fn passwords_in_urls() {
        for (t, want) in [
            ("DATABASE_URL=postgres://app:s3cr3t-Pa55@db.example.com:5432/app", "s3cr3t-Pa55"),
            ("mongodb+srv://admin:Fake:P@ss@cluster0.example.net/test", "Fake:P@ss"),
            ("redis://:FakeRedisPass@127.0.0.1:6379", "FakeRedisPass"),
            ("see https://user:hunter2@example.org/x.", "hunter2"),
        ] {
            assert_eq!(strs(&Passwords, t), [want], "{t}");
        }
        // No password: user@host, a port, an email address.
        for t in ["ssh://git@example.com:22/repo", "http://example.com:8080/a", "mailto:anna@example.com"] {
            assert!(strs(&Passwords, t).is_empty(), "{t}");
        }
    }
}
