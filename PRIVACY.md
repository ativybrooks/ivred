# IVRed privacy

IVRed runs entirely on your PC. This page is the short version; the
[README](README.md#privacy) has the details.

## What IVRed sends

Nothing. IVRed has no networking code: networking, TLS, DNS, telemetry and
auto-update crates are banned at build time with [cargo-deny](deny.toml),
and CI checks this on every push. There is no account, no analytics, no
crash reporting and no update check.

## What IVRed saves

| What | Where | Contents |
|---|---|---|
| Your exports | Where you choose (default: next to the original, as `name_redacted.ext`) | The redacted copy. Never overwrites the original. |
| `settings.txt` | `%APPDATA%\ivred\` | Box padding, Hide length, PDF export options and which rules are off. Never file names or anything from a document. |
| `myinfo.bin` | `%APPDATA%\ivred\` | Only if you save My info: your entries, encrypted for your Windows user (DPAPI) and, if you set one, with your My info password. |

Nothing else: no logs, caches, temp files or recent-file lists. Live mode
saves nothing at all; its frames live only in memory.

## What IVRed reads

- The files you open, drop or paste.
- In Live mode, the one window you pick: its pixels (a screen capture of that
  window only) and the text the window itself reports to Windows' UI
  Automation (the same text a screen reader hears). Both are used only to
  find values to black out, in memory, and dropped when Live mode stops.

## While it runs

- The IVRed window is hidden from screen capture and screen sharing by
  default (the "IVRed Live" mirror window is not: it is the one you share).
- Copied results are kept out of clipboard history and cloud clipboard.
- Document text, OCR results and pixel buffers are zeroed when a document is
  closed. Some copies (the GUI library's, Windows OCR's, PDFium's) are freed
  but can't be zeroed; see the README's Limitations.

## Reporting a problem

Please never paste real personal data into an issue. Make up a value in the
same format and use the
[missed detection](https://github.com/ativybrooks/ivred/issues/new?template=missed-detection.yml)
template.
