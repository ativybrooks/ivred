//! API keys and tokens: AWS, GitHub, GitLab, OpenAI/Anthropic, npm, PyPI,
//! Hugging Face, Twilio, SendGrid, Azure, Shopify and more, JWTs and PEM
//! private key blocks.

use super::lazy_regex;
use crate::detect::{Confidence, Finding, Rule, Source};

lazy_regex!(PEM_BEGIN, r"-----BEGIN[A-Z0-9 ]*PRIVATE KEY-----");
lazy_regex!(PEM_END, r"-----END[A-Z0-9 ]*PRIVATE KEY-----");
lazy_regex!(AWS_ID, r"\b(?:AKIA|ASIA|ABIA|ACCA)[0-9A-Z]{16}\b");
lazy_regex!(AWS_SECRET, r#"(?i)aws_?secret_?(?:access_?)?key["']?\s*[:=]\s*["']?([A-Za-z0-9/+=]{40})\b"#);
lazy_regex!(GITHUB, r"\b(?:(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{36,255}|github_pat_[A-Za-z0-9_]{22,255})");
lazy_regex!(ANTHROPIC, r"\bsk-ant-[A-Za-z0-9_\-]{20,}");
lazy_regex!(OPENAI, r"\bsk-(?:proj-|svcacct-|admin-)?[A-Za-z0-9_\-]{20,}");
lazy_regex!(JWT, r"\beyJ[A-Za-z0-9_\-]{8,}\.eyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]*");
lazy_regex!(DISCORD, r"\b[MNO][A-Za-z0-9_\-]{23,27}\.[A-Za-z0-9_\-]{6}\.[A-Za-z0-9_\-]{27,38}");
lazy_regex!(DISCORD_MFA, r"\bmfa\.[A-Za-z0-9_\-]{80,90}");
lazy_regex!(SLACK, r"\b(?:xox[abeposr]-[0-9A-Za-z\-]{10,}|xapp-\d-[A-Z0-9]+-\d+-[a-f0-9]{20,})");
// Secret and restricted keys, webhook secrets. Publishable keys (pk_) are
// public by design and not reported.
lazy_regex!(STRIPE, r"\b(?:(?:sk|rk)_(?:live|test)_[0-9A-Za-z]{10,99}|whsec_[0-9A-Za-z]{32,})\b");
lazy_regex!(GOOGLE, r"\bAIza[0-9A-Za-z_\-]{35}");
// OCR often reads the capital I of "AIza" as l or 1.
lazy_regex!(GOOGLE_OCR, r"\bA[l1]za[0-9A-Za-z_\-]{35}");
lazy_regex!(TELEGRAM, r"\b\d{8,10}:AA[0-9A-Za-z_\-]{33}");
lazy_regex!(GITLAB, r"\bgl(?:pat|ptt|dt|rt|cbt|imt|oas|soat|ffct)-[0-9A-Za-z_\-]{20,64}");
lazy_regex!(NPM, r"\bnpm_[A-Za-z0-9]{36}\b");
// "pypi-" + base64 of a macaroon whose location is pypi.org.
lazy_regex!(PYPI, r"\bpypi-AgEIcHlwaS5vcmc[A-Za-z0-9_\-]{50,}");
lazy_regex!(HUGGING_FACE, r"\bhf_[A-Za-z]{34}\b");
// API key SID (SK...) and account SID (AC...): 32 lowercase hex digits.
lazy_regex!(TWILIO, r"\b(?:SK|AC)[0-9a-f]{32}\b");
lazy_regex!(SENDGRID, r"\bSG\.[A-Za-z0-9_\-]{22}\.[A-Za-z0-9_\-]{43}");
// Storage / Service Bus keys in connection strings, and Entra ID client
// secrets ("abc8Q~...").
lazy_regex!(AZURE_KEY, r"(?i)\b(?:AccountKey|SharedAccessKey)=([A-Za-z0-9+/]{40,86}={0,2})");
lazy_regex!(AZURE_SECRET, r"\b[A-Za-z0-9_~.\-]{3}\dQ~[A-Za-z0-9_~.\-]{31,34}");
lazy_regex!(SHOPIFY, r"\bshp(?:at|ca|pa|ss)_[a-fA-F0-9]{32}\b");

/// Characters a token can contain besides letters and digits.
const TOKEN: &str = "_-";

/// The match is not followed by more token characters. (A trailing `\b`
/// can't do this: it fails when a token ends in `-` or `_`, and those
/// tokens were missed.)
fn ends(text: &str, m: &regex::Match, extra: &str) -> bool {
    text[m.end()..].chars().next().is_none_or(|c| !c.is_ascii_alphanumeric() && !extra.contains(c))
}
lazy_regex!(
    SPLIT_START,
    r"\b(?:gh[pousr]_|github_pat_|sk-|AKIA|ASIA|xox[abeposr]-|(?:sk|rk)_(?:live|test)_|A[Il1]za)[A-Za-z0-9_\-]*"
);

/// Decodes unpadded base64 / base64url (Discord token user-ID segment).
fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    };
    let (mut out, mut acc, mut bits) = (Vec::new(), 0u32, 0);
    for c in s.trim_end_matches('=').bytes() {
        acc = (acc << 6) | u32::from(val(c)?);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// The first segment of a Discord token is the base64 of the numeric user ID.
fn discord_valid(token: &str) -> bool {
    let id = token.split('.').next().and_then(base64_decode).unwrap_or_default();
    (17..=20).contains(&id.len()) && id.iter().all(u8::is_ascii_digit)
}

pub struct ApiKeys;

impl Rule for ApiKeys {
    fn id(&self) -> &'static str {
        "api_keys"
    }
    fn label(&self) -> &'static str {
        "API keys & tokens"
    }
    fn find(&self, text: &str, source: Source) -> Vec<Finding> {
        let high = |r, kind| Finding::new(r, Confidence::High).kind(kind);
        let mut out = Vec::new();

        // A BEGIN without an END (truncated paste) redacts to the end of the text.
        for m in PEM_BEGIN.find_iter(text) {
            let end = PEM_END.find_at(text, m.end()).map_or(text.len(), |e| e.end());
            out.push(high(m.start()..end, "Private key"));
        }
        out.extend(AWS_ID.find_iter(text).map(|m| high(m.range(), "AWS access key")));
        for c in AWS_SECRET.captures_iter(text) {
            out.push(high(c.get(1).expect("group 1").range(), "AWS secret key"));
        }
        out.extend(GITHUB.find_iter(text).filter(|m| ends(text, m, "_")).map(|m| high(m.range(), "GitHub token")));
        out.extend(ANTHROPIC.find_iter(text).map(|m| high(m.range(), "Anthropic key")));
        out.extend(
            OPENAI
                .find_iter(text)
                .filter(|m| !m.as_str().starts_with("sk-ant-"))
                .map(|m| high(m.range(), "OpenAI key")),
        );
        out.extend(JWT.find_iter(text).map(|m| high(m.range(), "JWT")));
        out.extend(
            DISCORD
                .find_iter(text)
                .filter(|m| ends(text, m, TOKEN) && discord_valid(m.as_str()))
                .map(|m| high(m.range(), "Discord token")),
        );
        out.extend(
            DISCORD_MFA.find_iter(text).filter(|m| ends(text, m, TOKEN)).map(|m| high(m.range(), "Discord token")),
        );
        out.extend(SLACK.find_iter(text).map(|m| high(m.range(), "Slack token")));
        out.extend(STRIPE.find_iter(text).map(|m| high(m.range(), "Stripe key")));
        out.extend(GOOGLE.find_iter(text).filter(|m| ends(text, m, TOKEN)).map(|m| high(m.range(), "Google API key")));
        if source == Source::Ocr {
            out.extend(
                GOOGLE_OCR.find_iter(text).filter(|m| ends(text, m, TOKEN)).map(|m| high(m.range(), "Google API key")),
            );
        }
        out.extend(
            TELEGRAM.find_iter(text).filter(|m| ends(text, m, TOKEN)).map(|m| high(m.range(), "Telegram bot token")),
        );
        for (re, kind) in [
            (&GITLAB, "GitLab token"),
            (&NPM, "npm token"),
            (&PYPI, "PyPI token"),
            (&HUGGING_FACE, "Hugging Face token"),
            (&TWILIO, "Twilio key"),
            (&SENDGRID, "SendGrid key"),
            (&AZURE_SECRET, "Azure secret"),
            (&SHOPIFY, "Shopify token"),
        ] {
            out.extend(re.find_iter(text).filter(|m| ends(text, m, TOKEN)).map(|m| high(m.range(), kind)));
        }
        for c in AZURE_KEY.captures_iter(text) {
            out.push(high(c.get(1).expect("group 1").range(), "Azure key"));
        }
        if source == Source::Ocr {
            out.extend(split_tokens(text));
        }
        out
    }
}

