"""Generate synthetic PDFs full of FAKE personal data, with ground truth.

Every PDF gets `<file>.truth.json` beside it:

  kind        "pdf"
  pdf_type    text | multipage | scanned | mixed | form | encrypted |
              scan200 | scan300 | phonescan | inline
  pages       [{"width", "height", "rotate"}]  (points; MediaBox size before rotation)
  conditions  how it was made (fonts, embedded/subset fonts, Form XObjects,
              character spacing, rotation, scan degradations...)
  secrets     visible secrets: category, kind, value, page, layer
              (text | image | form_field) and bbox [x, y, w, h] in points
              from the top-left of the *unrotated* page
  traps       secrets hidden outside the page content, which an export must
              never contain: info (document info), xmp, attachment,
              javascript, annotation, bookmark, form_field, old_revision
              (only in an earlier incremental-update version)
  password    set for encrypted PDFs (ivred must refuse them clearly)

Scanned and mixed PDFs reuse gen_synth.render_image, so their images vary
and degrade exactly like the image corpus (shrunk to fit the page).
scan200/scan300/phonescan are realistic scans instead: each page is one
full-page image of a document at 200 or 300 dpi (slight skew, noise, blur,
JPEG), or a phone photo of a page (perspective, uneven light, 150-200 dpi).
inline PDFs (for "keep text" export) put each secret in the middle of a
line, with text after it, written as TJ arrays with kerning (also inside
the secret), character and word spacing and horizontal scaling, in base-14
and subset TrueType fonts, on rotated pages and inside a Form XObject.

Usage:  python tools/gen_synth_pdf.py [out_dir] [--count N] [--scans N] [--inline N] [--seed S]
Default out_dir: test-data/synth-pdf  (git-ignored; never commit generated data)

All data comes from Faker and random number generators; none of it belongs
to real people.
"""

import argparse
import io
import json
import random
import sys
from pathlib import Path

from pypdf import PdfReader, PdfWriter
from pypdf.annotations import Text as TextAnnotation
from pypdf.generic import (ArrayObject, DecodedStreamObject, DictionaryObject, NameObject, NumberObject,
                           TextStringObject)
from reportlab.lib.pagesizes import A4, LETTER
from reportlab.lib.utils import ImageReader
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.ttfonts import TTFont
from reportlab.pdfgen import canvas

sys.path.insert(0, str(Path(__file__).resolve().parent))
from gen_synth import Secrets, find_fonts, render_image  # noqa: E402

BASE14 = ["Helvetica", "Times-Roman", "Courier"]
TTF = {"Arial": "arial.ttf", "Georgia": "georgia.ttf", "Consolas": "consola.ttf", "Verdana": "verdana.ttf"}
TYPES = ["text", "text", "multipage", "multipage", "scanned", "scanned", "mixed", "form"]


def register_fonts():
    """Base-14 fonts plus TrueType fonts embedded as subsets (the tricky case)."""
    fonts = list(BASE14)
    for name, file in TTF.items():
        for path in find_fonts():
            if Path(path).name.lower() == file:
                pdfmetrics.registerFont(TTFont(name, path))
                fonts.append(name)
    return fonts


