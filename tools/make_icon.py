"""Draws the ivred app icon: a page with text lines and black redaction bars.

Usage:  python tools/make_icon.py
Writes assets/icon.ico (16-256 px, embedded in the exe by build.rs) and
assets/icon.png (256 px, the window icon).
"""

from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
SS = 4  # supersampling
BG = (37, 99, 235)
PAGE = (255, 255, 255)
TEXT = (160, 168, 180)
BAR = (0, 0, 0)


def draw(size):
    s = size * SS
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    u = s / 32  # design grid: 32 units
    d.rounded_rectangle([0, 0, s - 1, s - 1], radius=6 * u, fill=BG)
    d.rounded_rectangle([7 * u, 4 * u, 25 * u, 28 * u], radius=1.5 * u, fill=PAGE)
    # Rows of the page: text, redacted, text, redacted, text.
    rows = [(TEXT, 10, 21), (BAR, 10, 22), (TEXT, 10, 18), (BAR, 10, 20), (TEXT, 10, 16)]
    y = 7.5
    for color, x0, x1 in rows:
        h = 3 if color == BAR else 1.6
        d.rectangle([x0 * u, y * u, x1 * u, (y + h) * u], fill=color)
        y += h + 1.6
    return img.resize((size, size), Image.LANCZOS)


def main():
    out = ROOT / "assets"
    out.mkdir(exist_ok=True)
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    big = draw(256)
    big.save(out / "icon.png", optimize=True)
    # Pillow writes each size from its own source frame when given them all.
    big.save(out / "icon.ico", sizes=[(n, n) for n in sizes], append_images=[draw(n) for n in sizes])
    print(f"wrote {out / 'icon.ico'} and {out / 'icon.png'}")


if __name__ == "__main__":
    main()
