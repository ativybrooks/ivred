# Live mode: spike and decision

Live mode shows a copy of another window (a mirror) with what IVRed finds
blacked out, for sharing in a video call instead of the window itself.

## How it works

A worker thread, a few times a second:

1. captures the chosen window's client area (`PrintWindow` with
   `PW_RENDERFULLCONTENT`: works when other windows cover it, including
   GPU-drawn browsers);
2. reads it with Windows OCR twice: once as it is, once with every
   selection or coloured band redrawn as plain text on the page's
   background (since rc2, see below);
3. runs every enabled rule (My info included) and blacks out every value
   found, every area that looks like text but was not read, and the
   numbers next to such an area;
4. only then publishes the frame.

The mirror is its own window, the only one of IVRed's that screen sharing
can see (the main window keeps its capture protection). It shows published
frames only. If capture keeps failing (window closed or minimised) or OCR
fails, it shows "Paused" and nothing of the window: it fails closed. A
frame is never shown with the boxes of another frame, so scrolling can
not move text out from under its box.

## Go / no-go

The bar: no frame with an unredacted *detected* value reaches the mirror in
testing, and it stays usable on a normal PC.

`examples/live_spike.rs` runs the shipped code path (`platform::capture_window`,
`live::redact_frame`) on a test window that scrolls fake values (IBAN,
email, phone, card, GitHub token, codice fiscale, IP) between ordinary
lines, and checks every mirrored frame against the window's own layout at
capture time.

| Run (laptop, Windows 11, 1 OCR pass) | Frames | Values on screen | Leaked | Not detected | Latency p50 / p95 |
|---|---:|---:|---:|---:|---:|
| 1100 × 640 window, 5 min | 3711 | 22 240 | 0 | 0 | 80 / 95 ms |
| 1840 × 1000 window, 1 min | 466 | 3 949 | 0 | 0 | 124 / 136 ms |

Latency is capture to published frame; the 5-minute run shared the CPU
with an OCR batch. With the full OCR of files (several passes and the
second engine) a frame takes about 3 s: too slow, so Live mode uses one
pass.

**Decision: go.**

What the spike found and fixed on the way:

- **Partly read card numbers.** Windows OCR sometimes skips most of a
  digit run ("Card:" read, "4111 1111 1111 1111" not). The unread-area
  check covered the skipped part but took the first group, right next to
  "Card:", for the end of that word, so "4111" stayed visible in about 1
  frame in 400. Live mode now grows each unread area to the read words
  beside it and over the numbers next to it (`live::widen_unread`).
- **Code fonts.** In Notepad (Consolas, dark theme) OCR read
  "mario. rossi.fake@example. com" and "IT6ø XØ54 … ØØØØ": nothing was
  detected. OCR text now reads a slashed zero as 0 in words with digits
  and joins an address split after its dots. Files benefit too.
- **Transient capture failures.** `PrintWindow` fails now and then; one
  failure no longer blanks the mirror (the last redacted frame stays up,
  which shows nothing new). Three in a row pause it.

## Limits

- Recall is that of one OCR pass: values OCR misreads are not found, as
  in files, but there is no review step. The app says so before starting.
- Large windows (over 4096 px a side) are not mirrored.
- `examples/live_window.rs` captures one real window as Live mode does
  and prints what was read and found: for checking an app by hand.

## The OCR mends on the file corpora

The code-font mends change how every image is read, so the v2.2 corpora
were rerun with the v3 build (full OCR, both engines):

| Set | v2.2.0-rc1 | v3 |
|---|---|---|
| synth: redacted / flagged | 92.6% / 95.6% | 92.6% / 95.6% |
| synth-pdf | 97.8% / 99.0% | 97.9% / 99.0% |
| synth-new | 82.1% / 86.9% | 82.1% / 86.9% |
| FUNSD: ticked / shown | 79 / 4 | 79 / 4 |
| SROIE: wrong phone ticks / shown (by line) | 2 / 46 | 2 / 47 |
| SROIE: wrong card ticks / shown | 0 / 13 | 0 / 13 |

No rule ticked anything new. (The two SROIE phone ticks are real numbers
the labels miss; see docs/v2.2-detection.md.)

## rc2: selected text (found in the rc1 manual test)

In rc1, text selected in the shared window (white on a blue highlight)
leaked. Without a selection every value was boxed; with one, values in or
next to it often were not:

- OCR splits a word where the selection starts (the colour changes), so
  a token split in two no longer matches its rule
  ("ghp_a1B2a1B2a1B" + "2a1B2...");
- the unread-area check took the highlight band for a solid shape and
  skipped it;
- OCR misreads more inside the band (slashed zeros in Consolas read as
  `e` or `€`, dots dropped from an IP address).

Fixes, all fail closed:

1. A second OCR reading of a copy where every area on another background
   than the page's is redrawn as dark text on the page's background
   (`live::flatten`). Detection runs on both readings; unread areas are
   looked for on the copy, which shows text inside bands.
2. A word holding a digit or '@' that the two readings read differently,
   or that sits on a band, is blacked out as unread.
3. Every box grows sideways over the rest of its token on the image
   itself (up to a gap as wide as a space), so a value OCR split is
   covered whole; on a band the band itself counts, so a box there covers
   the whole selected run.

The spike gained a `select` mode (a selection in the system highlight
colours that moves every 0.8 s and starts and ends mid-line, as a drag
does) and now counts every value with ink visible in the mirror, detected
or not:

| Run (1100 × 640) | Values on screen | Visible in the mirror | Time per frame p50 / p95 |
|---|---:|---:|---:|
| rc1, selection, 1 min | 5 749 | 138 | 60 / 81 ms |
| rc2, selection, 5 min (~375 selections) | 13 547 | 0 | 137 / 145 ms |
| rc2, no selection, 2 min | 5 479 | 0 | 136 / 143 ms |

The real case from the manual test (Notepad, dark theme, Consolas, the
IBAN line selected) is covered whole, as checked with
`examples/live_window.rs`. The cost: frames take about twice as long (two
readings), and boxes are wider (a box takes its whole token; on a
selection, the whole selected run).

## rc2: caret, real apps and the window's own text

The rc1 manual test also leaked with the caret on a value (Notepad, dark
theme, IBAN split at "1|010") and in Edge's Consolas text box (slashed
zeros read as `e`, `ø`). The fixes are logged in docs/decisions.md
("v3.0 rc2"). The window's own text (UI Automation) is now read besides
OCR, never instead of it.

`examples/live_apps.rs` drives the real apps (`tools/live_apps.ps1` opens
them): for each of the 8 made-up values, caret before, inside and after
it, whole, partial and cross-line selections, three frames a caret blink
apart. The truth is the app's own report of where each value is.

| App (dark theme) | Mode | Frames | Values on screen | Visible in the mirror | Time per frame p50 |
|---|---|---:|---:|---:|---:|
| Notepad | OCR + window text | 168 | 1 344 | 0 | 392 ms |
| Notepad | OCR only | 168 | 1 344 | 0 | 258 ms |
| Edge, text box | OCR + window text | 168 | 1 344 | 0 | 243 ms |
| Edge, text box | OCR only | 168 | 1 344 | 0 | 191 ms |
| Console | OCR + window text | 168 | 1 344 | 0 | 111 ms |
| Console | OCR only | 168 | 1 344 | 0 | 98 ms |

Notepad and Edge in the light theme: 0 visible in 1 344 per mode too.
OCR alone already holds on these apps; the window's text is a second
source for apps and fonts where it doesn't, at a cost of 50-130 ms per
frame on Notepad and Edge. A still window isn't read again.