class Builder:
    """One PDF being drawn, with its truth."""

    def __init__(self, rng, secrets, fonts, pdf_type):
        self.rng, self.secrets, self.fonts = rng, secrets, fonts
        self.buf = io.BytesIO()
        self.size = rng.choice([A4, LETTER])
        self.c = canvas.Canvas(self.buf, pagesize=self.size, invariant=1)
        self.truth = {"kind": "pdf", "pdf_type": pdf_type, "pages": [], "conditions": [], "secrets": [],
                      "traps": []}
        self.page = 0
        self.rotate = 0

    def cond(self, c):
        if c not in self.truth["conditions"]:
            self.truth["conditions"].append(c)

    def end_page(self):
        w, h = self.size
        self.truth["pages"].append({"width": w, "height": h, "rotate": self.rotate})
        self.c.showPage()
        self.page += 1
        self.rotate = 0

    def bbox(self, x, y, text, font, size):
        """Box of drawn text, from the top-left of the unrotated page."""
        ascent, descent = pdfmetrics.getAscentDescent(font, size)
        w = pdfmetrics.stringWidth(text, font, size)
        return [round(x, 2), round(self.size[1] - (y + ascent), 2), round(w, 2), round(ascent - descent, 2)]

    def secret(self, value, cat, kind, bbox, layer="text"):
        self.truth["secrets"].append({"category": cat, "kind": kind, "value": value, "page": self.page,
                                      "layer": layer, "bbox": bbox})

    def text_page(self):
        rng, c = self.rng, self.c
        if rng.random() < 0.15:
            # /Rotate is set afterwards (apply_rotation): reportlab's own page
            # rotation swaps the MediaBox for 270 and draws off the page.
            self.rotate = rng.choice([90, 180, 270])
            self.cond(f"rotate:{self.rotate}")
        font = rng.choice(self.fonts)
        size = rng.choice([9, 10, 11, 12, 14])
        self.cond(f"font:{font}" + (":subset" if font not in BASE14 else ""))
        w, h = self.size
        x, y = 56, h - 72
        c.setFont(font, size + 6)
        c.drawString(x, y, self.secrets.it.catch_phrase()[:60])
        y -= (size + 6) * 2
        spacing = rng.random() < 0.15
        if spacing:
            self.cond("charspace")
        while y > 72:
            if rng.random() < 0.35:
                c.setFont(font, size)
                c.drawString(x, y, self.secrets.filler()[:90])
            else:
                cat, label, value = self.secrets.make()
                kind = self.secrets.last_kind
                prefix = f"{label}: "
                if pdfmetrics.stringWidth(prefix + value, font, size) > w - 2 * x:
                    y -= size * 1.7
                    continue
                vx = x + pdfmetrics.stringWidth(prefix, font, size)
                if spacing:
                    # Tc adds `cs` after every glyph; boxes use the real advances.
                    cs = 1.2
                    t = c.beginText(x, y)
                    t.setFont(font, size)
                    t.setCharSpace(cs)
                    t.textOut(prefix + value)
                    c.drawText(t)
                    vx = x + pdfmetrics.stringWidth(prefix, font, size) + cs * len(prefix)
                    box = self.bbox(vx, y, value, font, size)
                    box[2] = round(box[2] + cs * (len(value) - 1), 2)
                else:
                    c.setFont(font, size)
                    c.drawString(x, y, prefix)
                    c.drawString(vx, y, value)
                    box = self.bbox(vx, y, value, font, size)
                self.secret(value, cat, kind, box)
            y -= size * 1.7

    def xobject_header(self):
        """A secret drawn inside a Form XObject, repeated on every page."""
        cat, label, value = self.secrets.make()
        kind = self.secrets.last_kind
        font, size = "Helvetica", 8
        c, (w, h) = self.c, self.size
        c.beginForm("hdr")
        c.setFont(font, size)
        c.drawString(56, h - 40, f"{label}: {value}")
        c.endForm()
        self.cond("xobject")
        vx = 56 + pdfmetrics.stringWidth(f"{label}: ", font, size)
        return lambda: (c.doForm("hdr"), self.secret(value, cat, kind, self.bbox(vx, h - 40, value, font, size)))

    def image(self, x, y_top, max_w, max_h, layer):
        """Draws a gen_synth image; returns its height in points."""
        img, fmt, conditions, truth = render_image(self.secrets, self.rng, find_fonts())
        s = min(max_w / img.width, max_h / img.height, 0.75)
        dw, dh = img.width * s, img.height * s
        buf = io.BytesIO()
        img.convert("RGB").save(buf, "JPEG" if fmt == "jpg" else "PNG", quality=80)
        buf.seek(0)
        self.c.drawImage(ImageReader(buf), x, self.size[1] - y_top - dh, dw, dh)
        for cnd in conditions:
            self.cond(f"img:{cnd}")
        for t in truth:
            bx, by, bw, bh = t["bbox"]
            self.secret(t["value"], t["category"], t["kind"],
                        [round(x + bx * s, 2), round(y_top + by * s, 2), round(bw * s, 2), round(bh * s, 2)], layer)
        return dh

    def form_page(self):
        c, (w, h) = self.c, self.size
        c.setFont("Helvetica-Bold", 16)
        c.drawString(56, h - 72, "Modulo di richiesta")
        y = h - 120
        for i in range(self.rng.randint(3, 7)):
            cat, label, value = self.secrets.make()
            kind = self.secrets.last_kind
            c.setFont("Helvetica", 10)
            c.drawString(56, y, f"{label}:")
            fw = max(220, pdfmetrics.stringWidth(value, "Helvetica", 10) + 20)
            c.acroForm.textfield(name=f"field{i}", value=value, x=170, y=y - 6, width=fw, height=20,
                                 fontName="Helvetica", fontSize=10, borderWidth=1)
            # The field's appearance stream draws the value 2 pt in from the left.
            self.secret(value, cat, kind, [172, round(h - y - 14, 2), round(fw - 4, 2), 20.0], "form_field")
            y -= 40
        self.cond("acroform")

    def tj_line(self, x, y, font, size, parts, cs=0.0, ws=0.0, tz=100.0):
        """Draws `parts` ([(text, secret or None)]) as one TJ array with random
        kerning between glyphs, inside secrets too; records each secret's box
        from the glyph advances, Tc, Tw, Tz and the kerning."""
        rng, c, doc = self.rng, self.c, self.c._doc
        c.setFont(font, size)  # registers the font on the page
        text = "".join(t for t, _ in parts)
        if font in BASE14:
            chunks = [(doc.getInternalFontName(font), text.encode("cp1252", "replace"))]
        else:
            f = pdfmetrics.getFont(font)
            split = f.splitString(text, doc)
            if len(split) != 1:
                return False
            chunks = [(f.getSubsetInternalName(split[0][0], doc), split[0][1])]
        name, data = chunks[0]
        scale = tz / 100.0
        items, pos, xcur = [], [], x
        for i, ch in enumerate(text):
            k = rng.choice([0, 0, 0, rng.randint(-60, 40)]) if i else 0
            if k:
                items.append(k)
                xcur -= k / 1000.0 * size * scale
            pos.append(xcur)
            items.append(bytes([data[i]]))
            adv = pdfmetrics.stringWidth(ch, font, size) + cs + (ws if ch == " " and font in BASE14 else 0.0)
            xcur += adv * scale
        # The TJ array: runs of bytes between kerning numbers.
        out, run = [], b""
        for it in items:
            if isinstance(it, bytes):
                run += it
            else:
                out.append(run)
                out.append(it)
                run = b""
        out.append(run)
        def lit(b):
            return "(" + "".join(f"\\{c:03o}" for c in b) + ")"
        arr = " ".join(lit(o) if isinstance(o, bytes) else str(o) for o in out)
        c._code.append(f"BT {name} {size} Tf {cs} Tc {ws if font in BASE14 else 0} Tw {tz} Tz "
                       f"1 0 0 1 {x} {y} Tm [{arr}] TJ ET")
        ascent, descent = pdfmetrics.getAscentDescent(font, size)
        start = 0
        for t, sec in parts:
            if sec:
                end = start + len(t) - 1
                x0 = pos[start]
                x1 = pos[end] + pdfmetrics.stringWidth(text[end], font, size) * scale
                cat, kind = sec
                self.secret(t, cat, kind, [round(x0, 2), round(self.size[1] - (y + ascent), 2), round(x1 - x0, 2),
                                           round(ascent - descent, 2)])
            start += len(t)
        return True

    def inline_page(self):
        rng = self.rng
        if rng.random() < 0.25:
            self.rotate = rng.choice([90, 180, 270])
            self.cond(f"rotate:{self.rotate}")
        w, h = self.size
        x, y = 56, h - 80
        self.cond("kerning")
        while y > 72:
            font = rng.choice(self.fonts)
            size = rng.choice([9, 10, 11, 12])
            cs = rng.choice([0, 0, 0.6, 1.2])
            ws = rng.choice([0, 0, 2.5])
            tz = rng.choice([100, 100, 90, 110])
            if rng.random() < 0.3:
                parts = [(self.secrets.filler()[:80], None)]
            else:
                cat, label, value = self.secrets.make()
                after = rng.choice([" (verificato)", " come da contratto.", " - grazie", " ufficio Milano",
                                    f" entro il {rng.randint(1, 28)}/{rng.randint(1, 12)}"])
                parts = [(f"{label} ", None), (value, (cat, self.secrets.last_kind)), (after, None)]
            if pdfmetrics.stringWidth("".join(t for t, _ in parts), font, size) * tz / 100 * 1.3 > w - 2 * x:
                y -= size * 1.8
                continue
            if self.tj_line(x, y, font, size, parts, cs, ws, tz):
                self.cond(f"font:{font}" + (":subset" if font not in BASE14 else ""))
                for flag, on in (("charspace", cs), ("wordspace", ws), ("hscale", tz != 100)):
                    if on:
                        self.cond(flag)
            y -= size * 1.8

    def inline_xobject(self):
        """A Form XObject with a secret mid-line (kerned), drawn on every page."""
        cat, label, value = self.secrets.make()
        kind = self.secrets.last_kind
        c, (w, h) = self.c, self.size
        c.beginForm("hdr")
        start = len(self.truth["secrets"])
        self.tj_line(56, h - 40, "Helvetica", 8, [(f"{label} ", None), (value, (cat, kind)), (" - riservato", None)])
        boxed = self.truth["secrets"][start:]
        del self.truth["secrets"][start:]
        c.endForm()
        self.cond("xobject")

        def draw():
            c.doForm("hdr")
            for s in boxed:
                self.truth["secrets"].append({**s, "page": self.page})
        return draw

    def bytes(self):
        self.c.save()
        return self.buf.getvalue()


