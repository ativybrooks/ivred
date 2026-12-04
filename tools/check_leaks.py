"""Try to recover redacted values from every IVRed output format, with tools
independent of IVRed (the M5 harness test).

For each output of `ivred --batch <in> <out>`, every value that IVRed
redacted (per `<out>/evaluation.json` from tools/evaluate.py: all truth
values except those listed as missed or not redacted by default) is
searched for in:

  text files   the output text
  images       Windows OCR of the output image, read through PowerShell's
               own WinRT bridge (tools/ocr_winrt.ps1), at its size and
               upscaled, with no preprocessing from IVRed
  PDFs         every page image pypdf extracts from the output, OCR'd the
               same way, plus tools/check_pdf_leaks.py (text, strings,
               streams and structure) for every truth value

Values are compared ignoring case, spaces, punctuation and the characters
OCR confuses (0/O, 1/l/I, 5/S, 8/B, 2/Z, rn/m). Values shorter than six
characters after that must match a whole word.

Usage:
  python tools/check_leaks.py <out_dir> --truth <in_dir>

Exit code 1 if any redacted value is recovered.
"""

import argparse
import io
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image
from pypdf import PdfReader

sys.path.insert(0, str(Path(__file__).parent))
import check_pdf_leaks  # noqa: E402

MIN_SUBSTRING = 6
MAX_OCR_SIDE = 4000
TEXT_EXT = {".txt", ".log", ".md", ".csv"}
IMAGE_EXT = {".png", ".jpg", ".jpeg", ".webp"}
FOLD = str.maketrans({"o": "0", "i": "1", "l": "1", "|": "1", "!": "1", "s": "5", "b": "8", "z": "2"})


def normalize(s):
    s = s.lower().replace("rn", "m")
    s = re.sub(r"[^\w@]|_", "", s)
    return s.translate(FOLD)


def found(value, text):
    v = normalize(value)
    if not v:
        return False
    if len(v) >= MIN_SUBSTRING:
        return v in normalize(text)
    return any(normalize(w) == v for w in text.split())


def ocr(paths):
    """{path: text} read by Windows OCR via PowerShell."""
    if not paths:
        return {}
    with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False, encoding="utf-8") as f:
        f.write("\n".join(str(p) for p in paths))
        listing = f.name
    script = Path(__file__).with_name("ocr_winrt.ps1")
    out = subprocess.run(
        ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(script), listing],
        capture_output=True, check=True,
    ).stdout.decode("utf-8", "replace")
    Path(listing).unlink()
    texts, current = {}, None
    for line in out.splitlines():
        if line.startswith("=== "):
            current = line[4:].strip()
            texts[current] = ""
        elif current is not None:
            texts[current] += line + "\n"
    return texts


def ocr_inputs(img, stem, tmp):
    """The image as PNG at its size and upscaled (an attacker would try both)."""
    img = img.convert("RGB")
    out = []
    for scale in (1.0, 2.0):
        s = min(scale, MAX_OCR_SIDE / max(img.size))
        if out and s <= 1.0:
            break
        im = img if s == 1.0 else img.resize((round(img.width * s), round(img.height * s)), Image.LANCZOS)
        p = tmp / f"{stem}_{scale:g}.png"
        im.save(p)
        out.append(p.resolve())
    return out


def truth_for(output, truth_dir):
    name = output.name
    stem, ext = name.rsplit(".", 1) if "." in name else (name, "")
    original = stem.removesuffix("_redacted")
    for cand in truth_dir.glob(original + ".*.truth.json"):
        return cand.name.removesuffix(".truth.json"), json.loads(cand.read_text(encoding="utf-8"))
    return None, None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out_dir", type=Path)
    ap.add_argument("--truth", type=Path, required=True)
    args = ap.parse_args()

    evaluation = json.loads((args.out_dir / "evaluation.json").read_text(encoding="utf-8"))
    # Values IVRed didn't detect, or only flagged, aren't redacted: finding
    # them is a recall miss (in evaluation.md), not a leak.
    not_redacted = {(m["file"], m["value"]) for k in ("missed", "not_redacted_by_default") for m in evaluation[k]}

    jobs = []  # (output, original name, redacted values, kind, OCR inputs)
    leaks = []
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        for i, out in enumerate(sorted(args.out_dir.iterdir())):
            ext = out.suffix.lower()
            if out.name.startswith(("report.", "evaluation.")) or ext not in TEXT_EXT | IMAGE_EXT | {".pdf"}:
                continue
            original, truth = truth_for(out, args.truth)
            if truth is None:
                continue
            secrets = truth["secrets"] if isinstance(truth, dict) else truth
            values = [s["value"] for s in secrets if (original, s["value"]) not in not_redacted]
            if ext in TEXT_EXT:
                text = out.read_text(encoding="utf-8", errors="replace")
                leaks += [(out.name, "text", v) for v in values if found(v, text)]
            elif ext in IMAGE_EXT:
                jobs.append((out, values, "image", ocr_inputs(Image.open(out), f"f{i}", tmp)))
            else:
                # Flattened: no value may be in the file's text or data.
                every = check_pdf_leaks.all_values(truth)
                leaks += [(out.name, f"pdf {f['where']}", f["what"]) for f in check_pdf_leaks.check(out, every)]
                inputs = []
                for p, page in enumerate(PdfReader(out).pages):
                    for k, im in enumerate(page.images):
                        inputs += ocr_inputs(Image.open(io.BytesIO(im.data)), f"f{i}_p{p}_{k}", tmp)
                jobs.append((out, values, "pdf page images", inputs))

        texts = ocr([p for job in jobs for p in job[3]])
        for out, values, kind, inputs in jobs:
            text = "\n".join(texts.get(str(p), "") for p in inputs)
            leaks += [(out.name, f"{kind} (OCR)", v) for v in values if found(v, text)]

    checked = sum(1 for _ in args.out_dir.iterdir())
    print(f"{checked} files in {args.out_dir}; {len(jobs)} OCR-checked; {len(leaks)} redacted value(s) recovered")
    for name, where, value in leaks:
        masked = value[:2] + "…" + value[-2:] if len(value) > 6 else "…"
        print(f"  {name}: {where}: {masked} ({len(value)} chars)")
    return 1 if leaks else 0


if __name__ == "__main__":
    sys.exit(main())
