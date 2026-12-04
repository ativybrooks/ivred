"""Render the fake support-ticket screenshots used in the README.

- docs/demo_ticket.png: full helpdesk window (app screenshots).
- test-data/hero/ticket-light.png, ticket-dark.png: compact ticket for the
  README before/after hero (see tools/make_hero.py).

Every value is a well-known test value or made up.

Usage:  python tools/make_demo.py
"""

import os
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

FONTS = Path(os.environ.get("WINDIR", "C:/Windows")) / "Fonts"
ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / "docs"
HERO = ROOT / "test-data" / "hero"

THEMES = {
    "light": {"bg": (255, 255, 255), "bar": (36, 41, 47), "bar_text": (230, 230, 230), "side": (246, 248, 250),
              "muted": (90, 96, 104), "title": (20, 24, 28), "text": (30, 34, 38), "box": (246, 248, 250),
              "box_line": (220, 224, 228), "warn": (150, 60, 60)},
    # Grey rather than near-black, so IVRed's black boxes stay visible.
    "dark": {"bg": (40, 44, 52), "bar": (28, 31, 37), "bar_text": (220, 223, 228), "side": (33, 37, 43),
             "muted": (150, 157, 168), "title": (236, 239, 244), "text": (220, 223, 228), "box": (33, 37, 43),
             "box_line": (62, 68, 81), "warn": (240, 120, 110)},
}

BODY = [
    "Buongiorno, I was charged twice for order 10293.",
    "Please refund to IBAN IT60 X054 2811 1010 0000 0123 456",
    "or to the card 5555 5555 5555 4444 used for the payment.",
    "My codice fiscale is RSSMRA85T10A562S, P.IVA IT01234567897.",
]


def font(name, size):
    return ImageFont.truetype(str(FONTS / name), size)


def render(theme, compact):
    t = THEMES[theme]
    w, h = (700, 470) if compact else (1100, 640)
    side = 0 if compact else 220
    img = Image.new("RGB", (w, h), t["bg"])
    d = ImageDraw.Draw(img)
    ui, ui_b, small, mono = font("segoeui.ttf", 18), font("segoeuib.ttf", 26), font("segoeui.ttf", 15), \
        font("consola.ttf", 17)

    d.rectangle([0, 0, w, 44], fill=t["bar"])
    d.text((20, 11), "Helpdesk  ›  Ticket #4821", font=ui, fill=t["bar_text"])
    if side:
        d.rectangle([0, 44, side, h], fill=t["side"])
        for i, item in enumerate(["Inbox", "Assigned to me", "Waiting", "Solved", "Reports"]):
            d.text((24, 70 + i * 36), item, font=ui, fill=t["muted"])

    x, y = side + (28 if compact else 40), 70
    d.text((x, y), "Refund request - wrong charge", font=ui_b, fill=t["title"])
    y += 50
    if compact:
        d.text((x, y), "From: Mario Rossi <mario.rossi@example.com>", font=small, fill=t["muted"])
        y += 24
        d.text((x, y), "Tel. +39 333 123 4567", font=small, fill=t["muted"])
    else:
        d.text((x, y), "From: Mario Rossi <mario.rossi@example.com>   ·   Tel. +39 333 123 4567", font=small,
               fill=t["muted"])
    y += 44
    for line in BODY:
        d.text((x, y), line, font=ui, fill=t["text"])
        y += 34
    y += 20
    d.rounded_rectangle([x - 12, y - 10, w - (28 if compact else 40), y + 96], radius=8, fill=t["box"],
                        outline=t["box_line"])
    d.text((x, y), "Internal note (do not share):", font=small, fill=t["warn"])
    d.text((x, y + 28), "password: Tr0ub4dor&3", font=mono, fill=t["text"])
    d.text((x, y + 56), "deploy token ghp_8fK2xQmZ7vLw3NcR9tYb1HsJd4Ue6PaGq0Vz", font=mono, fill=t["text"])
    return img


def main():
    HERO.mkdir(parents=True, exist_ok=True)
    render("light", compact=False).save(DOCS / "demo_ticket.png")
    for theme in THEMES:
        render(theme, compact=True).save(HERO / f"ticket-{theme}.png")
    print(f"wrote {DOCS / 'demo_ticket.png'} and {HERO}")


if __name__ == "__main__":
    main()