/// OCR often inserts spaces into long tokens ("ghp_al B2a1 B2a1 …"). On OCR
/// text, a known prefix followed by token-looking chunks is joined back.
fn split_tokens(text: &str) -> Vec<Finding> {
    // A chunk continues the token if it has a digit or mixed case: real words
    // ("is", "token", "the") end it.
    let tokenish = |s: &str| {
        s.len() >= 2
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            && (s.bytes().any(|b| b.is_ascii_digit())
                || (s.bytes().any(|b| b.is_ascii_uppercase()) && s.bytes().any(|b| b.is_ascii_lowercase())))
    };
    let mut out = Vec::new();
    for m in SPLIT_START.find_iter(text) {
        let mut end = m.end();
        let mut chars = m.as_str().len();
        let mut rest = &text[end..];
        while let Some(after_space) = rest.strip_prefix(' ') {
            let chunk_len = after_space.find(|c: char| c.is_whitespace()).unwrap_or(after_space.len());
            let chunk = &after_space[..chunk_len];
            if !tokenish(chunk) {
                break;
            }
            end += 1 + chunk_len;
            chars += chunk_len;
            rest = &text[end..];
        }
        if end > m.end() && chars >= 24 {
            let s = m.as_str();
            let kind = if s.starts_with("gh") || s.starts_with("github") {
                "GitHub token"
            } else if s.starts_with("sk-") {
                "API key"
            } else if s.starts_with("xox") {
                "Slack token"
            } else if s.starts_with("sk_") || s.starts_with("rk_") {
                "Stripe key"
            } else if s.get(2..4) == Some("za") {
                "Google API key"
            } else {
                "AWS access key"
            };
            out.push(Finding::new(m.start()..end, Confidence::High).kind(kind));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(t: &str) -> Vec<(&'static str, String)> {
        ApiKeys.find(t, Source::Text).into_iter().map(|f| (f.kind, t[f.range].to_string())).collect()
    }

    #[test]
    fn finds_tokens() {
        let gh = format!("ghp_{}", "a1B2".repeat(9));
        let ant = format!("sk-ant-api03-{}", "x9Y8_z7-".repeat(4));
        let oai = format!("sk-proj-{}", "Q1w2E3r4".repeat(4));
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dummysig_123";
        let t = format!("id=AKIAIOSFODNN7EXAMPLE gh={gh} a={ant} o={oai} jwt {jwt}");
        let k = kinds(&t);
        assert!(k.contains(&("AWS access key", "AKIAIOSFODNN7EXAMPLE".into())));
        assert!(k.contains(&("GitHub token", gh)));
        assert!(k.contains(&("Anthropic key", ant)));
        assert!(k.contains(&("OpenAI key", oai)));
        assert!(k.contains(&("JWT", jwt.into())));
        assert_eq!(k.len(), 5, "{k:?}");
    }

    /// Fake tokens are assembled at run time so no token-shaped literal is in
    /// the source (keeps secret scanners quiet; none of these are real).
    #[test]
    fn finds_service_tokens() {
        // base64("123456789012345678"), a made-up Discord user ID.
        let discord = format!("{}.{}.{}", "MTIzNDU2Nzg5MDEyMzQ1Njc4", "Gh1jKl", "x".repeat(20) + "Ab3_-9Z");
        let mfa = format!("mfa.{}", "Zz09_-aB".repeat(11));
        let slack = format!("xox{}-{}-{}-{}", "b", "12345678901", "1234567890123", "fakeFAKEfake1234FAKEfake");
        let stripe = format!("sk_{}_{}", "live", "51Fake0Key1Not2Real3Value4");
        let google = format!("AI{}{}", "za", "SyFAKE-key_0123456789abcdefghijklmn");
        let telegram = format!("{}:{}{}", "123456789", "AA", "Fake_Telegram-Bot-Token0123456789");
        let t = format!("d={discord} m={mfa} s={slack} st={stripe} g={google} tg={telegram}");
        let k = kinds(&t);
        for (kind, v) in [
            ("Discord token", &discord),
            ("Discord token", &mfa),
            ("Slack token", &slack),
            ("Stripe key", &stripe),
            ("Google API key", &google),
            ("Telegram bot token", &telegram),
        ] {
            assert!(k.contains(&(kind, v.clone())), "{kind} {v} not in {k:?}");
        }
        assert_eq!(k.len(), 6, "{k:?}");
        // A dotted string whose first part is not a base64 user ID is not a Discord token.
        let fake = format!("{}.{}.{}", "Mabcdefghijklmnopqrstuvw", "Gh1jKl", "x".repeat(27));
        assert!(kinds(&fake).is_empty(), "{:?}", kinds(&fake));
        // Publishable Stripe keys are public and not reported.
        assert!(kinds(&format!("pk_{}_{}", "live", "51Fake0Key1Not2Real3Value4")).is_empty());
    }

    /// Tokens may end in `-` or `_` (a trailing `\b` used to miss them), and
    /// a token-shaped run that continues past the allowed length is still
    /// not a token.
    #[test]
    fn tokens_ending_in_dash_or_underscore() {
        let discord = format!("{}.{}.{}", "MTIzNDU2Nzg5MDEyMzQ1Njc4", "Gh1jKl", "x".repeat(26) + "-");
        let mfa = format!("mfa.{}", "Zz09aBcD".repeat(10) + "_");
        let google = format!("AI{}{}", "za", "SyFAKE0key0123456789abcdefghijklmn-");
        let telegram = format!("{}:{}{}", "123456789", "AA", "FakeTelegramBotToken0123456789ab_");
        let github = format!("github_pat_{}", "11FAKE0fake_".repeat(3));
        for (kind, v) in [
            ("Discord token", &discord),
            ("Discord token", &mfa),
            ("Google API key", &google),
            ("Telegram bot token", &telegram),
            ("GitHub token", &github),
        ] {
            for t in [v.clone(), format!("key: {v}\r\n"), format!("({v}).")] {
                assert_eq!(kinds(&t), [(kind, v.clone())], "{t:?}");
            }
            // One more token character: too long for the format.
            let longer = format!("{v}{}", if kind == "GitHub token" { "a".repeat(250) } else { "Q".repeat(60) });
            assert!(!kinds(&longer).iter().any(|(k, _)| *k == kind), "{longer} {:?}", kinds(&longer));
        }
    }

    #[test]
    fn ocr_split_token_is_joined_back() {
        let t = "token ghp_al B2a1 B2a1 B2a1 B2a1 B2a1 B2a1 B2a1 B2a182 is mine";
        let f = ApiKeys.find(t, Source::Ocr);
        assert_eq!(f.len(), 1);
        assert_eq!(&t[f[0].range.clone()], "ghp_al B2a1 B2a1 B2a1 B2a1 B2a1 B2a1 B2a1 B2a182");
        // Not on plain text, and not for short prefixes followed by words.
        assert!(ApiKeys.find(t, Source::Text).is_empty());
        assert!(ApiKeys.find("ask sk-learn is a library", Source::Ocr).is_empty());
    }

    #[test]
    fn finds_more_service_tokens() {
        // Made up, assembled at run time like the others.
        let gitlab = format!("gl{}-{}", "pat", "Fake0Token_fake-1234");
        let npm = format!("np{}_{}", "m", "FakeNpmToken0123456789abcdefghijklmn");
        let pypi = format!("py{}-{}{}", "pi", "AgEIcHlwaS5vcmc", "CJfakeFAKEfake0123456789-_".repeat(2));
        let hf = format!("h{}_{}", "f", "FakeHuggingFaceTokenabcdefghijklmn");
        let twilio = format!("S{}{}", "K", "0123456789abcdef".repeat(2));
        let sendgrid =
            format!("S{}.{}.{}", "G", "Fake_SendGrid-Key01234", "Fake0SendGrid0Secret0Part0abcdefghijklmnopq");
        let azure = format!("abc8{}~{}", "Q", "Fake.Azure_Client-Secret0123456");
        let shopify = format!("shp{}_{}", "at", "0123456789abcdef".repeat(2));
        let t = format!("{gitlab} {npm} {pypi} {hf} {twilio} {sendgrid} {azure} {shopify}");
        let k = kinds(&t);
        for (kind, v) in [
            ("GitLab token", &gitlab),
            ("npm token", &npm),
            ("PyPI token", &pypi),
            ("Hugging Face token", &hf),
            ("Twilio key", &twilio),
            ("SendGrid key", &sendgrid),
            ("Azure secret", &azure),
            ("Shopify token", &shopify),
        ] {
            assert!(k.contains(&(kind, v.clone())), "{kind} {v} not in {k:?}");
        }
        assert_eq!(k.len(), 8, "{k:?}");
        let key = "FakeAzureStorageKey0123456789+/".repeat(3)[..86].to_string() + "==";
        let conn = format!("DefaultEndpointsProtocol=https;AccountName=fake;AccountKey={key};EndpointSuffix=core");
        assert_eq!(kinds(&conn), [("Azure key", key)]);
        // Near misses: wrong length, uppercase hex, ordinary words.
        let upper_hex = format!("S{}{}", "K", "0123456789ABCDEF".repeat(2));
        for t in ["npm_short", &upper_hex, "hf_token", "shpat_xyz", "glpat-short"] {
            assert!(kinds(t).is_empty(), "{t}: {:?}", kinds(t));
        }
    }

    #[test]
    fn aws_secret_value_only() {
        let t = "aws_secret_access_key = wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
        assert_eq!(kinds(t), [("AWS secret key", "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into())]);
    }

    #[test]
    fn private_key_block() {
        let t = "x\n-----BEGIN RSA PRIVATE KEY-----\nMIIEow\n-----END RSA PRIVATE KEY-----\ny";
        let k = kinds(t);
        assert_eq!(k.len(), 1);
        assert!(k[0].1.starts_with("-----BEGIN") && k[0].1.ends_with("KEY-----"));
        let truncated = "-----BEGIN PRIVATE KEY-----\nMIIEow";
        assert_eq!(kinds(truncated)[0].1, truncated);
    }
}
