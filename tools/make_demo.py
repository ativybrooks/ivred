"""Render docs/demo_ticket.png: a fake support-ticket screenshot used for
the README screenshots. Every value is a well-known test value or made up.

Usage:  python tools/make_demo.py
"""

import os
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

FONTS = Path(os.environ.get("WINDIR", "C:/Windows")) / "Fonts"
OUT = Path(__file__).resolve().parent.parent / "docs" / "demo_ticket.png"


def main():
    w, h = 1100, 640
    img = Image.new("RGB", (w, h), (255, 255, 255))
    d = ImageDraw.Draw(img)
    ui = ImageFont.truetype(str(FONTS / "segoeui.ttf"), 18)
    ui_b = ImageFont.truetype(str(FONTS / "segoeuib.ttf"), 26)
    small = ImageFont.truetype(str(FONTS / "segoeui.ttf"), 15)
    mono = ImageFont.truetype(str(FONTS / "consola.ttf"), 17)

    d.rectangle([0, 0, w, 44], fill=(36, 41, 47))
    d.text((20, 11), "Helpdesk  ›  Ticket #4821", font=ui, fill=(230, 230, 230))
    d.rectangle([0, 44, 220, h], fill=(246, 248, 250))
    for i, item in enumerate(["Inbox", "Assigned to me", "Waiting", "Solved", "Reports"]):
        d.text((24, 70 + i * 36), item, font=ui, fill=(90, 96, 104))

    x, y = 260, 70
    d.text((x, y), "Refund request - wrong charge", font=ui_b, fill=(20, 24, 28))
    y += 50
    d.text((x, y), "From: Mario Rossi <mario.rossi@example.com>   ·   Tel. +39 333 123 4567", font=small,
           fill=(90, 96, 104))
    y += 44
    body = [
        "Buongiorno, I was charged twice for order 10293.",
        "Please refund to IBAN IT60 X054 2811 1010 0000 0123 456",
        "or to the card 5555 5555 5555 4444 used for the payment.",
        "My codice fiscale is RSSMRA85T10A562S, P.IVA IT01234567897.",
    ]
    for line in body:
        d.text((x, y), line, font=ui, fill=(30, 34, 38))
        y += 34
    y += 20
    d.rounded_rectangle([x - 12, y - 10, w - 40, y + 96], radius=8, fill=(246, 248, 250), outline=(220, 224, 228))
    d.text((x, y), "Internal note (do not share):", font=small, fill=(150, 60, 60))
    d.text((x, y + 28), "password: Tr0ub4dor&3", font=mono, fill=(30, 34, 38))
    d.text((x, y + 56), "deploy token ghp_8fK2xQmZ7vLw3NcR9tYb1HsJd4Ue6PaGq0Vz", font=mono, fill=(30, 34, 38))

    OUT.parent.mkdir(exist_ok=True)
    img.save(OUT)
    print(f"wrote {OUT}")


if __name__ == "__main__":
    main()
