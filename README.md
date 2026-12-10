<div align="center">

<img src="assets/icon.png" width="112" height="112" alt="IVRed icon">

# IVRed

**Find and black out sensitive data in screenshots, PDFs, text files and shared windows, offline.**

[![CI](https://img.shields.io/github/actions/workflow/status/ativybrooks/ivred/ci.yml?branch=master&label=CI)](https://github.com/ativybrooks/ivred/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/ativybrooks/ivred?label=release)](https://github.com/ativybrooks/ivred/releases/latest)
[![License: MIT](https://img.shields.io/github/license/ativybrooks/ivred)](LICENSE)
[![Downloads](https://img.shields.io/github/downloads/ativybrooks/ivred/total)](https://github.com/ativybrooks/ivred/releases)
[![Windows 10/11](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D4)](#quick-start)
[![100% offline](https://img.shields.io/badge/100%25-offline-2ea44f)](#privacy)

### [Download for Windows](https://github.com/ativybrooks/ivred/releases/latest)

Nothing leaves your computer. No account, no internet, no tracking.

</div>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/hero-dark.png">
    <img src="docs/hero-light.png" width="900" alt="A fake support ticket before and after IVRed: email, phone, IBAN, card number, codice fiscale, VAT number, password and GitHub token covered by black boxes">
  </picture>
  <br>
  <sub>Fake data, redacted by IVRed itself with default settings. Names are found only when you add them to My info; you can also box them by hand.</sub>
</p>

<p align="center">
  <img src="docs/demo.gif" width="900" alt="IVRed demo: a fake support ticket is dropped on the window, text recognition finds nine values and blacks them out, the email address is unticked (its box becomes a yellow outline) and ticked again, Show original hides every box for a moment, then Export saves a blacked-out copy">
</p>

## Why IVRed

| | IVRed | Online redaction sites | Boxes in Paint |
|---|:---:|:---:|:---:|
| Works offline, file never uploaded | **Yes** | No | **Yes** |
| Removes hidden metadata (EXIF, GPS…) | **Yes** | Varies | Not guaranteed |
| Finds sensitive data automatically | **Yes** | Some | No |
| Catches API keys and tokens | **Yes** | Rarely | Only if you spot them |
| Free and open source | **Yes** | Rarely | Free, not open |

## Features

<table>
<tr>
<td width="33%" valign="top"><b>Images, PDFs and text</b><br>Screenshots and scans (PNG, JPG, WebP, BMP) read with the built-in Windows OCR; PDFs (text, form fields and scanned pages); TXT, MD, CSV, JSON and LOG files.</td>
<td width="33%" valign="top"><b>Automatic detection</b><br>IBANs, cards, codice fiscale, P.IVA, emails, phones, API keys, passwords, combo lists, wallets, IPs, URLs, random-looking tokens, plus your own details in My info. Every copy of a ticked value is found too. Checksums cut false alarms.</td>
<td width="33%" valign="top"><b>You stay in control</b><br>Untick what you want to keep, drag to add boxes, undo with Ctrl+Z. Doubtful matches and text OCR could not read are counted above the page and listed before you export.</td>
</tr>
<tr>
<td valign="top"><b>Real redaction, checked</b><br>Black boxes burned into the pixels, text replaced with █, PDFs rebuilt from page images. Every output is re-read before it is saved; if a ticked value can still be read, nothing is saved.</td>
<td valign="top"><b>Private by design</b><br>No network code, nothing saved but your exports, settings and encrypted My info, hidden from screen capture, clipboard kept out of history.</td>
<td valign="top"><b>Small and portable</b><br>A zip with the exe and the PDF engine (pdfium.dll). No installer, no account, no runtime to install.</td>
</tr>
<tr>
<td valign="top"><b>Looks like Windows 11</b><br>Follows Windows' light or dark mode, high-contrast themes and text size, with Windows 11 controls, fonts and icons. Colour is never the only cue.</td>
<td valign="top"><b>Keyboard and screen readers</b><br>Buttons, dialogs and the Marks list work from the keyboard (the list with the arrow keys), and screen readers hear each mark and its state. Press F1 for the shortcuts.</td>
<td valign="top"><b>Your details, locked</b><br>My info is encrypted for your Windows user and, if you like, with a password of its own, asked for only when it is needed.</td>
</tr>
<tr>
<td colspan="3" valign="top"><b>Live mode</b><br>Share a window in a call without its secrets: IVRed shows a copy of it with what it finds blacked out, also under a selection or the caret. Share the "IVRed Live" window instead of the original; if IVRed can't read the window, the copy shows nothing. <a href="#live-mode">Live mode</a>.</td>
</tr>
</table>

## Quick start

1. **Download** `ivred-vX.Y.Z-windows-x64.zip` from the [latest release](https://github.com/ativybrooks/ivred/releases/latest), [check it](#verify-your-download), extract it anywhere and run `ivred.exe`. Nothing to install. Keep `pdfium.dll` next to `ivred.exe`: without it PDFs are switched off.
2. **Open, drop or paste** (Ctrl+V) a screenshot, a PDF or a text file.
3. **Review** the Marks list, then **Export** (Ctrl+S) a blacked-out copy or **Copy** (Ctrl+C) it.

The counts above the page are the legend: black boxes are blacked out,
yellow outlines are left visible, orange dashes need a check and purple
dots are text OCR couldn't read. Untick a mark to leave it visible, drag on
the page to add a box, and press **Ctrl+Z** to undo. To compare with the
original, hold **Space** or click **Show original** (Ctrl+H). If marks still
need a look when you export, IVRed lists them first, with **Black out these
and export** to cover them all.

> [!IMPORTANT]
> OCR can miss text. IVRed flags what it could not read, but always look at the image or scanned page before sharing it.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/image-dark.png">
    <img src="docs/screenshots/image-light.png" width="900" alt="The IVRed window with a support ticket: the counts band above the page, eight values blacked out on the page and the Marks list on the right">
  </picture>
</p>

## Live mode

Share one window in Teams, Zoom or Meet without its secrets.

1. Click **Live**, pick the window and click **Start**. (My info must be
   unlocked, so your own details are hidden too.)
2. A second window, **IVRed Live: <title>**, shows that window with every
   value IVRed finds blacked out.
3. In the call, share **IVRed Live**, not the original window or your whole
   screen.

How it stays safe:

- **Nothing is shown before it is checked.** Each frame is read, checked
  with all your enabled rules and My info, and only then shown.
- **Two sources of text.** Windows OCR reads the pixels twice (once as
  they are, once with selections flattened and carets removed), and, where
  the app reports it (Notepad, browsers, terminals), the window's own text
  through UI Automation says exactly where each value is.
- **Whole values.** Boxes cover the whole token and the whole line height,
  and stay put while the pixels under them don't change.
- **Fails closed.** If the window closes, is minimised or can't be read,
  the copy shows "Paused" and nothing of the window.
- **Quiet when nothing moves.** A window that doesn't change is not read
  again, so IVRed uses little CPU while you talk.

> [!WARNING]
> **Live mode is a fast single look, not the full check files get.** It runs
> one quick OCR pass per frame with no review step, so a value OCR misreads,
> in an app that doesn't report its text, can still appear. Look at the
> IVRed Live window before you share it, and don't share secrets you can
> avoid showing. To send a file, use Export: it reads with every OCR pass
> and both engines, and re-checks the output before saving it.

Measured on fake data (Notepad, Edge, the console; light and dark; caret
and selections on every value), see [docs/live-mode.md](docs/live-mode.md).

## Keyboard shortcuts

Press **F1** (or **?**) in IVRed to see them all.

| Keys | What they do |
|---|---|
| Ctrl+O | Open a file |
| Ctrl+V | Paste text or an image |
| Ctrl+S | Export a blacked-out copy |
| Ctrl+C | Copy the blacked-out result (kept out of clipboard history) |
| Ctrl+Z | Undo a tick, untick or box |
| Ctrl+Y or Ctrl+Shift+Z | Redo |
| Drag on the page | Add a box |
| Click a box | Remove a box you drew, or untick a mark |
| Hold Space | See the original, without boxes (when no list or button has focus) |
| Ctrl+H | Show the original until pressed again, whatever has focus (also the **Show original** button) |
| Ctrl+plus, Ctrl+minus | Zoom in or out (also Ctrl+scroll) |
| Ctrl+0 | Fit the page in the window |
| Middle-button drag | Move around the page |
| Up, Down, Home, End | Move through the Marks list |
| Space | Tick or untick the selected mark (a whole category on its row) |
| Enter | Show the selected mark on the page |
| Left, Right | Close or open a page in the Marks list |
| F1 or ? | Show the shortcuts |
| Escape | Close a dialog |

## Privacy

Short version in [PRIVACY.md](PRIVACY.md).

- **Fully offline.** No networking code at all: networking, TLS, DNS,
  telemetry and auto-update crates are banned at build time with
  [cargo-deny](deny.toml), checked in CI.
- **Two small files besides your exports, and nothing else.** See
  [What IVRed saves](#what-ivred-saves).
- **Originals are never modified.** Export always writes a new file
  (`name_redacted.ext`) and refuses to overwrite the original.
- **Real redaction.** Boxes are burned into the pixels; images are re-encoded
  from raw pixels so no metadata survives (EXIF, GPS, XMP, ICC profiles, PNG
  text chunks, comments). Text is replaced with `█` characters.
- **Every output is checked before it leaves.** Export and Copy re-scan
  what they produced for every ticked value: the text of a text file, OCR
  of an exported or copied image (decoded from the file as written), and
  for PDFs the output's text, its file data and OCR of every page. If a
  ticked value can still be read, nothing is saved or copied, and IVRed
  lists each one with its page and outlines it in red. Values are compared
  ignoring case, spacing and the characters OCR confuses (`0`/`O`,
  `1`/`l`/`I`, `5`/`S`, `rn`/`m`). The check reads several PDF pages at
  once, and pages drawn entirely from their text layer get a single OCR
  pass (scans and pages with images get every pass): on a 12-thread PC a
  20-page text PDF is checked in about 4 s, a 20-page scan in about 30 s.
- **My info stays locked.** Your own details are encrypted with Windows
  DPAPI and, if you turn it on, a [password](#my-info-password) of their
  own. The password itself is never saved.
- **Hidden from screen capture.** The window is excluded from screenshots,
  screen recordings and screen sharing (`WDA_EXCLUDEFROMCAPTURE`; on Windows
  older than 10 2004 it falls back to showing as a black rectangle). You can
  turn this off in Settings, which also shows the active mode.
- **Clipboard stays out of history.** Copied output is marked so Windows keeps
  it out of clipboard history (Win+V), cloud clipboard sync and clipboard
  monitoring apps.
- **Memory is wiped where we control it.** Document text, OCR results and
  pixel buffers are zeroed when a document is closed. Some copies are outside
  IVRed's control; see Limitations below.

## What IVRed saves

Only these, and nothing else: no logs, cache, temp files or "recent files"
(the Open and Save dialogs are told not to add to Windows' recent lists).

| What | Where | Contents |
|---|---|---|
| Your exports | Where you choose (default: next to the original, as `name_redacted.ext`) | The redacted copy. Never overwrites the original. |
| `settings.txt` | `%APPDATA%\ivred\` | Plain text, exactly these options: box padding, Hide length, PDF export resolution and page format, and which detection rules are switched off. Never file names, folders or anything from a document. Delete it to reset the settings. |
| `myinfo.bin` | `%APPDATA%\ivred\` | Only if you save [My info](#my-info): your entries, encrypted with Windows DPAPI for your Windows user, and also with your [My info password](#my-info-password) if you set one (see Limitations). "Delete everything" in the My info window removes it. |

Both files in `%APPDATA%\ivred\` are written to a temporary file next to
them, flushed to disk and renamed into place, so a crash never leaves half
a file or loses the old one. Copy
(Ctrl+C) puts the redacted image or text on the clipboard, kept out of
clipboard history. The capture-protection switch in Settings is not saved:
it is on every time IVRed starts.

Nothing else is remembered between sessions: not the files you opened, not
your ticks, boxes or undo history, not the window's size or position. Your
My info password is never written anywhere; `myinfo.bin` holds only what
is needed to check it (a random salt and the Argon2id settings), and
whether a password is set is read from that file, not from
`settings.txt`.

## Verify your download

Each release is one zip, `ivred-vX.Y.Z-windows-x64.zip`, with a folder
holding:

- `ivred.exe`, the app;
- `pdfium.dll`, the PDF engine (PDFium). IVRed loads it only from its own
  folder and only if its SHA-256 matches the build it was tested with;
- `LICENSE.txt`, `THIRD_PARTY_NOTICES.txt` and `licenses\`: IVRed's licence
  and those of everything it contains.

**Check the zip before extracting it.** Each release has a `.sha256` file
next to the zip. In PowerShell, in the folder where you saved both:

```powershell
$zip = ".\ivred-vX.Y.Z-windows-x64.zip"
(Get-FileHash $zip -Algorithm SHA256).Hash -eq (Get-Content "$zip.sha256").Split(" ")[0]
```

This prints `True` when the zip is intact. To compare by eye instead, run
`certutil -hashfile <file> SHA256` in a Command Prompt and check it against
the hash in the `.sha256` file. If they differ, delete the zip.

**Check where it was built** (from v3.0.0-rc2). Every release zip has a
build-provenance attestation, made by GitHub while the release workflow
built it. With the [GitHub CLI](https://cli.github.com):

```
gh attestation verify ivred-vX.Y.Z-windows-x64.zip --repo ativybrooks/ivred
```

It succeeds only for a zip built by this repository's
[release workflow](.github/workflows/release.yml), and names the commit.
See [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md).

**SmartScreen warning.** The exe is not code-signed (signing certificates
cost money and this is a free project), so the first time you run it Windows
may show *"Windows protected your PC"*. Click **More info → Run anyway**,
but only after checking the zip as above, so you know it is exactly what
this repository's release workflow built.

## Details

<details>
<summary><b>What it detects</b> (13 categories)</summary>

<br>

| Category | Notes |
|---|---|
| Email addresses | |
| Phone numbers | Italian mobile/landline and international (+XX) formats, with spaces or dashes; any format after a phone label (TEL, FAX, H/P). Numbers after another label (GST, INVOICE, REG) are skipped; bare unlabelled digit runs are shown unticked |
| IBAN | All SEPA countries, length and mod-97 check; groups with spaces or dashes. In images, an IBAN OCR garbled ("ITIO M521 …") is shown unticked after an IBAN label or when it still has an IBAN's shape and length |
| BIC / SWIFT | After a BIC or SWIFT label; next to an IBAN without a label, shown unticked |
| Credit card numbers | 13–19 digits, Luhn check, network prefix and length (Visa, Mastercard, Amex, Discover, JCB, Diners, UnionPay, Maestro, Mir). 13-digit numbers (product barcodes) and numbers without a known network need a card label; invoice, reference and phone lines are skipped; a price after the number unticks it |
| Codice fiscale | Including omocodia and the check character |
| Passport / ID card MRZ | The machine-readable lines of passports and ID cards (ICAO 9303), ticked when their check digits hold, shown otherwise |
| ID numbers (EU) | Spanish DNI/NIE (check letter), French INSEE/NIR (key), UK National Insurance numbers, Tessera Sanitaria (Luhn); after their label: Italian CIE and driving licence, German Steuer-ID (check digit) |
| Dates of birth | Only right after a label: "nato il", "data di nascita", "DOB", "date of birth", "Geburtsdatum" and similar |
| Licence plates | Italian plates (`AB 123 CD`) after a "targa" or "plate" label |
| Partita IVA | Check digit; high confidence with `IT` prefix or a nearby "P.IVA"/"VAT" label |
| API keys & tokens | AWS, GitHub, GitLab, Anthropic, OpenAI, npm, PyPI, Hugging Face, Twilio, SendGrid, Azure (storage keys, client secrets), Shopify, Discord (incl. `mfa.`), Slack, Stripe secret keys, Google API keys, Telegram bot tokens, JWT, PEM private keys |
| Passwords | Only the value after `password:`, `pwd=`, `"db_password": "…"` and similar, and the password in `scheme://user:password@host` (database URLs, connection strings) |
| Combo lists | `email:password`, `user:password`, `email:password:extra` lines (`:` or `;`); only the password field |
| Crypto wallets | Bitcoin (legacy and bech32, checksummed), Ethereum, Monero |
| Seed phrases | 12–24 words of the English BIP39 list with a valid checksum (also numbered, or with spaces OCR dropped); 8 or more list words after a "seed phrase" / "recovery phrase" label are shown unticked |
| IP addresses | IPv4 and IPv6 |
| URLs | `http(s)://`, `www.`, `.onion` |
| Random-looking strings | Tokens and keys with no known prefix: 20+ characters (16+ after a key, secret, token or password label) of mixed letters, digits and symbols that read as random. Always low confidence and unticked; in OCR text only after such a label. Identifiers, file paths, URLs, UUIDs, hashes next to sha/md5/commit, and embedded base64 images are skipped |

Each rule can be switched off in Settings; the Marks panel then says
which ones are off. If IVRed misses something, please
[report it](https://github.com/ativybrooks/ivred/issues/new?template=missed-detection.yml)
with a made-up example in the same format, never the real value. The panel never shows a full
secret, only masked previews such as `IT60***456`.

<a id="my-info"></a>**My info.** Add your own details (name, address,
usernames, phone, email, document numbers, anything) under **My info** and
they are always found and redacted, in text files, PDF text and OCR text.
Put **one value per entry** (one for the name, one for the email, one for
the phone): each entry is matched as a whole. If you paste several lines,
or type values separated by commas or semicolons, the editor offers to
split them into separate entries, and under each entry it shows examples
of what it matches. A value that another rule also finds (an email address
or a phone number in My info) is listed under both, with one box: ticking
or unticking either does the same to the other. Saving re-scans the open document, so new entries are
found without opening it again.

- case, accents, spacing and punctuation don't matter, nor do the characters
  OCR confuses (`0`/`O`, `1`/`l`/`I`, `5`/`S`, `rn`/`m`);
- a few typos are tolerated: one in values of 5 to 9 characters, two from
  10. Digits are never treated as typos (a phone number with one digit
  changed is someone else's), and a match must end with the value's own last
  two characters ("Rossini" is not "Rossi");
- two-word values also match reversed ("Rossi, Mario"), and a phone saved
  as `+39 333 1234567` also matches `333 1234567` and `0039 3331234567`.

<a id="my-info-password"></a>**My info password (optional).** In
**Settings → Privacy**, the **Protect My info with a password** switch adds
a second lock: someone using your Windows account can't read My info
either. Turning it on asks for the password twice (8 characters or more);
**Change password…** and turning it off ask for the current one. IVRed asks for the password only
when you open a document (to search it for your details) or the My info
window, and locks My info again after 5 minutes unused. Without it the app
works as usual but doesn't search for My info, and the Marks panel says so
with **Unlock and search again**; the unlock prompt also offers **Skip My
info for this document**. The password is turned into a key with
Argon2id (64 MiB, 3 passes) and the entries are encrypted with
XChaCha20-Poly1305 (a fresh random nonce on every save) inside the DPAPI
layer. Only the key is kept in memory, never the password. **If you forget
the password, IVRed can't recover My info**: delete it and enter your
details again (the unlock prompt offers **Delete My info**).

Values are shown in full only in the My info window; everywhere else they
are masked like any detection. On fake profiles (949 mentions in text files,
images and PDFs, written as people and scanners write them) IVRed redacts
99.7% of them by default, and flagged none of 242 planted near
misses (same first name, phone two digits off, …) and no value in
the 215 synthetic test documents without My info in them.

<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/text-dark.png">
<img src="docs/screenshots/text-light.png" width="900" alt="A text file with every match blacked out and the Marks list on the right">
</picture>

</details>

<details>
<summary><b>How detection works</b></summary>

<br>

- **Rules with checks.** Each category is a small rule: a pattern plus, where
  one exists, a validity check (IBAN mod-97, Luhn for cards, the codice
  fiscale check character, P.IVA check digit, Bitcoin checksums, a known
  prefix for API keys). A passing match is ticked for redaction.
- **Near misses are shown, not dropped.** Matches that look right but fail
  a checksum (a typo, or an OCR misread) are listed as low confidence and
  unticked: a number with one wrong digit still exposes most of the real one.
- **OCR in up to four passes.** Images are read with Windows OCR as-is,
  upscaled when the text is small, as a high-contrast copy and as a sharpened
  copy, then once more by a second, built-in engine (PaddleOCR, which reads
  lines Windows OCR skips, such as runs of `1111`). Results are merged, and
  rotated text is mapped back to the right place. OCR-specific fixes rejoin tokens split by spaces and correct common
  lookalikes (`0`/`O`, `1`/`I`) before the checks run.
- **Every copy of a value.** Once detection is done, every other copy of
  each ticked value is searched for in the whole document (all pages,
  every OCR reading), matched like [My info](#my-info) values, and listed
  as *copy of …*, ticked: a password that is also the shop's name, or a
  number printed after both TEL and FAX, is redacted everywhere. Values of
  6 characters or more also match inside longer words; shorter ones only
  as whole words, and a number inside a longer number only when it is the
  whole value, exactly. Untick a copy to leave it visible.
- **Unread areas.** Regions that look like text but that no pass could read
  are outlined in purple dots and listed in the Marks list; Export and Copy
  ask before leaving them visible. Dotted lines, underlines, table borders and specks
  are ignored.
- **Boxes never end mid-token.** A box on OCR text covers the whole run
  of characters without spaces around the match, so a value that OCR cut
  short, or that a rule matched only in part, is hidden to its end (a
  label joined to it, like `password=`, stays visible). Unread text right
  after a detected value is taken as the rest of it and redacted too.

</details>

<details>
<summary><b>How well it works</b> (recall on 1763 fake secrets)</summary>

<br>

Measured with the test harness on 215 synthetic files generated with fake
Italian/EU data: 50 text files, 15 combo lists and 150 images with varied
fonts, sizes, layouts (documents, app screenshots, forms, receipts), light
and dark themes, and degradations (blur, rotation, noise, JPEG compression,
downscaling).

- **Redacted by default**: covered by what IVRed burns in without any user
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

**Random-looking strings** (always low confidence, unticked), measured
with `tools/eval_entropy.py` on generated text: 120 files with 428 fake
secrets that have no known prefix, in `.env`, JSON, YAML, shell exports,
`Authorization` headers, URL parameters and prose. Of the 394 tokens and
keys, 130 are already found by a specific rule (labelled passwords, API
keys); the detector flags **98.1%** (259 of 264) of the rest: base64,
hex and URL-safe tokens 100%, base62 95.6%. The misses are 16–19-character
tokens in prose with no label. People's passwords handed over in prose with
no label (`usa Kp9!xL2v@Q7 da domani`, 34 of them) are **not** flagged:
10–16 characters are too short to tell from ordinary words and codes.

| Normal text, no secrets | Documents | Flags | Per 20 documents |
|---|---:|---:|---:|
| Generated code, config, logs, lock files, HTML, invoices | 200 | 0 | 0 |
| The 215 synthetic test files (outside the planted secrets) | 215 | 0 | 0 |
| FUNSD scanned forms | 199 | 1 | 0.10 |
| SROIE receipt photos | 639 | 0 | 0 |

The one false positive is OCR text right after the word "KEY" on a form
("KEY WORDS: …"). Identifiers, file paths, URLs, UUIDs, commit and
sha256 hashes, `sha512-` integrity values and base64 images in the
generated code produced no flags.

Synthetic data is cleaner than the real world in some ways and harsher in
others; treat these numbers as a regression baseline, not a guarantee.

</details>

<details>
<summary><b>Limitations</b> (please read)</summary>

<br>

- **OCR can miss text.** Windows OCR sometimes skips a whole line (for example
  runs of `1111` in a card number) or misreads characters. The second engine
  reads most of these lines (168 of 173 in a test set where Windows OCR read
  113), but not all. IVRed flags areas
  that look like text but that no OCR pass could read; these **unread
  areas** are outlined in purple, listed in the Marks list, and Export/Copy ask
  before leaving them visible. **Always look at the image before sharing
  it.**

  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/unread-dark.png">
    <img src="docs/screenshots/unread-light.png" width="900" alt="A card number OCR skipped, outlined in purple as not read, and a random-looking key outlined in orange dashes to check; both are counted as warnings above the page">
  </picture>

- **Unread-area flagging still fires on real scans.** Dotted lines,
  underlines, table borders and specks are ignored, but on the 199 FUNSD
  scanned forms IVRed still flags **4.1 areas per form** on average (it was
  17.6 before this filtering), and 173 of 199 forms have at least one. Most
  of what remains is text OCR really did not read: handwriting,
  struck-through words, letter-spaced headings. The filtering also costs some
  real flags on blurred images (see *How well it works*).
- **Blurred, downscaled and very small text is weak.** See the recall numbers
  above.
- **Unlabelled passwords are not found, and unlabelled keys in scans
  aren't either.** A password with no `password:`-style label next to it
  (`usa Kp9!xL2v@Q7 da domani`) is not flagged: 10–16 characters are too
  short to tell from ordinary words and codes. In images and scanned pages
  a random-looking token is flagged only after a key, secret, token or
  password label (OCR misreads look random too). Add your own passwords to
  [My info](#my-info) if they might appear.
- **Phone numbers on receipts are not perfect.** On receipt photos (the
  public SROIE set) a few numbers that aren't phones are still ticked when
  OCR garbles their label ("CST 0." for "GST NO:"), and about 3 in 100
  receipts show an unticked bare digit run to check. Every other copy of a
  ticked value is ticked too, as *copy of …*; untick the item and its
  copies are unticked with it.
- **Scanned pages in PDFs rely on OCR and are much weaker than text.** On the
  synthetic PDF set, values in a PDF's text layer and form fields are found
  100% of the time. Values inside images are not:

  | Images in PDFs | Secrets | Redacted by default | Flagged |
  |---|---:|---:|---:|
  | Full-page scan, 200 dpi | 246 | 88.6% | 91.9% |
  | Full-page scan, 300 dpi | 266 | 85.0% | 90.6% |
  | Phone photo of a page (tilt, shadow, ~150–200 dpi) | 248 | 86.3% | 91.9% |
  | Screenshots shrunk onto the page | 210 | 62.9% | 80.5% |

  Each image is also read on its own, cropped out of the page (this raised
  the shrunk-screenshot case from 55.7% to 62.9%). Reading each image at its
  own, higher resolution was tried and dropped: at most +1 point, up to 3×
  slower. Better scan OCR is planned for v2.2. **Check scanned pages by eye.**
- **Exported PDFs are page images; keeping the text is not available.**
  To be sure nothing redacted survives, IVRed saves each page as a picture
  in a new file (see [docs/pdf-export.md](docs/pdf-export.md)): text can no
  longer be selected, searched or read aloud, links, bookmarks and form
  fields stop working, and the file is usually **larger** for text
  documents. Measured on the synthetic PDFs
  (Settings → PDF export; the default keeps whichever of JPEG and lossless
  is smaller for each page):

  | Resolution | Text pages (originals ~15 KB/page) | Scanned pages (originals ~620 KB/page) |
  |---|---:|---:|
  | 150 dpi | 91 KB/page (6×) | 228 KB/page (0.4×) |
  | 200 dpi (default) | 131 KB/page (9×) | 381 KB/page (0.6×) |
  | 300 dpi | 210 KB/page (14×) | 748 KB/page (1.2×) |

  An export that keeps the rest of the text was tried for v2 and not
  shipped: it removed every value, but text on pages rotated 180° could no
  longer be copied in order, and after a few boxes the position of the next
  text still gave away the hidden width (details in
  [docs/pdf-export.md](docs/pdf-export.md#keep-text-spike-m8-no-go-for-v2)).
  It is planned for a later version.

- **A box's width reveals the length of what it hides.** With the font and
  size known from the rest of the page, a box's width narrows down what was
  under it: a short name or a long one, how many digits a number had, and
  sometimes the exact value when the choices are few (names from a staff
  list, amounts). This applies to images and to exported PDFs. Turn on
  **Settings → Hide length** to widen every detected box to a fixed step
  (about four characters), or to the end of the line when nothing follows
  it. It is off by default because wider boxes can cover neighbouring text;
  the preview shows exactly what will be covered. Boxes you draw by hand and
  unread areas are kept as drawn.
- **The output check only knows what was ticked.** It proves the ticked
  values are gone, not that nothing else sensitive is left: a value IVRed
  never detected, an unread area you left visible, or a box you drew by
  hand isn't searched for. It reads the output with the same Windows OCR as
  the analysis, so text that OCR can't read at all is also beyond it.
  Without an OCR language installed, images and PDF pages can't be checked;
  the confirmation then says "not OCR-checked".
- **Names, postal addresses and dates of birth** are only detected when
  they are in your My info.
- **My info is protected from other people, not from malware.** The file is
  encrypted with Windows DPAPI for your Windows user: another user of the
  PC, or someone with only a copy of the file (a backup, a stolen disk
  image), can't read it. A program running as you can, as it can read
  anything else you can; with a [password](#my-info-password) it can still
  read My info while it is unlocked, or record the password as you type it. While the My info window is open the values are on
  screen (the window is hidden from screen capture by default) and egui keeps
  its own unzeroed copies of the text being edited.
- **My info matching is strict at the edges.** A value OCR misreads in its
  first character or in any digit isn't found (on the fake images: `JL…`
  read as `'L…`, a final digit dropped). Typos are tolerated elsewhere, so a
  different name one letter away from yours can occasionally be redacted
  too; untick it if so.
- **Copies in memory we cannot wipe.** The GUI library (egui) keeps its own
  copy of displayed text and the preview texture; image decoders, the
  Windows OCR engine and the clipboard make internal copies. These are freed
  but not zeroed. Closing IVRed releases all of them.
- **PDFium's memory (PDFs).** PDFs are read by PDFium (`pdfium.dll`, the
  PDF engine from Chromium), which keeps its own internal copies of an open
  document. IVRed can't wipe those; they're freed when the PDF is closed
  and released entirely when IVRed exits. Every copy IVRed itself makes
  (text, rendered pages) is zeroed.
- **PDFium updates arrive as IVRed releases.** IVRed loads only the exact
  `pdfium.dll` it was tested with (checked by SHA-256 before loading, from
  its own folder only), so a newer `pdfium.dll` can't be dropped in. Fixes
  to PDFium reach you as a new IVRed release. If `pdfium.dll` is missing or
  doesn't match, PDF support is switched off with a message; images and text
  files keep working.
- **Windows remembers dialog folders.** The Open/Save dialogs may remember
  the last folder used (a Windows feature outside IVRed's control).
- **Unsigned exe.** Windows SmartScreen warns on first run; see
  [Verify your download](#verify-your-download).
- **Windows only** for now (OCR, dialogs, clipboard and capture protection use
  Windows APIs behind a small platform layer).

</details>

<details>
<summary><b>Building from source</b></summary>

<br>

Requirements: Windows 10/11, [Rust](https://rustup.rs) (stable, MSVC).

```
cargo build --release
```

The app is `target/release/ivred.exe`, with `pdfium.dll` next to it. On the
first build, `build.rs` runs `tools\fetch_pdfium.ps1`, which downloads the
pinned PDFium build into `vendor/pdfium` and checks the archive's SHA-256;
every build then checks the DLL's SHA-256 against the pin in
`src/pdfium_pin.rs` (a mismatch fails the build) and copies it next to the
exe in `target/release` or `target/debug`. To build without downloading,
set `IVRED_NO_PDFIUM_FETCH=1`: everything but PDFs works. In the same way,
`toolsetch_ocr_models.ps1` fetches the pinned PaddleOCR models (the second
OCR engine) into `vendor/paddleocr`; `build.rs` checks their SHA-256 and
embeds them in the exe. `IVRED_NO_OCR_MODELS_FETCH=1` builds without them
(Windows OCR only). You can also pass
a file: `ivred.exe path\to\screenshot.png`.

OCR uses the languages of your Windows profile. If none has OCR installed,
IVRed says so; add one under *Settings → Time & language → Language & region*
(the language pack's "Optical character recognition" feature), or with
PowerShell as administrator:

```
Add-WindowsCapability -Online -Name "Language.OCR~~~it-IT~0.0.1.0"
```

Checks run in CI on every push:

```
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
python tools/gen_notices.py --check
cargo test
cargo deny check
```

`tools/gen_notices.py` rewrites `THIRD_PARTY_NOTICES.txt` from the crates
Cargo compiles into the exe; run it after changing dependencies. To build
the release zip locally, run `tools/package_release.ps1 -Tag vX.Y.Z` after
`cargo build --locked --release`; pushing a `vX.Y.Z` tag builds and
publishes it with `docs/release-notes/vX.Y.Z.md` as the release notes.

</details>

<details>
<summary><b>Test harness</b> (development only)</summary>

<br>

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

v2 fixtures (all fake, all git-ignored):

```
.venv\Scripts\python tools\gen_synth_pdf.py      # -> test-data/synth-pdf
.venv\Scripts\python tools\gen_synth_myinfo.py   # -> test-data/synth-myinfo
.venv\Scripts\python tools\check_pdf_leaks.py --self-test test-data\synth-pdf
.venv\Scripts\python tools\check_pdf_leaks.py <exported_dir> --truth test-data\synth-pdf
```

`gen_synth_pdf.py` writes text, multi-page, scanned, mixed, form and
password-protected PDFs, realistic full-page scans (200 and 300 dpi, and
phone photos with tilt and uneven light), with tricky cases (subset fonts, Form XObjects,
character spacing, rotated pages) and secrets hidden where an export must
never keep them: document info, XMP, attachments, JavaScript, annotations,
bookmarks and an earlier incremental-update revision. `gen_synth_myinfo.py`
writes fake "My info" profiles and documents that mention them in
realistic variants (case, spacing, swapped names, OCR-style typos), plus
near misses that must not match. `check_pdf_leaks.py` tries to recover every
secret from exported PDFs the way an attacker would (pypdf text extraction,
decoded strings and streams, raw bytes, leftover structure); `--self-test`
first proves it finds every planted item in the original files.
`reportlab` and `pypdf` are pinned development tools and are never shipped.

The app icon is the kanji 秘 ("secret") on a red seal. `assets/icon/` holds
its SVG sources (a 256 px master plus hand-tuned 16, 20, 24 and 32 px
versions) and the licence of the Yuji Boku font its outline comes from;
`assets/icon.ico` and `assets/icon.png` are exported from them. `tools/make_demo.py`
and `tools/make_hero.py` rebuild the README images from fake data, and
`tools/make_shots.py <out_dir> <harness exe> --readme` the screenshots in
`docs/screenshots/` (light and dark).
`tools/make_demo_gif.py` records `docs/demo.gif`: it runs a harness build as
`ivred --demo <image> <frames_dir>`, which plays a scripted sequence with
injected input and saves each frame with egui's own screenshot command (build
it first with `cargo build --release --features harness`).

`tests/manual_set.rs` opens the seven PDFs of the manual test set
(`tests/fixtures/manual-set`, made-up data) with default settings and
compares every mark with the PDF's truth file: what must be found, by which
rule, ticked or not, and what must not be found. It runs in CI.

`tools/fetch_datasets.py` downloads the public FUNSD and SROIE datasets into
`test-data/` for false-positive and speed checks on real scans. `test-data/`
is git-ignored: downloaded or generated data is never committed.

To try a rule change on those datasets in seconds instead of a full OCR run:

```
.venv\Scripts\python tools\corpus_text.py        # -> test-data/corpus-text/{sroie,funsd}
cargo run --release --example corpus_hits -- test-data\corpus-text\sroie > hits.tsv
.venv\Scripts\python tools\rule_report.py text hits.tsv 626 --labels
.venv\Scripts\python tools\rule_report.py batch <batch_out_dir> --labels
```

`corpus_hits` scans the datasets' own transcriptions as OCR text;
`rule_report.py` counts ticked and unticked marks per rule (the bar for a
new rule: none ticked and at most 1 unticked per 100 documents) and, with
`--labels`, scores the phone and card rules on SROIE against
`tools/labels/sroie_phones.tsv` and `sroie_cards.tsv` (the real numbers,
labelled by hand; positions only, no dataset text).

For screenshots, debug builds honour `IVRED_DEV_ALLOW_CAPTURE=1` to start
with capture protection off. Release builds do not contain this check.

</details>

## Roadmap

- [x] **v1:** images and text files, 12 detectors, OCR with unread-area
  warnings, burned-in export, capture and clipboard protection
- [x] **v2.0:** PDFs (text, form fields, scanned pages; exported as page
  images); a "My info" list (your own name, address, numbers) that is
  always redacted; every output re-read before it is saved; random-looking
  strings; every copy of a ticked value; settings saved
- [x] **v2.1:** Windows 11 look following light, dark and high-contrast
  themes; a drop zone when nothing is open; counts above the page that
  double as the legend; the Marks list with category colours and keyboard
  navigation; a confirm step listing what still needs a look; undo/redo;
  Show original (hold Space or Ctrl+H); a shortcuts dialog and tooltips;
  screen reader support; an optional My info password; a new app icon
- [x] **v2.2:** a second, built-in OCR engine for the lines Windows OCR
  skips; phone and card rules that leave receipt numbers alone; seed
  phrases, passwords in URLs, more API keys, MRZ lines, EU ID numbers, BIC
  codes, dates of birth and plates
- [x] **v3.0:** Live mode: a redacted mirror of one window to share in
  video calls, reading the window's own text where the app reports it;
  Hide length that never cuts a word; My info names matched as whole words
- [ ] **v3.1:** snip-and-redact hotkey; watched folder with automatic
  redaction (originals kept in an encrypted holding folder for 7 days);
  command line and a git pre-commit hook
- [ ] **v4:** optional local AI detection of names and addresses, with a
  model running on your own PC (localhost only, off by default); faces and QR codes
- [ ] **v5:** audio and video; Linux and macOS
- [ ] **Later, not yet scheduled:** PDF export that keeps the text selectable (needs its own
  PDF content editor; see [docs/pdf-export.md](docs/pdf-export.md)); DOCX

## License

[MIT](LICENSE) © 2026 Ivy Brooks
