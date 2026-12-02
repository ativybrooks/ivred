"""Generate synthetic PDFs full of FAKE personal data, with ground truth.

Every PDF gets `<file>.truth.json` beside it:

  kind        "pdf"
  pdf_type    text | multipage | scanned | mixed | form | encrypted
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
and degrade exactly like the image corpus.

Usage:  python tools/gen_synth_pdf.py [out_dir] [--count N] [--seed S]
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
    data = b.bytes()
    truth = b.truth
    data = apply_rotation(data, truth["pages"])
    data = plant_traps(data, rng, secrets, truth, every=(i == 0))
    if i == 0 or rng.random() < 0.15:
        data = incremental_update(data, rng, secrets, truth)
        truth["conditions"].append("incremental")
    return data, truth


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
    summary = ", ".join(f"{n} {t}" for t, n in sorted(counts.items()))
    print(f"wrote {sum(counts.values())} PDFs ({summary}) with {n_secrets} visible secrets and {n_traps} hidden "
          f"traps to {out}")


if __name__ == "__main__":
    main()
