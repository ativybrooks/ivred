//! Masked previews for the Detected panel. The panel must never show a full
//! secret, so every preview reveals only a small part of the match.

/// Keeps `head` leading and `tail` trailing chars of `s`, `***` in between.
fn keep(s: &str, head: usize, tail: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= head + tail {
        return "***".into();
    }
    let h: String = chars[..head].iter().collect();
    let t: String = chars[chars.len() - tail..].iter().collect();
    format!("{h}***{t}")
}

/// Reveals at most ~1/6 of the chars at the start and ~1/8 at the end.
fn generic(s: &str) -> String {
    let n = s.chars().count();
    if n <= 4 {
        return "****".into();
    }
    keep(s, (n / 6).clamp(1, 4), (n / 8).min(3))
}

fn email(s: &str) -> String {
    let Some((local, domain)) = s.split_once('@') else { return generic(s) };
    let (name, tld) = domain.rsplit_once('.').unwrap_or((domain, ""));
    let l: String = local.chars().take(2.min(local.chars().count().saturating_sub(1)).max(1)).collect();
    let d: String = name.chars().take(2).collect();
    format!("{l}***@{d}***.{tld}")
}

pub fn mask(rule_id: &str, kind: &str, matched: &str) -> String {
    // Previews are single line.
    let flat: String = matched.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = matched.chars().count();
    match (rule_id, kind) {
        ("email", _) => email(&flat),
        ("password" | "combo_list" | "seed_phrase" | "entropy", _) | ("api_keys", "AWS secret key") => {
            format!("{} ({n} chars)", "•".repeat(8))
        }
        ("api_keys", "Private key") => format!("-----BEGIN … PRIVATE KEY----- ({} lines)", matched.lines().count()),
        ("api_keys", _) => {
            // Known prefixes are not secret; show them, hide the rest.
            let prefix_len = [
                "sk-ant-",
                "sk-proj-",
                "sk-",
                "github_pat_",
                "ghp_",
                "gho_",
                "ghu_",
                "ghs_",
                "ghr_",
                "eyJ",
                "mfa.",
                "xoxb-",
                "xoxp-",
                "xoxa-",
                "xoxe-",
                "xoxo-",
                "xoxs-",
                "xoxr-",
                "xapp-",
                "sk_live_",
                "sk_test_",
                "rk_live_",
                "rk_test_",
                "whsec_",
                "AIza",
            ]
            .iter()
            .find(|p| flat.starts_with(**p))
            .map_or(4, |p| p.len());
            format!("{}*** ({n} chars)", &flat[..prefix_len.min(flat.len())])
        }
        _ => generic(&flat),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_email_like_spec() {
        assert_eq!(mask("email", "", "mario@gmail.com"), "ma***@gm***.com");
    }

    #[test]
    fn never_shows_whole_value() {
        for s in ["4111 1111 1111 1111", "IT60X0542811101000000123456", "192.168.1.1", "abc"] {
            let m = mask("card", "", s);
            assert!(m.contains("***"), "{m}");
            assert!(m.replace("***", "").chars().count() * 3 <= s.chars().count(), "{s} -> {m}");
        }
        assert!(!mask("password", "", "hunter2").contains("hunter"));
        assert_eq!(mask("entropy", "", "Xq7vL2pT9mRk4sWzA1bN"), "•••••••• (20 chars)");
    }
}