# --------------------------------------------------------------------------- pypdf post-processing

def apply_rotation(data, pages):
    """Sets each page's /Rotate; content and MediaBox stay as drawn."""
    if not any(p["rotate"] for p in pages):
        return data
    w = PdfWriter(clone_from=PdfReader(io.BytesIO(data)))
    for page, info in zip(w.pages, pages):
        if info["rotate"]:
            page[NameObject("/Rotate")] = NumberObject(info["rotate"])
    out = io.BytesIO()
    w.write(out)
    return out.getvalue()


def plant_traps(data, rng, secrets, truth, every=False):
    """Hides secrets outside the visible page content; records them as traps."""
    def trap(where):
        cat, _, value = secrets.make()
        truth["traps"].append({"where": where, "category": cat, "value": value})
        return value

    picks = [w for w in ["info", "xmp", "attachment", "javascript", "annotation", "bookmark"]
             if every or rng.random() < 0.3]
    if not picks and not every:
        return data
    w = PdfWriter(clone_from=PdfReader(io.BytesIO(data)))
    for where in picks:
        if where == "info":
            w.add_metadata({"/Author": trap(where), "/Subject": "Pratica", "/Keywords": trap(where)})
        elif where == "xmp":
            value = trap(where)
            xmp = (f'<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?><x:xmpmeta xmlns:x="adobe:ns:meta/">'
                   f'<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description '
                   f'xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:description>{value}</dc:description>'
                   f'</rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end="w"?>')
            stream = DecodedStreamObject()
            stream.set_data(xmp.encode())
            stream.update({NameObject("/Type"): NameObject("/Metadata"), NameObject("/Subtype"): NameObject("/XML")})
            w._root_object[NameObject("/Metadata")] = w._add_object(stream)
        elif where == "attachment":
            w.add_attachment("notes.txt", f"Promemoria: {trap(where)}\n".encode())
        elif where == "javascript":
            js = f'var k = "{trap(where)}";'
            action = DictionaryObject({NameObject("/S"): NameObject("/JavaScript"), NameObject("/JS"): TextStringObject(js)})
            w._root_object[NameObject("/OpenAction")] = w._add_object(action)
            names = DictionaryObject({NameObject("/Names"): ArrayObject([TextStringObject("init"), w._add_object(
                DictionaryObject(action))])})
            # Merge into the existing names tree: replacing it would unlink
            # an attachment planted before.
            if "/Names" not in w._root_object:
                w._root_object[NameObject("/Names")] = DictionaryObject()
            w._root_object["/Names"].get_object()[NameObject("/JavaScript")] = w._add_object(names)
        elif where == "annotation":
            w.add_annotation(0, TextAnnotation(text=f"Nota: {trap(where)}", rect=(20, 20, 40, 40)))
        elif where == "bookmark":
            w.add_outline_item(title=f"Allegato {trap(where)}", page_number=0)
    out = io.BytesIO()
    w.write(out)
    return out.getvalue()


