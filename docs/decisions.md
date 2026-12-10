# Decisions

Choices made while building v2.2 and v3 without a review in between. Rule
of thumb: safest for users (no leaks, fail closed), then simplest, then
smallest. One line each, with the reason.

## v2.2 detection

- **v2.2 branches from v2.1 (rc3), not the v2.0.1 master.** New rules build on the v2.1 UI and the rc2/rc3 fixes.
- **Rules are measured on the datasets' own transcriptions first** (`corpus_hits`, seconds), then confirmed by a full OCR batch per milestone. Fast iteration; the OCR run stays the final word.
- **Phone and card labels on SROIE are hand-made and store positions only.** The dataset's licence doesn't allow copying its text into the repo.
- **Test values are made up, never copied from the datasets.** Even numbers that look harmless (barcodes, loyalty cards) came from real receipts.
- **Card: a number is ticked when it passes Luhn and fits a network's prefix and length, or a card label is near.** Luhn alone passed barcodes and invoice numbers one time in ten.
- **Card: every 13-digit number needs a card label.** On receipts they are product barcodes; 13-digit Visa cards are no longer issued. Simpler than an EAN-13 check and catches non-EAN product codes too.
- **Card: invoice, receipt, reference and order labels rule a number out; a price after it or a quantity before it lowers it to unticked.**
- **Card: a labelled number that fails Luhn is still shown, unticked** (member cards, OCR misreads): visible beats hidden.
- **Phone: the nearest label before a number decides.** A phone label (TEL, FAX, H/P, Telefono) ticks it, any other number label (GST, INVOICE, MEMBER, REG) rules it out. Most receipt misfires were tax and company numbers.
- **Phone: after a phone label, any phone-shaped number on the line counts** (until the next label). Foreign national formats ("03- 5542 3213", "(603) 6243 5520") were missed; a label makes them safe to tick.
- **Phone: unlabelled bare digit runs, and unlabelled numbers of 8 digits or fewer, are shown unticked, not dropped.** They are as often document numbers, but a real number must stay visible. Exception: a bare 10-digit Italian mobile (31x-39x) stays ticked.
- **Phone keeps 2.5-3.4 unticked marks per 100 scans** (bare digit runs), above the 1/100 bar for new rules. It is an existing rule, and dropping those marks would hide real unlabelled numbers.
- **Phone: numbers starting with "00" without separators, containing a date, glued to another number or followed by a registration letter ("-W") are not phones.**
- **IBAN: in OCR text, an IBAN-shaped run is shown unticked when labelled or when look-alike fixes give a known country and check digits.** The new card rule stopped catching three garbled IBANs by accident; the IBAN rule now catches them on purpose. Text files stay exact.
- **One synthetic P.IVA went from ticked to shown.** It had been ticked only because a card mark misfired over it; it is still flagged by its own rule.
- **Second OCR engine: PaddleOCR PP-OCRv4 on rten, embedded in the exe (+15.6 MB zipped).** Reads 168 of 173 digit-run lines against 113 for Windows OCR; pure Rust, no DLL, within the 20 MB limit, so no optional zip is needed.
- **PaddleOCR reads the whole page, not only the gaps.** Windows also misreads lines it "reads"; gaps only gave 144/173. Safety over speed (about 6x slower per image).
- **No preprocessing re-reads.** With PaddleOCR they add no line; less code.
- **Models are pinned by SHA-256 from a PyPI wheel and fetched at build time; release builds require them (IVRED_REQUIRE_OCR_MODELS).** PyPI files are immutable; a dev build without them still works with Windows OCR only.
- **Phone, after the OCR batch: "00"-prefixed numbers without a phone label are shown, not ticked, and dropped when a price is inside them; a time glued before a number rules it out; unlabelled 9-digit Italian mobiles are shown.** On SROIE OCR these were most of the remaining false ticks (item codes read together with prices, tax numbers whose label OCR garbled). Text runs unchanged.
- **Card: a phone label or a time right before a number rules it out.** OCR joins TEL/FAX lines and date+time+receipt-number lines into card-length runs.
- **URL rule now runs before the password rule.** An https URL with a password inside stays redacted whole; for other schemes (postgres://, mongodb://) the password rule redacts the password.
- **New API key formats are ticked on their prefix and length alone.** Each has a fixed, distinctive prefix (glpat-, npm_, pypi-AgEIcHlwaS5vcmc, hf_, SG., shpat_, SK/AC + 32 hex, ...Q~); no hits on SROIE or FUNSD.
- **Seed phrases: ticked only with a valid BIP39 checksum; 8+ list words after a seed/recovery phrase label are shown.** Unlabelled word runs without a checksum would match lists of common words; with a label, a misread or cut-short phrase must still be visible.
- **Seed phrases: windows are matched from the end of a run.** "seed" and "phrase" are list words themselves and can pass the 4-bit checksum by chance.
- **Seed phrases: glued tokens are split into list words.** OCR often drops spaces between words ("staffacid").
- **BIP39 word list from trezor/python-mnemonic (MIT), hash-checked against bitcoin/bips.** Both copies are identical; the MIT text goes in the notices.
- **New kinds are measured on a separate synthetic set (gen_synth.py --new, test-data/synth-new).** Adding them to the main set would reshuffle it and break comparison with earlier numbers.
- **IBAN OCR fallback without a label needs 18+ characters.** On SROIE, invoice numbers after "No" read as Norwegian (15) or Belgian (16) IBANs; the garbled IBANs worth catching are long (IT, FR, DE).
- **Codice fiscale needs at least 3 real digits.** With the second engine, FUNSD showed 16-letter words ("cyperalstripping") passing as fully omocodic codes, which don't occur in practice; 1 in 26 words passes the check character.
- **Phone: an unlabelled number followed by more digit groups is not a phone.** It is the start of a longer number OCR split off its date.
- **Phone keeps about 8 unticked marks per 100 receipts on the OCR run** (bare item-code digit runs, more of them read now by the second engine). Same reason as before: an unlabelled real number must stay visible. Logged in the manual test checklist.
- **MRZ: ticked when two check digits hold, shown (unticked) for 2+ filler-heavy lines without them.** One right check digit is 1 in 10 by chance; two is 1 in 100 and MRZ shape is rare.
- **MRZ runs are matched anywhere on a line, not only alone on it.** Pasted MRZs come after labels or in CSV cells; the filler and check digits keep ordinary capitals out.
- **DNI/NIE, INSEE, NI numbers and Tessera Sanitaria are ticked on their check alone; CIE, Italian driving licence and Steuer-ID need a label.** The first have check letters/keys or distinctive shapes; the others are plain letter/digit patterns (or any 11 digits) that need context. No hits on SROIE or FUNSD.
- **NI number prefixes follow HMRC's rules** (no D, F, I, Q, U, V first; no BG, GB, NK, KN, TN, NT, ZZ), so HMRC's own example "QQ" prefix is not matched.
- **BIC: ticked after a BIC/SWIFT label on its line (or ending the line above), shown next to an IBAN, ignored elsewhere; the country must be real.** Eight capitals are often just a word ("DATABASE" is "BA" + "SE").
- **Dates of birth and plates only right after their labels.** A date or a short code alone says nothing about a person.
- **Labels may be JSON keys or CSV cells** ("date_of_birth_0", "bic_8", "Rossi;Date of birth;..."): '_' reads as a space.
- **Plates: only the Italian format since 1994.** Older and foreign plates are too varied to tell from codes, even after a label.
- **The new synthetic set always labels values.** Label-gated rules can't be measured on unlabelled values.
- **Every v2.2 rule ships: none made a ticked false positive on FUNSD, SROIE or the manual set.** The only shown-but-unticked flags above 1 per 100 documents are on SROIE receipt photos, from the two older rules: bare digit runs (phone, 7.2/100) and Luhn-valid digit runs (card, 2.0/100, down from 13.8). Kept on purpose: an unlabelled phone or card number must stay visible.
- **NI number: not when a hyphen joins it to more text.** The final SROIE run ticked one company registration number OCR read as an NI shape; fixed rather than dropping the rule.
- **v2.2 is published as 2.2.0-rc1, a pre-release.** Final tags wait for the manual tests.

## v3.0 Live mode

- **Live mode is a go.** The spike met both bars: no frame with an unredacted detected value reached the mirror (0 of 26,189 values on screen in 4,177 frames), and 80-124 ms per frame at 1100×640-1840×1000 on this PC. Details in docs/live-mode.md.
- **v3.0 is Live mode only; the snip hotkey, watched folder and command line move to v3.1.** Live mode is a large change on its own and gets its own release and manual test pass.
- **Capture with PrintWindow (PW_RENDERFULLCONTENT), one window at a time.** It works for covered windows, needs no new dependency (the windows crate already in use) and no Graphics Capture permission prompt; the chosen window is the only thing read.
- **The mirror is a separate window without capture protection; the main IVRed window keeps it.** Teams/Zoom/Meet share the mirror, never the original.
- **Fail closed: a frame is shown only after it is redacted.** A failed OCR, or 3 failed captures in a row, blanks the mirror with "Paused"; one failed capture keeps the last redacted frame (windows fail now and then while resizing).
- **One Windows OCR pass per frame, no second engine.** The full set of passes plus PaddleOCR takes about 3 s per frame; one pass takes 80-124 ms. Areas OCR can't read are blacked out instead.
- **An unread area takes in the read words with digits next to it on its line.** In the spike OCR read "Card:" but not the number after it, and the unread-area box alone left part of the number visible.
- **OCR mends for code fonts: Ø/ø in a word with digits reads as 0, and an address split at a dot or around '@' is joined.** Consolas text in Notepad hid an email and an IBAN without them. Applies to every image, so FUNSD, SROIE and the synthetic sets were rerun: no new marks, same recall (docs/live-mode.md).
- **Start is disabled while My info is locked.** Live mode would otherwise run without the user's own values and show them.
- **Auto-lock waits while Live mode runs.** Locking would stop the redaction mid-call.
- **Live mode, rc2: selected text is read twice and boxed whole.** A second OCR reading of a copy with selection and other bands redrawn as plain text; words with a digit or '@' on a band, or read differently by the two readings, are blacked out; every box grows over its whole token on the image. Selection leaked 138 of 5,749 values in rc1's spike, 0 of 13,547 now. Frames take about 137 ms instead of 80 (two readings): still usable, and showing nothing is the rule.
- **Hide length never ends a box inside a word: if the width step lands in one, the box takes the rest of it.** Box widths then reveal a little more (the next word's end), but a cut word is readable text next to the box.
- **Copies of a ticked value without digits (a name) are not found joined to more letters.** "Giulia" in "Giuliana" is another name. Values with digits (secrets, numbers) are still found inside longer words, where they are the same secret.

## v3.0 rc2: what the rc1 manual test found

- **The window's own text (UI Automation) is read besides OCR, never instead.** Notepad, browsers and terminals report their visible text and where it is; values found there are boxed exactly, whatever OCR makes of a caret or a selection. Union only: an app that reports nothing, or wrongly, still gets all of OCR.
- **UI Automation reads run on their own thread, asked at each capture, at most 1 s wait.** A full read of Notepad's tree takes about 100 ms; it runs in parallel with OCR, yet the real-app test measured Notepad at 392 ms per frame with it and 258 ms without (Edge 243 / 191, console 111 / 98). Kept: frames are still a few a second, and unchanged frames aren't read at all. A hung app can't stall the mirror for more than its timeout (400 ms per call).
- **No new crate for it.** UI Automation is in the `windows` crate already used; only the API surface grows.
- **Controls whose text the window reports (buttons, tabs, menu items, labels) skip the unread-area check; their names are scanned for values instead.** Notepad's tab bar and toolbar icons were boxed as unread text. An area is skipped only if such controls cover 85% of its width.
- **Boxes stay from frame to frame while the pixels under them are the same (a caret blink allowed), and one frame more after they change.** OCR reads a value in one frame and misses it in the next (caret on it, selection edge); its box no longer comes and goes.
- **A frame that shows nothing new (at most a 3-px-wide change, a caret) is not read again: the last frame stays up and the next look comes 400 ms later.** Safe (the last frame is redacted) and the main CPU saving when the shared window sits still.
- **Carets are taken out of the second OCR reading: solid bars at most 3 px wide and taller than the other words on their line.** A caret inside "1|010" or before "mario" split values for OCR; this was the rc1 leak with the caret on an IBAN. The first reading keeps the original pixels, so letters are never lost to it.
- **A dark page is read the second time as dark text on a light page.** On dark themes both readings were the same, so the second added nothing; OCR also reads dark-on-light better (an IP with a dropped dot was the dark-theme leak).
- **Every box is as tall as its line and grows over glyph parts above and below it (up to half its height).** On a selection OCR read a word shorter than drawn, leaving letter tops visible.
- **A found value's box takes in the value-like words right next to it (a digit, '@', or a sign between letters).** OCR matched only the first IBAN groups when the rest was garbled; the box now covers the whole number.
- **A reading with slashed-zero lookalikes (o, ø, e, Q, D) as 0 in number-like words is scanned too.** Edge's Consolas text read as "IT6e … oøøe"; scanned besides the readings, so it only adds boxes.
- **Value-like words that touch a selection (10% of their width) or that the two readings read differently are blacked out; value-like now includes a sign between letters.** "giulia.ferraresi*xample.org" (a selection edge ate the '@') had no digit or '@' and stayed readable.
- **Words of 20+ characters with 3+ letters and 3+ digits are blacked out in Live mode even without a rule.** Keys, IDs and hashes; in a small console font OCR lost the "ghp_" prefix. Hashes in a terminal get boxed too: wanted in a call.
- **Short ink runs just under an OCR box (underscores) join a token; long ones (underlines, borders) don't.** "ghp_" stayed visible next to the box of the rest of the token.
- **Unread areas grow over the rest of their token, but stop at a plain word read next to them.** Not widened at all, an email cut at a selection edge showed its tail; widened freely, they swallowed labels ("IBAN:", "Server:"). A word ending or starting with '.', '@', '_', '-' or '/' ("mario.") doesn't stop them: it may be the value's start.
- **In Live mode, words OCR split at a lone '.', '@', '_', '-' or '/' are joined back when the gaps are under a space.** Edge's light theme read "giulia" "." "ferraresi@…" and the email rule never saw an address.
- **A found value's box also takes in digit-like groups ("lelß", "eøøe") up to a code-font space away.** Edge read "1010 0000" so, and the IBAN box stopped before them.
- **The automated Live test has a case matrix (light/dark, code font, indentation, caret before/inside/after values, moving partial selections) and a real-app test (`live_apps`: Notepad, Edge text box, console; 7 caret and selection steps per value, three frames a caret blink apart; truth from the app's own UI Automation report).** The rc1 leaks came from combinations the old test never drew.
- **The second OCR engine (PaddleOCR) keeps reading every page; gating it to the areas Windows OCR doubts was tried and dropped.** Across the synthetic, PDF and ID-document corpora the gated build lost detections everywhere (11 MRZ lines, 17 API keys, 15 crypto addresses among them): Windows OCR often misreads a value confidently, with no unread area or disagreement to flag it. Its models stay loaded once per run.
- **The Live tests also ran in the light app theme (the setting switched for the test and put back).** Notepad and Edge light: 0 visible values in 1,344 per mode.
- **Releases carry a build-provenance attestation (GitHub's own `attest-build-provenance` action, pinned by commit).** `gh attestation verify` then proves a zip came from this repository's release workflow; free for public repositories, no new crate, and the exe still isn't code-signed.
- **PRIVACY.md and CODE_SIGNING_POLICY.md are new files, short, linking back to the README for details.** They didn't exist; one place to point people (and stores, later) to, without a second copy of the README to keep in step.
