"""Generate fake "My info" profiles and documents that mention them.

Writes to out_dir (default test-data/synth-myinfo, git-ignored):

  myinfo.json   the fake profiles: [{"profile": n, "entries": [{"label", "value"}]}]
  doc_NNN.txt / .png / .pdf  with `<file>.truth.json` beside each

Each document mentions one profile's entries in realistic variants and also
contains near misses that must NOT be detected. Truth per file:

  profile     which profile the file belongs to
  secrets     category "myinfo", entry label, variant, value as written,
              and its location: byte range (text), pixel bbox (images) or
              page + bbox in points from the top-left (PDFs)
  negatives   near misses (same first name, similar surname, phone with
              two digits changed, ...) with location; flagging one of these
              is a false positive

Variants: exact, upper, lower, title, spacing (extra or missing spaces),
swapped (surname first, optional comma), format (other phone/address
spelling) and ocr (0/O, 1/l, rn/m, 5/S confusions; text files only, since
images get real OCR errors).

Usage:  python tools/gen_synth_myinfo.py [out_dir] [--texts N] [--images N] [--pdfs N] [--seed S]

All data comes from Faker and random number generators; none of it belongs
to real people.
"""

import argparse
import json
import random
import sys
from pathlib import Path

from faker import Faker
from PIL import Image, ImageDraw, ImageFilter, ImageFont
from reportlab.lib.pagesizes import A4
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfgen import canvas

sys.path.insert(0, str(Path(__file__).resolve().parent))
from gen_synth import find_fonts  # noqa: E402

OCR_SWAPS = [("0", "O"), ("O", "0"), ("1", "l"), ("l", "1"), ("m", "rn"), ("5", "S"), ("S", "5"), ("I", "l")]


def profile(fake, rng, n):
    first, last = fake.first_name(), fake.last_name()
    mobile = "3" + "".join(rng.choice("0123456789") for _ in range(9))
    street = f"{fake.street_name()} {rng.randint(1, 180)}"
    user = f"{first.lower()}.{last.lower()}{rng.randint(1, 99)}".replace(" ", "").replace("'", "")
    return {"profile": n, "first": first, "last": last, "mobile": mobile, "street": street,
            "entries": [
                {"label": "Name", "value": f"{first} {last}"},
                {"label": "Address", "value": f"{street}, {fake.postcode()} {fake.city()}"},
                {"label": "Username", "value": user},
                {"label": "Phone", "value": f"+39 {mobile[:3]} {mobile[3:]}"},
                {"label": "Email", "value": f"{user}@example.org"},
                {"label": "Document", "value": "".join(rng.choice("ABCDEFGHJKLMNPRSTUVZ") for _ in range(2))
                 + "".join(rng.choice("0123456789") for _ in range(7))},
            ]}


def variants(p, entry, rng, ocr):
    """(variant, text) pairs for one entry, as people and scanners write it."""
    v = entry["value"]
    out = [("exact", v), (rng.choice(["upper", "lower", "title"]), None)]
    kind = out[1][0]
    out[1] = (kind, {"upper": v.upper(), "lower": v.lower(), "title": v.title()}[kind])
    if entry["label"] == "Name":
        out.append(("swapped", f"{p['last']}{rng.choice([' ', ', '])}{p['first']}"))
        out.append(("spacing", f"{p['first']}  {p['last']}" if rng.random() < 0.5 else f"{p['first']}{p['last']}"))
    elif entry["label"] == "Phone":
        m = p["mobile"]
        out.append(("format", rng.choice([m, f"{m[:3]}-{m[3:6]}-{m[6:]}", f"+39{m}", f"0039 {m}"])))
    elif entry["label"] == "Address":
        out.append(("format", v.replace("Via ", "V. ").replace(", ", " ") if "Via " in v else v.replace(", ", " - ")))
    elif entry["label"] in ("Username", "Document"):
        out.append(("spacing", " ".join(v[i:i + 4] for i in range(0, len(v), 4)) if entry["label"] == "Document"
                    else v.replace(".", " . ")))
    if ocr:
        chars = [(a, b) for a, b in OCR_SWAPS if a in v]
        if chars:
            a, b = rng.choice(chars)
            i = rng.choice([k for k in range(len(v)) if v.startswith(a, k)])
            out.append(("ocr", v[:i] + b + v[i + len(a):]))
    return out


def negatives(p, fake, rng):
    """Near misses that must not be flagged."""
    m = list(p["mobile"])
    for i in rng.sample(range(3, 10), 2):
        m[i] = str((int(m[i]) + rng.randint(1, 8)) % 10)
    m = "".join(m)
    other_last = fake.last_name()
    while other_last == p["last"]:
        other_last = fake.last_name()
    return [
        ("same first name", f"{p['first']} {other_last}"),
        ("similar surname", f"{fake.first_name()} {p['last']}ini"),
        ("phone 2 digits off", f"+39 {m[:3]} {m[3:]}"),
        ("other email", f"{fake.user_name()}@example.org"),
        ("other street number", p["street"].rsplit(" ", 1)[0] + f" {int(p['street'].rsplit(' ', 1)[1]) + 7}"),
    ]


