# ivred

**Offline redaction for screenshots and text files.** ivred finds sensitive
data (IBANs, card numbers, codici fiscali, API keys, passwords…) in images and
text files and covers it with solid black boxes that are burned into the
pixels. Nothing leaves your computer.

![ivred redacting a fake support ticket](docs/screenshots/image.png)

*All data in these screenshots is fake.*

- Open a file, drag it onto the window, or paste (Ctrl+V) text or an image.
- Review what was found in the **Detected** panel: untick anything you want
  to keep, draw extra boxes by dragging on the image, click a box to remove it.
- **Export** (Ctrl+S) a redacted copy or **Copy** (Ctrl+C) it to the clipboard.

Windows 10/11 only for now. One small `.exe`, no installer, no account.

## Download

Get `ivred-vX.Y.Z-windows-x64.exe` from the
[Releases](../../releases) page and run it; there is nothing to install.

**SmartScreen warning.** The exe is not code-signed (signing certificates
cost money and this is a free project), so the first time you run it Windows
may show *"Windows protected your PC"*. Click **More info → Run anyway**.
Only do that after checking the file's SHA-256 checksum (next paragraph), so
you know it is exactly the file built by this repository's release workflow.

**Verify the download.** Each release has a `.sha256` file next to the exe.
In PowerShell, in the folder where you saved both:

```
$exe = ".\ivred-vX.Y.Z-windows-x64.exe"
(Get-FileHash $exe -Algorithm SHA256).Hash -eq (Get-Content "$exe.sha256").Split(" ")[0]
```

This prints `True` when the file is intact. To compare by eye instead, run
`certutil -hashfile <file> SHA256` in a Command Prompt and check it against
the hash in the `.sha256` file. If they differ, delete the file.

## What it detects

| Category | Notes |
|---|---|
| Email addresses | |
| Phone numbers | Italian mobile/landline and international (+XX) formats, with spaces or dashes |
| IBAN | All SEPA countries, length and mod-97 check; groups with spaces or dashes |
| Credit card numbers | 13–19 digits, Luhn check |
| Codice fiscale | Including omocodia and the check character |
| Partita IVA | Check digit; high confidence with `IT` prefix or a nearby "P.IVA"/"VAT" label |
| API keys & tokens | AWS, GitHub, Anthropic, OpenAI, Discord (incl. `mfa.`), Slack, Stripe secret keys, Google API keys, Telegram bot tokens, JWT, PEM private keys |
| Passwords | Only the value after `password:`, `pwd=`, `"db_password": "…"` and similar |
| Combo lists | `email:password`, `user:password`, `email:password:extra` lines (`:` or `;`); only the password field |
| Crypto wallets | Bitcoin (legacy and bech32, checksummed), Ethereum, Monero |
| IP addresses | IPv4 and IPv6 |
| URLs | `http(s)://`, `www.`, `.onion` |

Matches that look right but **fail a checksum** (a typo, or an OCR misread)
are still shown, as low confidence and unticked: a number with one wrong
digit still exposes most of the real one. Each rule can be switched off in
Settings. The panel never shows a full secret, only masked previews such as
`IT60***456`.

![Text file with every match redacted](docs/screenshots/text.png)

## Privacy guarantees

- **Fully offline.** No networking code at all: networking, TLS, DNS,
  telemetry and auto-update crates are banned at build time with
  [cargo-deny](deny.toml), checked in CI.