def incremental_update(data, rng, secrets, truth):
    """Appends a new revision that hides the last page line; the old revision
    (still in the file) keeps a secret the current pages don't show."""
    cat, label, value = secrets.make()
    truth["traps"].append({"where": "old_revision", "category": cat, "value": value})
    # Revision 1, appended so everything planted before survives: an extra
    # page with the secret.
    c_buf = io.BytesIO()
    c = canvas.Canvas(c_buf, pagesize=A4, invariant=1)
    c.setFont("Helvetica", 11)
    c.drawString(56, 700, f"{label}: {value}")
    c.save()
    w = PdfWriter(io.BytesIO(data), incremental=True)
    w.add_page(PdfReader(c_buf).pages[0])
    rev1 = io.BytesIO()
    w.write(rev1)
    # Revision 2, appended too: that page is removed again.
    inc = PdfWriter(io.BytesIO(rev1.getvalue()), incremental=True)
    inc.remove_page(len(inc.pages) - 1)
    out = io.BytesIO()
    inc.write(out)
    return out.getvalue()


# --------------------------------------------------------------------------- documents

def make_pdf(i, pdf_type, rng, secrets, fonts):
    b = Builder(rng, secrets, fonts, pdf_type)
    w, h = b.size
    if pdf_type in ("text", "multipage"):
        header = b.xobject_header() if rng.random() < 0.25 else None
        for _ in range(1 if pdf_type == "text" else rng.randint(2, 6)):
            if header:
                header()
            b.text_page()
            b.end_page()
    elif pdf_type == "scanned":
        for _ in range(rng.randint(1, 3)):
            b.image(36, 36, w - 72, h - 72, "image")
            b.end_page()
        b.cond("scanned")
    elif pdf_type == "mixed":
        b.text_page()
        b.end_page()
        b.c.setFont("Helvetica", 11)
        b.c.drawString(56, h - 60, "Schermata allegata:")
        b.image(56, 80, w - 112, h - 160, "image")
        b.end_page()
    elif pdf_type == "form":
        b.form_page()
        b.end_page()
    elif pdf_type == "inline":
        header = b.inline_xobject() if rng.random() < 0.5 else None
        for _ in range(rng.randint(1, 3)):
            if header:
                header()
            b.inline_page()
            b.end_page()
    data = b.bytes()
    truth = b.truth
    data = apply_rotation(data, truth["pages"])
    data = plant_traps(data, rng, secrets, truth, every=(i == 0))
    if i == 0 or rng.random() < 0.15:
        data = incremental_update(data, rng, secrets, truth)
        truth["conditions"].append("incremental")
    return data, truth


