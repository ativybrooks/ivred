# Skipped digit lines: preprocessing and a second OCR engine (v2.2 M3)

Windows OCR can drop a whole line made of runs of one digit
("4111 1111 1111 1111"). IVRed flags such areas as *not read*, so they are
never silently left visible, but the value itself is not detected. This
note records what was tried and what was measured.

## Test set

`tools/gen_digit_runs.py`: 120 fake images, 2-6 lines each, one or two of
them digit runs (cards, account numbers, PINs, a phone, a fake IBAN), in
10 Windows fonts at 12-32 px, 30% blurred, 40% JPEG. 173 digit-run lines,
225 ordinary lines with digits. All values are made up.

`examples/ocr_probe.rs` runs the app's normal multi-pass OCR, then re-reads
every area left *not read* with each candidate preprocessing;
`tools/eval_digit_runs.py` scores it. A line counts as read when its digits
appear, exactly, in the text read over it.

## Windows OCR as shipped (rc3)

| | Lines |
|---|---:|
| Read | 113 / 173 (65.3%) |
| Not read, flagged as *not read* | 32 |
| Not read, not flagged | 28 |

The 28 unflagged ones are almost all **misreads**, not skips: O for 0
("ITOO XOOO"), S for 5, "gggg" for 9999. There is text over the line, so it
isn't a blank area. Two are partial skips: one group of `9999 9999` or half
of `2222 2222 2222 2222` missing with nothing flagged.

## Preprocessing the areas not read (32 lines)

| Re-read of the area | Recovered exactly | Wrong digits |
|---|---:|---:|
| crop with margin, 1x / 2x / 3x | 0 | 0 |
| black/white at 2x, bold, slanted | 0 | 1 |
| stretched wider or narrower | 0 | 0 |
| split into words, each read alone | 1 | 7 |
| glyphs re-spaced (gap ~1.2x text height) | 5 | 2 |
| each word read after a word the page already read ("Card: 1111") | 11 | 5 |
| **re-spaced or context word, together** | **16 (50%)** | |

Windows OCR never reads a word made of one repeated bar-like glyph
("1111") on its own, at any scale or contrast. It does read it next to
other text. Preprocessing brings the total from 113 to **129 / 173
(74.6%)**. Each extra call takes 3-30 ms (only on areas not read).

## A second engine

| Engine | Licence | Size added | Digit-run lines read | Speed |
|---|---|---|---:|---|
| Windows OCR (now) | in Windows | 0 | 113 (65.3%) | ~95 ms / image (all passes) |
| PaddleOCR PP-OCRv4 (det + rec, via onnxruntime 1.32) | Apache-2.0 | onnxruntime.dll 22.7 MB + models 15.6 MB = 38 MB | 157 (90.8%) | ~850 ms / image (Python, CPU) |
| **Windows or PaddleOCR** | | | **167 (96.5%)** | |
| ocrs (pure Rust) | code MIT/Apache, models CC-BY-SA-4.0 | ~12 MB models | not measured | |
| Tesseract 5 | Apache-2.0 | C++ library + Leptonica, ~10 MB + 4 MB per language | not measured | |

PaddleOCR misses different lines from Windows OCR (it drops `7777777777`
and `4444 4444 4444 4448`; Windows drops `1111`), so the two together read
almost everything. ocrs was not measured: its current model download was
refused and the public checkpoints are from January 2024. Tesseract needs
a C++ build of Tesseract and Leptonica for Windows; not tried because
PaddleOCR already answers the question.

## Decision

- Keep the *not read* flag as it is: an area is cleared only where some
  pass actually reads words.
- PaddleOCR goes in the **main zip**, run by rten (a pure-Rust model
  runtime, no onnxruntime DLL). The two models are embedded in ivred.exe:
  the zip grows by 15.6 MB (rc1 release zip: 8.2 → 24.1 MB), within the 20 MB limit.
  They come from the rapidocr-onnxruntime 1.4.4 wheel on PyPI, pinned by
  SHA-256 in tools/fetch_ocr_models.ps1 and build.rs. Nothing is
  downloaded at run time.
- PaddleOCR reads the **whole page** as a pass of its own, rather than only
  the lines Windows OCR left unread: Windows also misreads lines it does
  "read" (O for 0, S for 5), and detection runs on every pass's text.
  Reading only the gaps found 144 of 173 lines; the full pass finds 168.
- The preprocessing re-reads are **not added**: with PaddleOCR they find no
  line it misses (both reach 167 in the Python test), so they would be code
  for nothing.

## Result in ivred (M4)

| | Lines read (of 173) | Missed, not flagged | Time per image |
|---|---|---|---|
| Windows OCR (rc3) | 113 | 28 | 95 ms |
| Windows + PaddleOCR | 168 | 5 | 566 ms |

The 4111 1111 1111 1111 test image is now read and its card ticked.
The cost is speed: about 6x on these small images. For files this is worth
it; Live mode (v3) needs its own budget and may run Windows OCR only.
