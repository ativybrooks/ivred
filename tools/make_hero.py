"""Compose the README before/after hero images from fake tickets redacted by
ivred itself.

Usage:
  python tools/make_demo.py                                   # -> test-data/hero
  cargo run --release --features harness -- --batch test-data/hero test-data/hero-out
  python tools/make_hero.py test-data/hero test-data/hero-out # -> docs/hero-{light,dark}.png
"""

import os
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

FONTS = Path(os.environ.get("WINDIR", "C:/Windows")) / "Fonts"
DOCS = Path(__file__).resolve().parent.parent / "docs"

# Page colours of GitHub's light and dark themes, so the image blends in.
PAGE = {
    "light": {"bg": (255, 255, 255), "label": (31, 35, 40), "muted": (89, 99, 110), "line": (208, 215, 222),
              "accent": (37, 99, 235)},
    "dark": {"bg": (13, 17, 23), "label": (230, 237, 243), "muted": (145, 152, 161), "line": (48, 54, 61),
             "accent": (88, 140, 255)},
}


def framed(img, line, radius=14):
    """Rounded corners and a 1 px border."""
    w, h = img.size
    mask = Image.new("L", (w, h), 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, w - 1, h - 1], radius=radius, fill=255)
    out = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    out.paste(img.convert("RGBA"), (0, 0), mask)
    ImageDraw.Draw(out).rounded_rectangle([0, 0, w - 1, h - 1], radius=radius, outline=line, width=2)
    return out


def compose(theme, before, after):
    p = PAGE[theme]
    a, b = framed(before, p["line"]), framed(after, p["line"])
    gap, top, margin = 90, 64, 8
    w = margin * 2 + a.width + gap + b.width
    h = top + max(a.height, b.height) + margin
    out = Image.new("RGBA", (w, h), p["bg"] + (255,))
    d = ImageDraw.Draw(out)
    label = ImageFont.truetype(str(FONTS / "segoeuib.ttf"), 28)
    x0, x1 = margin, margin + a.width + gap
    d.text((x0 + 4, 14), "Before", font=label, fill=p["muted"])
    d.text((x1 + 4, 14), "After ivred", font=label, fill=p["label"])
    out.alpha_composite(a, (x0, top))
    out.alpha_composite(b, (x1, top))
    # Arrow between the panels.
    cy, ax0, ax1 = top + a.height // 2, x0 + a.width + 20, x1 - 20
    d.line([ax0, cy, ax1 - 14, cy], fill=p["accent"], width=6)
    d.polygon([(ax1, cy), (ax1 - 22, cy - 15), (ax1 - 22, cy + 15)], fill=p["accent"])
    return out.convert("RGB")


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    src, red = Path(sys.argv[1]), Path(sys.argv[2])
    for theme in PAGE:
        before = Image.open(src / f"ticket-{theme}.png")
        after = Image.open(red / f"ticket-{theme}_redacted.png")
        path = DOCS / f"hero-{theme}.png"
        compose(theme, before, after).save(path, optimize=True)
        print(f"wrote {path}")


if __name__ == "__main__":
    main()
