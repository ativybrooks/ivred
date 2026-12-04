# How IVRed removes redacted content from PDFs

Status: **accepted** (2026-12-02, v2)

## The problem

A PDF page is a program that draws text, images and shapes. A black box
drawn on top hides the content on screen, but the text is still in the file
and can be selected, copied, searched or extracted. The same goes for
everything outside the page content: metadata, attachments, form values,
bookmarks, annotations, JavaScript and earlier saved versions. Real
redaction means the redacted content is **no longer in the file in any
form**.

## Options

### (a) Flatten: rasterize every page (proposed default)

Each page is rendered to an image with PDFium, the boxes are burned into
the pixels, and a **new** PDF is written with one image per page.

- **What is removed:** everything. The output contains only page images
  and the minimum structure to show them. No text layer, fonts, vector
  content, annotations, form fields, attachments, scripts, metadata, XMP,
  bookmarks or earlier revisions, because nothing is copied from the
  original. Redacted pixels are overwritten before encoding.
- **Why it's reliable:** it doesn't depend on understanding the original
  file. Hidden text (white, off-page, under images, invisible OCR layers),
  `/ActualText` tags, shared Form XObjects, Type 3 and subset fonts
  simply don't survive, because only what is drawn reaches the image.
- **Costs:** text is no longer selectable or searchable, links and form
  fields stop working, accessibility tags are lost, vector content becomes
  pixels, and the file is usually larger. A quality setting picks the
  resolution (150, 200 or 300 dpi) and the encoding per page (JPEG,
  smaller; or PNG/Flate, lossless). Output sizes for the harness PDFs are
  below.
- **What it can't fix:** a secret IVRed didn't detect stays visible in the
  image, exactly as with screenshots. Detection, the unread-area warning
  and the verification re-scan (M5) address that.

### (b) Keep text: remove the content under the boxes

The original file is edited: every text glyph, image pixel and vector path
that touches a box is removed, the box is drawn, and the rest of the page
stays as it was (selectable text, vectors, small size).

To be safe this has to handle, at least:

- text objects that only partly overlap a box: split them and re-emit the
  remaining glyphs with the same font, encoding and positions (subset
  fonts without a usable `/ToUnicode`, Type 3 fonts, `TJ` kerning arrays,
  character and word spacing, rotated or skewed text)
- content in Form XObjects shared by several pages
- images under a box, in any encoding (JPEG, JPEG 2000, JBIG2, CCITT,
  inline images, soft masks): decode, blank the pixels, re-encode
- text drawn as vector outlines, shadings and patterns
- invisible content: render mode 3 text (OCR layers), white text, text
  clipped away or placed under images, optional-content layers that are
  switched off
- duplicates of the text elsewhere: `/ActualText` and `/Alt` in tagged
  PDFs, annotation appearances, form-field values
- a subtle leak: the positions of the remaining glyphs on a line can
  reveal the width of what was removed (published "deredaction" attacks
  recover names this way), so the line has to be re-laid out or padded

Each of these is a known source of failed real-world redactions. The
removal must also be applied to the copy PDFium saves, then the result is
rewritten from scratch (no incremental update) and stripped like (a).

## Decision

1. **Flatten (a) is the default and the only mode until (b) is proven.**
   It's the approach whose safety doesn't depend on parsing every PDF
   feature correctly.
2. **Keep text (b) is the M8 spike.** It ships only if the verification
   re-scan (M5) and the harness leak check (`tools/check_pdf_leaks.py`
   with only the redacted values) pass on 100% of the harness PDFs,
   including subset fonts, Form XObjects, character spacing and rotated
   pages. Otherwise it waits for a later version. When offered, the UI
   says plainly that it's the less conservative option.
3. **Both modes always strip** document info, XMP, attachments,
   JavaScript and actions, annotations, form fields, all bookmarks (v2
   drops every bookmark) and earlier revisions, and write a single,
   non-incremental file.
4. **Hide length** is an optional setting (off by default) that widens
   boxes so their width doesn't reveal the length of the hidden text; see
   below.