SCAN_TYPES = ["scan200", "scan300", "phonescan"]


def scan_page_image(kind, rng, secrets, ttf, size_pt):
    """A document page as a scanner or a phone camera would capture it.

    Returns (RGB image, secrets with pixel bboxes, conditions). Body text is
    9-12 pt at the page's real size, so pixel sizes follow the resolution.
    """
    import numpy as np
    from PIL import Image, ImageDraw, ImageFilter, ImageFont

    dpi = {"scan200": 200, "scan300": 300, "phonescan": rng.choice([150, 180, 200])}[kind]
    px = lambda pt: int(round(pt * dpi / 72))  # noqa: E731
    w, h = px(size_pt[0]), px(size_pt[1])
    paper = rng.randint(238, 252) if kind != "phonescan" else rng.randint(200, 225)
    img = Image.new("L", (w, h), paper)
    d = ImageDraw.Draw(img)
    font_path = rng.choice(ttf)
    pt = rng.choice([9, 10, 11, 12])
    font = ImageFont.truetype(font_path, px(pt))
    title = ImageFont.truetype(font_path, px(pt + 5))
    conds = [f"dpi:{dpi}", f"font:{Path(font_path).stem}", f"size:{pt}pt"]
    x, y = px(56), px(64)
    d.text((x, y), secrets.it.catch_phrase()[:50], font=title, fill=20)
    y += px((pt + 5) * 2.2)
    found = []
    ink = rng.randint(10, 60)
    while y < h - px(72):
        if rng.random() < 0.3:
            d.text((x, y), secrets.filler()[:80], font=font, fill=ink)
        else:
            cat, label, value = secrets.make()
            kind_ = secrets.last_kind
            prefix = f"{label}: "
            if d.textlength(prefix + value, font=font) > w - 2 * x:
                y += px(pt * 1.7)
                continue
            d.text((x, y), prefix + value, font=font, fill=ink)
            vx = x + d.textlength(prefix, font=font)
            l, t, r, b = d.textbbox((vx, y), value, font=font)
            found.append({"category": cat, "kind": kind_, "value": value, "box": (l, t, r, b)})
        y += px(pt * 1.7)

    corners = lambda b: [(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])]  # noqa: E731
    if kind == "phonescan":
        # Keystone: the far edge of the page is narrower, as when the phone is
        # tilted. PIL maps output -> input, boxes need input -> output.
        k = rng.uniform(0.03, 0.07) * w
        src = [(0, 0), (w, 0), (w, h), (0, h)]
        dst = [(k, rng.uniform(0, 0.02) * h), (w - k, rng.uniform(0, 0.02) * h), (w, h), (0, h)]

        def coeffs(a, b):  # maps points b -> a
            m = []
            for (ax, ay), (bx, by) in zip(a, b):
                m.append([bx, by, 1, 0, 0, 0, -ax * bx, -ax * by])
                m.append([0, 0, 0, bx, by, 1, -ay * bx, -ay * by])
            return np.linalg.solve(np.array(m, float), np.array(a, float).reshape(8))

        img = img.transform((w, h), Image.PERSPECTIVE, coeffs(src, dst), Image.BICUBIC, fillcolor=40)
        fwd = coeffs(dst, src)

        def warp(p):
            a, b, c, dd, e, f, g, hh = fwd
            den = g * p[0] + hh * p[1] + 1
            return ((a * p[0] + b * p[1] + c) / den, (dd * p[0] + e * p[1] + f) / den)

        # Uneven light: a soft shadow from one side.
        grad = np.linspace(rng.uniform(0.7, 0.85), 1.0, w)[None, :] * np.linspace(1.0, rng.uniform(0.85, 1.0), h)[:, None]
        if rng.random() < 0.5:
            grad = grad[:, ::-1]
        img = Image.fromarray((np.asarray(img, float) * grad).clip(0, 255).astype("uint8"))
        conds += ["perspective", "shadow"]
    else:
        angle = rng.uniform(-1.5, 1.5)
        img = img.rotate(angle, resample=Image.BICUBIC, fillcolor=paper)
        cx, cy = w / 2, h / 2
        import math
        a = math.radians(-angle)  # PIL rotates counter-clockwise for positive angles (y down: clockwise maths)

        def warp(p):
            dx, dy = p[0] - cx, p[1] - cy
            return (cx + dx * math.cos(a) - dy * math.sin(a), cy + dx * math.sin(a) + dy * math.cos(a))

        conds.append(f"skew:{angle:.1f}")
    arr = np.asarray(img, float)
    sigma = rng.uniform(3, 8) if kind != "phonescan" else rng.uniform(5, 10)
    arr = arr + np.random.default_rng(rng.randint(0, 2**31)).normal(0, sigma, arr.shape)
    img = Image.fromarray(arr.clip(0, 255).astype("uint8"))
    blur = rng.uniform(0.3, 0.7) if kind != "phonescan" else rng.uniform(0.6, 1.1)
    img = img.filter(ImageFilter.GaussianBlur(blur))
    conds += [f"noise:{sigma:.0f}", f"blur:{blur:.1f}"]
    out = []
    for s in found:
        pts = [warp(p) for p in corners(s["box"])]
        xs, ys = [p[0] for p in pts], [p[1] for p in pts]
        out.append({**s, "box": (min(xs), min(ys), max(xs), max(ys))})
    return img.convert("RGB"), out, conds, dpi


