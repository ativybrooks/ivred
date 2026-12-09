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