5. **Every export is checked before it's saved** (M5): text extracted
   from the output, its decoded streams, and OCR of the rendered output
   must not contain any ticked match, otherwise the export is blocked.
   Implemented in `src/verify.rs`; images, text files and Copy are
   checked the same way.

## Box width reveals length (both modes, and images)

A black box as wide as the hidden text tells an attacker how long it was.
With the font and size known from the rest of the page, the width narrows
the candidates: a short name versus a long one, how many digits a number
had, sometimes the exact value when the list of possibilities is small
(names from a staff list, amounts). It's the same class of attack as the
glyph-position leak above, and it applies to flattened PDFs and images as
much as to "keep text".

**Hide length** (optional setting, **off by default**) makes boxes stop
revealing it:

- Each box is widened to the next fixed step: a multiple of a few
  character widths of the surrounding text (for images and scanned pages
  the step comes from the text height, since there is no font).
- When the redacted text ends a line or a form field, the box is extended
  to the end of the line or field instead.
- Boxes only grow, never shrink, and are clipped to the page or image.
  Growing may cover a little neighbouring text; that's the trade-off, and
  the preview shows exactly what will be covered.

It stays off by default because wider boxes hide more of the document
than needed; the README's limitations explain the risk and when to turn
it on. Built in M4 together with flatten export, for images too, with a
test that every box width is a step multiple or reaches the line end.

## How (a) will be built (M4)

- PDFium renders each page as displayed (page rotation applied, form-field
  appearances drawn) at the chosen dpi; the same renderer drives the
  preview, so what you see is what is burned.
- Boxes come from the text layer's character positions and from OCR of
  the rendered page (images, scanned pages, annotation and form
  appearances, glyphs without a Unicode mapping), plus boxes drawn by
  hand. Padding works as for images.
