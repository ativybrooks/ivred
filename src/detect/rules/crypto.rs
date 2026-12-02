//! Crypto wallet addresses: Bitcoin (Base58Check and Bech32/Bech32m, both
//! checksum validated), Ethereum and Monero (format only).

use super::lazy_regex;
use crate::detect::util::checksum_confidence;
use crate::detect::{Confidence, Finding, Rule, Source};
use sha2::{Digest, Sha256};

const B58: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

lazy_regex!(BTC_LEGACY, r"\b[13][1-9A-HJ-NP-Za-km-z]{25,34}\b");
lazy_regex!(BTC_OCR, r"\b[13Il][0-9A-Za-z]{25,34}\b");
lazy_regex!(BTC_BECH32, r"(?i)\bbc1[02-9ac-hj-np-z]{11,71}\b");
lazy_regex!(ETH, r"\b0x[0-9a-fA-F]{40}\b");
lazy_regex!(XMR, r"\b[48][1-9A-HJ-NP-Za-km-z]{94}(?:[1-9A-HJ-NP-Za-km-z]{11})?\b");

fn base58_decode(s: &str) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new(); // little-endian big number
    for c in s.bytes() {
        let mut carry = B58.iter().position(|&b| b == c)? as u32;
        for byte in &mut out {
            carry += u32::from(*byte) * 58;
            *byte = (carry & 0xff) as u8;
            carry >>= 8;
        }
        while carry > 0 {
            out.push((carry & 0xff) as u8);
            carry >>= 8;
        }
    }
    let zeros = s.bytes().take_while(|&b| b == b'1').count();
    out.extend(std::iter::repeat_n(0, zeros));
    out.reverse();
    Some(out)
}

pub fn base58check_valid(s: &str) -> bool {
    let Some(raw) = base58_decode(s) else { return false };
    if raw.len() != 25 {
        return false;
    }
    let hash = Sha256::digest(Sha256::digest(&raw[..21]));
    hash[..4] == raw[21..]
}

pub fn bech32_valid(s: &str) -> bool {
    const CHARSET: &[u8] = b"qpzry9x8gf2tvdw0s3jn54khce6mua7l";
    if s.chars().any(|c| c.is_ascii_lowercase()) && s.chars().any(|c| c.is_ascii_uppercase()) {
        return false;
    }
    let s = s.to_ascii_lowercase();
    let Some(sep) = s.rfind('1') else { return false };
    let (hrp, data) = (&s[..sep], &s[sep + 1..]);
    let Some(values) =
        data.bytes().map(|c| CHARSET.iter().position(|&x| x == c).map(|v| v as u32)).collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    let mut chk: u32 = 1;
    let generator = [0x3b6a57b2, 0x26508e6d, 0x1ea119fa, 0x3d4233dd, 0x2a1462b3];
    let hrp_exp = hrp.bytes().map(|b| u32::from(b >> 5)).chain([0]).chain(hrp.bytes().map(|b| u32::from(b & 31)));
    for v in hrp_exp.chain(values) {
        let top = chk >> 25;
        chk = ((chk & 0x1ff_ffff) << 5) ^ v;
        for (i, g) in generator.iter().enumerate() {
            if (top >> i) & 1 == 1 {
                chk ^= g;
            }
        }
    }
    chk == 1 || chk == 0x2bc8_30a3 // Bech32 or Bech32m
}

pub struct CryptoWallets;

impl Rule for CryptoWallets {
    fn id(&self) -> &'static str {
        "crypto"
    }
    fn label(&self) -> &'static str {
        "Crypto wallets"
    }
    fn find(&self, text: &str, source: Source) -> Vec<Finding> {
        let mut out = Vec::new();
        for m in BTC_LEGACY.find_iter(text) {
            let c = checksum_confidence(base58check_valid(m.as_str()));
            out.push(Finding::new(m.range(), c).kind("Bitcoin"));
        }
        if source == Source::Ocr {
            // OCR reads "1" as "I" or "l", and "o" as "O" or "0", none of
            // which exist in base58. Undo those confusions; only a valid
            // checksum counts, so random words are never matched.
            for m in BTC_OCR.find_iter(text).filter(|m| !BTC_LEGACY.is_match(m.as_str())) {
                let fixed: String = m
                    .as_str()
                    .chars()
                    .map(|c| match c {
                        'I' | 'l' => '1',
                        'O' | '0' => 'o',
                        c => c,
                    })
                    .collect();
                if base58check_valid(&fixed) {
                    out.push(Finding::new(m.range(), Confidence::High).kind("Bitcoin"));
                }
            }
        }
        for m in BTC_BECH32.find_iter(text) {
            {
                let c = checksum_confidence(bech32_valid(m.as_str()));
                out.push(Finding::new(m.range(), c).kind("Bitcoin"));
            }
        }
        out.extend(ETH.find_iter(text).map(|m| Finding::new(m.range(), Confidence::High).kind("Ethereum")));
        out.extend(XMR.find_iter(text).map(|m| Finding::new(m.range(), Confidence::High).kind("Monero")));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::rules::test_util::strs;

    #[test]
    fn checksums() {
        assert!(base58check_valid("1BvBMSEYstWetqTFn5Au4m4GFg7xJaNVN2"));
        assert!(!base58check_valid("1BvBMSEYstWetqTFn5Au4m4GFg7xJaNVN3"));
        assert!(bech32_valid("bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4"));
        assert!(!bech32_valid("bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t5"));
    }

    #[test]
    fn finds_wallets() {
        let xmr = format!("4{}", "AbCdEfGhJk".repeat(9) + "mnop");
        let t = format!(
            "btc 1BvBMSEYstWetqTFn5Au4m4GFg7xJaNVN2 bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4 \
             eth 0x52908400098527886E0F7030069857D2E4169EE7 xmr {xmr}"
        );
        assert_eq!(strs(&CryptoWallets, &t).len(), 4);
    }

    #[test]
    fn ocr_confusions_in_base58() {
        // Real address 1BvBMSEYstWetqTFn5Au4m4GFg7xJaNVN2 read with "1" as "I".
        let t = "BTC: IBvBMSEYstWetqTFn5Au4m4GFg7xJaNVN2";
        assert_eq!(CryptoWallets.find(t, Source::Ocr).len(), 1);
        assert!(CryptoWallets.find(t, Source::Text).is_empty());
        // An IBAN-like word with a broken checksum is not taken for a wallet.
        assert!(CryptoWallets.find("IT13E5782841067275208854749", Source::Ocr).is_empty());
    }
}