def lines_for(p, fake, rng, ocr):
    """Shuffled lines: (text, [(start, end, record)]) with record secret/negative."""
    items = []
    for e in p["entries"]:
        for variant, text in variants(p, e, rng, ocr):
            items.append(("secret", {"category": "myinfo", "entry": e["label"], "variant": variant, "value": text}))
    for why, text in negatives(p, fake, rng):
        items.append(("negative", {"why": why, "value": text}))
    rng.shuffle(items)
    items = items[:rng.randint(8, len(items))]
    lines = []
    for kind, rec in items:
        before = rng.choice(["", "Cliente: ", "Riferimento: ", "Per conto di ", "Contatto: ", "Note - "])
        after = rng.choice(["", ".", " (verificato)", ", grazie."])
        lines.append((before + rec["value"] + after, len(before), kind, rec))
        if rng.random() < 0.5:
            lines.append((fake.sentence(nb_words=rng.randint(5, 10)), None, None, None))
    return lines


def write_text(path, p, fake, rng):
    out, truth = bytearray(), {"secrets": [], "negatives": []}
    for text, start, kind, rec in lines_for(p, fake, rng, ocr=True):
        if kind:
            s = len(out) + len(text[:start].encode())
            rec = {**rec, "range": [s, s + len(rec["value"].encode())]}
            truth["secrets" if kind == "secret" else "negatives"].append(rec)
        out += (text + "\n").encode()
    path.write_bytes(bytes(out))
    return {"kind": "text", **truth}


def write_image(path, p, fake, rng, fonts):
    font_path = rng.choice(fonts)
    size = rng.choice([14, 16, 18, 22, 26])
    font = ImageFont.truetype(font_path, size)
    lines = lines_for(p, fake, rng, ocr=False)
    lh = int(size * 1.8)
    w = 60 + max(int(ImageDraw.Draw(Image.new("RGB", (1, 1))).textlength(t, font=font)) for t, *_ in lines) + 60
    img = Image.new("RGB", (w, 80 + lh * len(lines)), "white")
    d = ImageDraw.Draw(img)
    truth = {"secrets": [], "negatives": []}
    y = 40
    for text, start, kind, rec in lines:
        d.text((40, y), text, font=font, fill=(25, 25, 25))
        if kind:
            x0 = 40 + d.textlength(text[:start], font=font)
            l, t, r, b = d.textbbox((x0, y), rec["value"], font=font)
            truth["secrets" if kind == "secret" else "negatives"].append({**rec, "bbox": [l, t, r - l, b - t]})
        y += lh
    conditions = [f"font:{Path(font_path).stem}", f"size:{size}"]
    if rng.random() < 0.3:
        r = rng.uniform(0.6, 1.2)
        img = img.filter(ImageFilter.GaussianBlur(r))
        conditions.append(f"blur:{r:.1f}")
    img.save(path)
    return {"kind": "image", "size": list(img.size), "conditions": conditions, **truth}


def write_pdf(path, p, fake, rng):
    font, size = rng.choice(["Helvetica", "Times-Roman", "Courier"]), rng.choice([10, 11, 12])
    c = canvas.Canvas(str(path), pagesize=A4, invariant=1)
    w, h = A4
    ascent, descent = pdfmetrics.getAscentDescent(font, size)
    truth = {"secrets": [], "negatives": []}
    y, page = h - 72, 0
    for text, start, kind, rec in lines_for(p, fake, rng, ocr=False):
        if y < 72:
            c.showPage()
            y, page = h - 72, page + 1
        c.setFont(font, size)
        c.drawString(56, y, text)
        if kind:
            x0 = 56 + pdfmetrics.stringWidth(text[:start], font, size)
            vw = pdfmetrics.stringWidth(rec["value"], font, size)
            truth["secrets" if kind == "secret" else "negatives"].append(
                {**rec, "page": page, "bbox": [round(x0, 2), round(h - y - ascent, 2), round(vw, 2),
                                               round(ascent - descent, 2)]})
        y -= size * 1.8
    c.showPage()
    c.save()
    return {"kind": "pdf", "pages": page + 1, **truth}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("out", nargs="?", default="test-data/synth-myinfo")
    ap.add_argument("--profiles", type=int, default=3)
    ap.add_argument("--texts", type=int, default=30)
    ap.add_argument("--images", type=int, default=30)
    ap.add_argument("--pdfs", type=int, default=12)
    ap.add_argument("--seed", type=int, default=11)
    args = ap.parse_args()

    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    rng = random.Random(args.seed)
    fake = Faker("it_IT")
    fake.seed_instance(args.seed)
    fonts = find_fonts()
    profiles = [profile(fake, rng, n) for n in range(args.profiles)]
    (out / "myinfo.json").write_text(json.dumps([{"profile": p["profile"], "entries": p["entries"]}
                                                 for p in profiles], indent=1), "utf-8")
    n_sec = n_neg = 0
    jobs = [("txt", args.texts), ("png", args.images), ("pdf", args.pdfs)]
    i = 0
    for ext, count in jobs:
        for _ in range(count):
            p = profiles[i % len(profiles)]
            path = out / f"doc_{i:03d}.{ext}"
            truth = {"txt": lambda: write_text(path, p, fake, rng),
                     "png": lambda: write_image(path, p, fake, rng, fonts),
                     "pdf": lambda: write_pdf(path, p, fake, rng)}[ext]()
            Path(str(path) + ".truth.json").write_text(
                json.dumps({"file": path.name, "profile": p["profile"], **truth}, indent=1), "utf-8")
            n_sec += len(truth["secrets"])
            n_neg += len(truth["negatives"])
            i += 1
    print(f"wrote {len(profiles)} fake profiles and {i} documents ({args.texts} text, {args.images} images, "
          f"{args.pdfs} PDFs) with {n_sec} My info mentions and {n_neg} near misses to {out}")


if __name__ == "__main__":
    main()
