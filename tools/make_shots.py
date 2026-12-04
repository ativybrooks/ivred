"""Screenshots of every screen in light, dark and high contrast.

Runs `ivred --shots` (harness build) once per theme on fake inputs only:
docs/demo_ticket.png, tests/fixtures/sample.txt and, if present, a
synthetic PDF from tools/gen_synth_pdf.py. Writes <out>/<theme>-<screen>.png
and one contact sheet per screen (<out>/sheet-<screen>.png, the three
themes side by side).

Build first:  cargo build --features harness
Usage:        python tools/make_shots.py <out_dir> [path/to/ivred.exe] [--pdf FILE]
"""

import subprocess
import sys
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
THEMES = ["light", "dark", "hc"]


def main():
    args = sys.argv[1:]
    pdf = None
    if "--pdf" in args:
        i = args.index("--pdf")
        pdf = args[i + 1]
        del args[i : i + 2]
    if not args:
        sys.exit(__doc__)
    out = Path(args[0])
    exe = Path(args[1]) if len(args) > 1 else ROOT / "target" / "debug" / "ivred.exe"
    if pdf is None:
        default = ROOT / "test-data" / "synth-pdf" / "pdf_000_text.pdf"
        pdf = str(default) if default.exists() else None
    out.mkdir(parents=True, exist_ok=True)
    inputs = ["--image", str(ROOT / "docs" / "demo_ticket.png"), "--text", str(ROOT / "tests" / "fixtures" / "sample.txt")]
    if pdf:
        inputs += ["--pdf", pdf]
    for theme in THEMES:
        subprocess.run([str(exe), "--shots", str(out), "--theme", theme, *inputs], check=True, timeout=300)
    screens = sorted({p.stem.split("-", 1)[1] for p in out.glob("light-*.png")})
    for screen in screens:
        shots = [Image.open(out / f"{t}-{screen}.png") for t in THEMES if (out / f"{t}-{screen}.png").exists()]
        w, h = shots[0].size
        sheet = Image.new("RGB", (w // 2 * len(shots) + 16 * (len(shots) - 1), h // 2), "#7d838b")
        for i, im in enumerate(shots):
            sheet.paste(im.convert("RGB").resize((w // 2, h // 2), Image.LANCZOS), (i * (w // 2 + 16), 0))
        sheet.save(out / f"sheet-{screen}.png")
    print(f"{len(screens)} screens x {len(THEMES)} themes in {out}")


if __name__ == "__main__":
    main()