- **No files written except your exports.** No settings file, logs, cache,
  temp files or "recent files" (the Open and Save dialogs are told not to add
  to Windows' recent lists). Settings reset when ivred closes.
- **Originals are never modified.** Export always writes a new file
  (`name_redacted.ext`) and refuses to overwrite the original.
- **Real redaction.** Boxes are burned into the pixels; images are re-encoded
  from raw pixels so no metadata survives (EXIF, GPS, XMP, ICC profiles, PNG
  text chunks, comments). Text is replaced with `█` characters.
- **Hidden from screen capture.** The window is excluded from screenshots,
  screen recordings and screen sharing (`WDA_EXCLUDEFROMCAPTURE`; on Windows
  older than 10 2004 it falls back to showing as a black rectangle). You can
  turn this off in Settings, which also shows the active mode.
- **Clipboard stays out of history.** Copied output is marked so Windows keeps
  it out of clipboard history (Win+V), cloud clipboard sync and clipboard
  monitoring apps.
- **Memory is wiped where we control it.** Document text, OCR results and
  pixel buffers are zeroed when a document is closed.

## Limitations (please read)

- **OCR can miss text.** Windows OCR sometimes skips a whole line (for example
  runs of `1111` in a card number) or misreads characters. ivred runs up to
  four OCR passes (as-is, upscaled when the text is small, a high-contrast
  copy and a sharpened copy) and flags areas that look like text but that no
  pass could read. These **unread areas** are outlined in purple, listed in the
  panel, and Export/Copy ask before leaving them visible. **Always look at
  the image before sharing it.**

  ![A line OCR skipped, flagged as unread](docs/screenshots/unread.png)

- **Unread-area flagging still fires on real scans.** Dotted lines,
  underlines, table borders and specks are ignored, but on the 199 FUNSD
  scanned forms ivred still flags **4.1 areas per form** on average (it was
  17.6 before this filtering), and 173 of 199 forms have at least one. Most
  of what remains is text OCR really did not read: handwriting,
  struck-through words, letter-spaced headings. The filtering also costs some
  real flags on blurred images (see below).
- **Blurred, downscaled and very small text is weak.** See the recall numbers
  below.
- **Not detected in v1:** names, postal addresses, dates of birth, and
  high-entropy strings without a known prefix.
- **Copies in memory we cannot wipe.** The GUI library (egui) keeps its own
  copy of displayed text and the preview texture; image decoders, the
  Windows OCR engine and the clipboard make internal copies. These are freed
  but not zeroed. Closing ivred releases all of them.
- **Windows remembers dialog folders.** The Open/Save dialogs may remember
  the last folder used (a Windows feature outside ivred's control).
- **Windows only** for now (OCR, dialogs, clipboard and capture protection use
  Windows APIs behind a small platform layer).

## How well does it work?

Measured with the test harness (below) on 215 synthetic files generated with
fake Italian/EU data: 50 text files, 15 combo lists and 150 images with
varied fonts, sizes, layouts (documents, app screenshots, forms, receipts),
light and dark themes, and degradations (blur, rotation, noise, JPEG
compression, downscaling). 1763 secrets in total.

- **Redacted by default**: covered by what ivred burns in without any user
  action.
- **Flagged**: redacted, or shown for review (low-confidence match or unread
  area) so the user can tick it.

| | Secrets | Redacted by default | Flagged |
|---|---:|---:|---:|
| **Text files** (incl. combo lists) | 797 | **99.2%** | 99.5% |
| **Images, all** | 966 | **70.5%** | 82.9% |
| Images, clean | 269 | 81.0% | 90.3% |
| Images, text > 20 px | 265 | 83.0% | 92.8% |
| Images, text 14–20 px | 423 | 76.4% | 88.2% |
| Images, text ≤ 13 px | 278 | 49.6% | 65.5% |
| Images, rotated 1–4° | 221 | 76.5% | 87.8% |
| Images, blurred | 195 | 57.9% | 75.9% |
| Images, downscaled | 161 | 37.9% | 60.2% |
| Images, dark theme | 44 | 70.5% | 79.5% |

| Category (all files) | Secrets | Redacted by default | Flagged |
|---|---:|---:|---:|
| Combo-list passwords | 199 | 100.0% | 100.0% |
| Email addresses | 260 | 94.6% | 97.7% |
| Credit cards | 154 | 88.3% | 91.6% |
| Phone numbers | 106 | 87.7% | 90.6% |
| Partita IVA | 112 | 83.9% | 88.4% |
| API keys & tokens | 183 | 83.6% | 90.2% |
| Codice fiscale | 132 | 81.1% | 90.9% |
| URLs | 125 | 78.4% | 87.2% |
| IP addresses | 119 | 75.6% | 86.6% |
| IBAN | 114 | 75.4% | 94.7% |
| Passwords | 133 | 72.2% | 90.2% |
| Crypto wallets | 126 | 58.7% | 63.5% |

API keys by service (text and images together; 13–23 samples each, so
treat single percentages loosely): GitHub 100%, OpenAI 94%, Slack 88%, AWS
86%, Telegram 83%, Discord 80% (`mfa.` tokens 62%), Google 80%, Stripe 80%,
Anthropic 74% redacted by default.

Overall: **83.5% redacted by default, 90.4% flagged.** Two detections did not
match a planted secret (both codice-fiscale-shaped OCR misreads). OCR takes
about 1 s per image (median; up to 12 s for large, low-quality ones).

What changed for v1, measured on the same images: the sharpening OCR pass
raised blurred images from 33.5% to 36.8% redacted by default (all images
68.4% → 70.1%) at the cost of ~60% more OCR time. Filtering out non-text
strokes lowered *flagged* on blurred images from 80.5% to 73–75%: blurred
text that no pass can read is now sometimes dismissed as noise. The tables
above were measured on a regenerated, larger set and are not directly
comparable to those before/after figures.

Synthetic data is cleaner than the real world in some ways and harsher in
others; treat these numbers as a regression baseline, not a guarantee.

## Build

Requirements: Windows 10/11, [Rust](https://rustup.rs) (stable, MSVC).

```
cargo build --release
```

The app is `target/release/ivred.exe`. You can also pass a file:
`ivred.exe path\to\screenshot.png`.

OCR uses the languages of your Windows profile. If none has OCR installed,
ivred says so; add one under *Settings → Time & language → Language & region*
(the language pack's "Optical character recognition" feature), or with
PowerShell as administrator:

```
Add-WindowsCapability -Online -Name "Language.OCR~~~it-IT~0.0.1.0"
```

Checks run in CI on every push:

```
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo deny check
```

## Test harness (development only)

Not part of the app: batch mode only exists with the `harness` feature.

```
python -m venv .venv
.venv\Scripts\pip install -r tools\requirements.txt
.venv\Scripts\python tools\gen_synth.py                  # -> test-data/synth (+ *.truth.json)
cargo run --release --features harness -- --batch test-data\synth test-data\synth-out
.venv\Scripts\python tools\evaluate.py test-data\synth test-data\synth-out
```

`--batch <in_dir> <out_dir>` redacts every supported file with default
settings and writes the outputs plus `report.json` and `report.html`
(matches per category, low-confidence and unread counts; locations only,
never matched text). `evaluate.py` compares them with the ground truth and
lists every missed secret by file.

`tools/make_icon.py` redraws the app icon (`assets/`).

`tools/fetch_datasets.py` downloads the public FUNSD and SROIE datasets into
`test-data/` for false-positive and speed checks on real scans. `test-data/`
is git-ignored: downloaded or generated data is never committed.

For screenshots, debug builds honour `IVRED_DEV_ALLOW_CAPTURE=1` to start
with capture protection off. Release builds do not contain this check.

## Roadmap

- PDF support
- Verification re-scan of the exported file before saving
- Optional local AI detection (names, addresses): localhost model only, off
  by default
- Watched folder with automatic redaction, originals kept in an encrypted
  holding folder for 7 days
- Linux and macOS

## License

[MIT](LICENSE)
