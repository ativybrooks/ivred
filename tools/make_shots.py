"""Screenshots of every screen in light, dark and high contrast.

Runs `ivred --shots` (harness build) once per theme on fake inputs only:
docs/demo_ticket.png, a generated note with marks that need a look
(<out>/review_note.png, for the selected-mark and Export confirm screens),
tests/fixtures/sample.txt and, if present, a synthetic PDF from
tools/gen_synth_pdf.py. Writes <out>/<theme>-<screen>.png
and one contact sheet per screen (<out>/sheet-<screen>.png, the three
themes side by side).

With --readme, also copies the README's screenshots (light and dark)
into docs/screenshots/.

Build first:  cargo build --features harness
Usage:        python tools/make_shots.py <out_dir> [path/to/ivred.exe] [--pdf FILE] [--readme]
"""

import os
import subprocess
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
THEMES = ["light", "dark", "hc"]
# README screenshot name -> harness screen.
README_SHOTS = {"image": "image", "text": "text", "unread": "review"}
FONTS = Path(os.environ.get("WINDIR", "C:/Windows")) / "Fonts"


def review_note(path):
    """A fake note whose marks need a look: an unprefixed key after a label
    (random-looking string) and a card number whose checksum fails."""
    im = Image.new("RGB", (900, 300), "white")
    d = ImageDraw.Draw(im)
    title = ImageFont.truetype(str(FONTS / "segoeuib.ttf"), 26)
    body = ImageFont.truetype(str(FONTS / "segoeui.ttf"), 20)
    mono = ImageFont.truetype(str(FONTS / "consola.ttf"), 20)
    d.text((40, 30), "Server handover (all data fake)", font=title, fill="#1b1b1b")
    d.text((40, 90), "Contact: test.user@example.com", font=body, fill="#1b1b1b")
    d.text((40, 140), "Card on file 4111 1111 1111 1112", font=body, fill="#1b1b1b")
    d.text((40, 190), "api key: 8fK2xQmZ7vLw3NcR9tYb1HsJd4Ue6PaGq0Vz", font=mono, fill="#1b1b1b")
    im.save(path)


def main():
    args = sys.argv[1:]
    pdf = None
    readme = "--readme" in args
    if readme:
        args.remove("--readme")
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
    review = out / "review_note.png"
    review_note(review)
    inputs = [
        "--image", str(ROOT / "docs" / "demo_ticket.png"),
        "--review", str(review),
        "--text", str(ROOT / "tests" / "fixtures" / "sample.txt"),
    ]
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
    if readme:
        docs = ROOT / "docs" / "screenshots"
        docs.mkdir(exist_ok=True)
        for name, screen in README_SHOTS.items():
            for theme in ["light", "dark"]:
                Image.open(out / f"{theme}-{screen}.png").convert("RGB").save(
                    docs / f"{name}-{theme}.png", optimize=True)
        print(f"README screenshots in {docs}")


if __name__ == "__main__":
    main()
