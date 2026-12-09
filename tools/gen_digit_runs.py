"""Fake images for the "skipped line" OCR problem: Windows OCR can drop a
whole line made of runs of one digit ("4111 1111 1111 1111"). Each image has
a few ordinary lines and one or two digit-run lines, in varied fonts, sizes,
blur and JPEG quality. All values are made up.

Writes test-data/digit-runs/run_NNN.png and run_NNN.truth.json:
  {"lines": [{"text": ..., "digits": ..., "run": bool, "bbox": [x, y, w, h]}]}

Usage:  python tools/gen_digit_runs.py [count]   (default 120)
"""

import io
import json
import random
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter, ImageFont

sys.path.insert(0, str(Path(__file__).resolve().parent))
from gen_synth import find_fonts  # noqa: E402

OUT = Path(__file__).resolve().parent.parent / "test-data" / "digit-runs"

RUNS = [
    "Card: 4111 1111 1111 1111",
    "Card 5555 5555 5555 4444",
    "2222 2222 2222 2222",
    "Conto 0000 0000 0000",
    "Tel 333 3333333",
    "PIN 1111",
    "Codice 8888-8888-8888",
    "7777777777",
    "4444 4444 4444 4448",
    "Carta: 4000 0000 0000 0002",
    "Ref 9999 9999",
    "IBAN IT00 X000 0000 0000 0000 0000 000",
]
NORMAL = [
    "Nome: Mario Bianchi",
    "Via Roma 12, Milano",
    "Totale 42,50 EUR",
    "Grazie per l'acquisto",
    "Order 7 of 12",
    "Scadenza 12/29",
    "Thank you for your visit",
    "Cassa 3 - Operatore Anna",
]


def render(rng, fonts):
    font_path = rng.choice(fonts)
    size = rng.choice([12, 14, 16, 20, 24, 32])
    font = ImageFont.truetype(font_path, size)
    lines = rng.sample(NORMAL, rng.randint(2, 4))
    runs = rng.sample(RUNS, rng.randint(1, 2))
    for r in runs:
        lines.insert(rng.randint(0, len(lines)), r)
    pad, gap = 20, int(size * rng.uniform(0.5, 1.0))
    width = pad * 2 + max(int(font.getlength(t)) for t in lines) + rng.randint(0, 200)
    height = pad * 2 + len(lines) * (size + gap)
    img = Image.new("RGB", (width, height), "white")
    d = ImageDraw.Draw(img)
    truth, y = [], pad
    for t in lines:
        x = pad + rng.randint(0, 40)
        d.text((x, y), t, font=font, fill=(rng.randint(0, 60),) * 3)
        x0, y0, x1, y1 = d.textbbox((x, y), t, font=font)
        truth.append({"text": t, "digits": "".join(c for c in t if c.isdigit()), "run": t in runs,
                      "bbox": [x0, y0, x1 - x0, y1 - y0]})
        y += size + gap
    cond = {"font": Path(font_path).stem, "size": size}
    if rng.random() < 0.3:
        img = img.filter(ImageFilter.GaussianBlur(rng.uniform(0.4, 0.9)))
        cond["blur"] = True
    if rng.random() < 0.4:
        buf = io.BytesIO()
        img.save(buf, "JPEG", quality=rng.randint(55, 85))
        img = Image.open(io.BytesIO(buf.getvalue())).convert("RGB")
        cond["jpeg"] = True
    return img, {"conditions": cond, "lines": truth}


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 120
    rng = random.Random(2202)
    fonts = find_fonts()
    OUT.mkdir(parents=True, exist_ok=True)
    for i in range(count):
        img, truth = render(rng, fonts)
        img.save(OUT / f"run_{i:03d}.png")
        (OUT / f"run_{i:03d}.truth.json").write_text(json.dumps(truth, indent=1), encoding="utf-8")
    print(f"{count} images -> {OUT}")


if __name__ == "__main__":
    main()