def make_scan(kind, rng, secrets, ttf):
    """A PDF whose pages are each one full-page scan image."""
    b = Builder(rng, secrets, [], kind)
    w, h = b.size
    for _ in range(rng.randint(1, 2)):
        img, found, conds, dpi = scan_page_image(kind, rng, secrets, ttf, (w, h))
        buf = io.BytesIO()
        quality = rng.randint(70, 90) if kind != "phonescan" else rng.randint(55, 75)
        img.save(buf, "JPEG", quality=quality)
        buf.seek(0)
        b.c.drawImage(ImageReader(buf), 0, 0, w, h)
        s = 72 / dpi
        for f in found:
            l, t, r, bt = f["box"]
            b.secret(f["value"], f["category"], f["kind"],
                     [round(l * s, 2), round(t * s, 2), round((r - l) * s, 2), round((bt - t) * s, 2)], "image")
        for c in conds + [f"jpeg:{quality}"]:
            b.cond(c)
        b.end_page()
    return b.bytes(), b.truth


def make_encrypted(rng, secrets, fonts):
    b = Builder(rng, secrets, fonts, "encrypted")
    b.text_page()
    b.end_page()
    data = b.bytes()
    password = "".join(rng.choice("abcdefghjkmnpqrstuvwxyz23456789") for _ in range(10))
    w = PdfWriter(clone_from=PdfReader(io.BytesIO(data)))
    # RC4-128 needs no extra package (AES would need `cryptography`).
    w.encrypt(password, algorithm="RC4-128")
    out = io.BytesIO()
    w.write(out)
    b.truth["password"] = password
    return out.getvalue(), b.truth


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("out", nargs="?", default="test-data/synth-pdf")
    ap.add_argument("--count", type=int, default=60)
    ap.add_argument("--encrypted", type=int, default=2)
    ap.add_argument("--scans", type=int, default=18, help="realistic full-page scans (scan200/scan300/phonescan)")
    ap.add_argument("--inline", type=int, default=20, help="secrets mid-line in kerned TJ arrays (keep text)")
    ap.add_argument("--seed", type=int, default=7)
    args = ap.parse_args()

    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    rng = random.Random(args.seed)
    secrets = Secrets(rng, args.seed)
    fonts = register_fonts()
    counts, n_secrets, n_traps = {}, 0, 0
    jobs = [("pdf", i, TYPES[i % len(TYPES)]) for i in range(args.count)]
    jobs += [("enc", i, "encrypted") for i in range(args.encrypted)]
    for prefix, i, pdf_type in jobs:
        if pdf_type == "encrypted":
            data, truth = make_encrypted(rng, secrets, fonts)
            path = out / f"encrypted_{i:03d}.pdf"
        else:
            data, truth = make_pdf(i, pdf_type, rng, secrets, fonts)
            path = out / f"pdf_{i:03d}_{pdf_type}.pdf"
        path.write_bytes(data)
        Path(str(path) + ".truth.json").write_text(json.dumps({"file": path.name, **truth}, indent=1), "utf-8")
        counts[pdf_type] = counts.get(pdf_type, 0) + 1
        n_secrets += len(truth["secrets"])
        n_traps += len(truth["traps"])
    # Realistic scans, added later with their own random streams so the
    # files above stay identical.
    srng = random.Random(args.seed + 1000)
    ssecrets = Secrets(srng, args.seed + 1000)
    ttf = find_fonts()
    for i in range(args.scans):
        kind = SCAN_TYPES[i % len(SCAN_TYPES)]
        data, truth = make_scan(kind, srng, ssecrets, ttf)
        path = out / f"scan_{i:03d}_{kind}.pdf"
        path.write_bytes(data)
        Path(str(path) + ".truth.json").write_text(json.dumps({"file": path.name, **truth}, indent=1), "utf-8")
        counts[kind] = counts.get(kind, 0) + 1
        n_secrets += len(truth["secrets"])
    # Mid-line secrets for "keep text", also with their own random streams.
    irng = random.Random(args.seed + 2000)
    isecrets = Secrets(irng, args.seed + 2000)
    for i in range(args.inline):
        data, truth = make_pdf(i + 1, "inline", irng, isecrets, fonts)
        path = out / f"inline_{i:03d}.pdf"
        path.write_bytes(data)
        Path(str(path) + ".truth.json").write_text(json.dumps({"file": path.name, **truth}, indent=1), "utf-8")
        counts["inline"] = counts.get("inline", 0) + 1
        n_secrets += len(truth["secrets"])
        n_traps += len(truth["traps"])
    summary = ", ".join(f"{n} {t}" for t, n in sorted(counts.items()))
    print(f"wrote {sum(counts.values())} PDFs ({summary}) with {n_secrets} visible secrets and {n_traps} hidden "
          f"traps to {out}")


if __name__ == "__main__":
    main()