- The output is written with a small PDF writer
  ([pdf-writer](https://crates.io/crates/pdf-writer) 0.15, from the Typst
  project, MIT/Apache-2.0, pure Rust; its only dependencies are bitflags,
  itoa, memchr and ryu, all already common in Rust builds).
  It writes exactly what IVRed asks for: a catalog, a page tree, and per
  page one image XObject and a one-line content stream. No info
  dictionary, no XMP, one cross-reference table. Writing the file with
  PDFium instead was considered; pdf-writer makes the exact contents of
  the output explicit and testable, which matters more here than saving a
  dependency. It will be checked with cargo-deny like every crate.
- Page size in points is preserved, so the output prints at the same size.
- Output buffers are zeroized; the file is written once, only to the path
  chosen in the Save dialog.
- `tools/check_pdf_leaks.py` runs on every harness export: all visible
  secrets and all hidden traps must be unrecoverable.

## Measured (M4)

On the harness PDFs (60 synthetic PDFs plus 18 realistic scans, 2
password-protected files excluded), per page, with the export's own time:

| Setting | Text pages | Scanned pages |
|---|---:|---:|
| 150 dpi JPEG | 166 KB, 100 ms | 244 KB, 136 ms |
| 150 dpi lossless | 91 KB, 75 ms | 811 KB, 329 ms |
| 200 dpi JPEG | 254 KB, 158 ms | 406 KB, 196 ms |
| 200 dpi lossless | 131 KB, 99 ms | 1405 KB, 474 ms |
| 300 dpi JPEG | 476 KB, 337 ms | 811 KB, 371 ms |
| 300 dpi lossless | 210 KB, 197 ms | 2735 KB, 885 ms |
| **150 dpi, smaller per page** | 91 KB, 117 ms | 228 KB, 318 ms |
| **200 dpi, smaller per page (default)** | 131 KB, 199 ms | 381 KB, 527 ms |
| **300 dpi, smaller per page** | 210 KB, 420 ms | 748 KB, 1030 ms |

Originals: ~15 KB per text page, ~620 KB per scanned page. Text pages
compress better losslessly (they are mostly white), scans as JPEG, so the
default encodes each page both ways and keeps the smaller.
`tools/check_pdf_leaks.py` found nothing recoverable in any export, at every
setting, with Hide length on or off.

## Keep text spike (M8): no-go for v2

The code is not in v2: it lives on the branch `spike/keep-text`, as
`src/keep_text.rs` on PDFium's page-object API, reachable only from the
test harness there (`ivred --batch <in> <out> --keep-text`, a
`--features harness` build). How it works, per page with boxes:

- annotations are merged into the page content, then removed;
- every text object on the page is rebuilt one glyph at a time with its
  own font and matrix, leaving out glyphs under a box (centre inside, or
  more than 20% of the glyph covered);
- Form XObjects that touch a box are replaced by copies of their contents
  (PDFium can't rewrite a form's stream);
- image pixels under a box are blanked, paths entirely under a box are
  removed, and black rectangles are drawn on top;
- the rest of the line after a box moves to a fixed gap after it (a
  quarter of the line height), so the gap doesn't give away the hidden
  width;
- the page is regenerated, the file saved without incremental updates,
  imported into a new document and stripped like (a).

Measured with `tools/eval_keep_text.py` on 100 PDFs (195 pages): the 78
harness PDFs that open, plus 20 new ones from `tools/gen_synth_pdf.py
--inline` with kerned `TJ` arrays, character and word spacing, horizontal
scaling, subset TrueType fonts, a header Form XObject on every page and
rotated pages. 3,851 redacted values and hidden traps were searched.

| Criterion | Result |
|---|---|
| Verifier re-scan and independent recovery (`check_pdf_leaks.py`, only the redacted values) | **pass**: 0 of 100 PDFs |
| Remaining text still selectable | **fail**: 711 of 11,030 words clear of the boxes are lost, all on pages rotated 180° (8 PDFs) |
| Width leak: text after a box left at its exact original position | without moving: 799 of 799 boxes; as exported: **6 of 799** (6 PDFs). Another 30 were already one gap after the box (moved by under 0.5 px) |
| Content it reported it couldn't remove | 0 |
| Pixels changed more than 4 px from any box | 19 pages, 3 to 224 px each: anti-aliasing from redrawing glyphs one at a time. The crops look identical and no content is lost. 22 more pages lost only the note-annotation icon, which every export removes |

It doesn't meet the agreed bar, so it waits for a later version.

**Failing cases.**

- Selectable text, rotated 180°: `pdf_011`, `pdf_018`, `pdf_051`,
  `inline_009`, `inline_010`, `inline_011`, `inline_014`, `inline_018`.
  The page looks right, but text extraction returns the rebuilt glyphs in
  reverse order ("aticilpse" for "esplicita"), so search and copy fail.
  Inserting the glyphs in reverse order made no difference. Separate
  one-glyph objects don't give PDFium the reading order a single text
  object gives.
- Width leak, as exported: one box each in `inline_002`, `inline_005`,
  `inline_007`, `inline_009`, `inline_015`, `inline_016`. All but
  `inline_016` have rotated pages or a Form XObject. Not diagnosed further.

**Found and fixed during the spike** (each would have leaked or broken
pages):

- PDFium's `FPDFPage_GenerateContent` drops character spacing (`Tc`) from
  text objects it didn't change. Hence every text object on an edited
  page is rebuilt, and untouched pages are never regenerated.
- `FPDFFormObj_RemoveObject` doesn't rewrite the form's stream: the
  removed text stayed in the file and was still drawn. Hence forms are
  replaced by copies of their contents.
- A new PDFium document gets an `/Info` dictionary (creation date,
  producer), which is now blanked.
- The verifier matched a short URL inside an embedded font program's
  binary data. Font programs are now skipped (fixed for every export).

**What a later version needs.** A content-stream editor of our own: parse
each content stream and form, delete the operands under a box inside the
original `TJ`/`Tj` (keeping the text objects, their state and reading
order), and replace the deleted width with a fixed kerning gap. It would
write the forms it changes too. That means either a PDF object library
(lopdf or similar, a big dependency to approve first) or a minimal
parser/writer for content streams and xref tables. The harness checks,
the `--inline` generator and `tools/eval_keep_text.py` on `spike/keep-text`
are ready to measure it.
