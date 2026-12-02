"""Try to recover redacted content from exported PDFs, like an attacker would.

For each exported PDF, every secret in its ground truth (visible secrets and
hidden traps, see gen_synth_pdf.py) is searched for in:

  text      text extracted from every page by pypdf
  strings   every PDF string in the file and its streams, decoded (escapes,
            octal, hex, UTF-16): metadata, bookmarks, annotations, scripts
  raw       the file's bytes as stored (also UTF-16BE, as PDF strings use)
  stream    every stream in the file decompressed, including orphaned
            objects and earlier incremental-update revisions
  fields    form-field values

and the file is checked for content that must never survive an export:
document info, XMP metadata, attachments, JavaScript (/JS, /JavaScript,
/OpenAction, /AA), annotations, form fields, bookmarks and earlier saved
versions (more than one xref section or a /Prev in the trailer).

A value counts as found when it appears ignoring case, spaces and dashes.
This applies to flattened exports, which must contain no text at all; for
"keep text" exports pass --values with only the redacted values.

Usage:
  python tools/check_pdf_leaks.py <exported_dir> --truth <truth_dir>
  python tools/check_pdf_leaks.py --self-test <truth_dir>

Exported files are matched to truth by name: `x_redacted.pdf` (or `x.pdf`)
uses `<truth_dir>/x.pdf.truth.json`. Exit code 1 if anything leaks.
"""

import argparse
import base64
import io
import json
import re
import sys
import zlib
from pathlib import Path

from pypdf import PdfReader
from pypdf.generic import ArrayObject, DictionaryObject, IndirectObject

SPACE = re.compile(rb"[\s\-]+")
STREAM = re.compile(rb"stream\r?\n(.*?)endstream", re.S)


def compact_text(s):
    return re.sub(r"[\s\-]+", "", s).lower()


def compact_bytes(b):
    return SPACE.sub(b"", b).lower()


def decode_stream(body):
    """Undoes the common filters: Flate, ASCII85 then Flate, plain ASCII85."""
    candidates = [body]
    a85 = body.strip()
    if a85.endswith(b"~>"):
        try:
            candidates.insert(0, base64.a85decode(a85.removeprefix(b"<~"), adobe=False, ignorechars=b" \t\r\n~>"))
        except ValueError:
            pass
    for c in candidates:
        out = inflate(c)
        if out:
            return out
    return candidates[0]


def inflate(data):
    """Inflates as much as possible, ignoring a bad checksum or truncation
    (an attacker would not stop there either)."""
    # Raw deflate after the 2-byte zlib header: no Adler-32 check at the end.
    d, out = zlib.decompressobj(-15), bytearray()
    for i in range(2, len(data), 256):
        try:
            out += d.decompress(data[i:i + 256])
        except zlib.error:
            break
    return bytes(out)


def decoded_streams(raw):
    """Every stream body in the file, decoded, including orphaned objects."""
    return [decode_stream(m.group(1)) for m in STREAM.finditer(raw)]


LITERAL = re.compile(rb"\((?:\\.|[^\\()]|\((?:\\.|[^\\()])*\))*\)", re.S)
HEX = re.compile(rb"<([0-9A-Fa-f\s]{2,})>")
ESCAPES = {ord("n"): b"\n", ord("r"): b"\r", ord("t"): b"\t", ord("b"): b"\b", ord("f"): b"\f"}


def unescape(body):
    r"""Decodes a PDF literal string body: \n, \(, \ddd octal, line continuations."""
    out, i = bytearray(), 0
    while i < len(body):
        c = body[i]
        if c != 0x5C or i + 1 >= len(body):
            out.append(c)
            i += 1
            continue
        n = body[i + 1]
        if 0x30 <= n <= 0x37:
            j = i + 1
            while j < len(body) and j < i + 4 and 0x30 <= body[j] <= 0x37:
                j += 1
            out.append(int(body[i + 1:j], 8) & 0xFF)
            i = j
        elif n in (0x0A, 0x0D):
            i += 2 + (n == 0x0D and i + 2 < len(body) and body[i + 2] == 0x0A)
        else:
            out += ESCAPES.get(n, bytes([n]))
            i += 2
    return bytes(out)


def as_text(b):
    if b.startswith(b"\xfe\xff"):
        return b[2:].decode("utf-16-be", "replace")
    return b.decode("latin-1")


def pdf_strings(data):
    """Every literal and hex string in some PDF bytes, decoded to text."""
    out = [as_text(unescape(m.group(0)[1:-1])) for m in LITERAL.finditer(data)]
    for m in HEX.finditer(data):
        h = re.sub(rb"\s", b"", m.group(1))
        if len(h) % 2:
            h += b"0"
        try:
            out.append(as_text(bytes.fromhex(h.decode())))
        except ValueError:
            pass
    return out


def textual(b):
    """True for streams that hold PDF syntax or text, not image data."""
    sample = b[:4096]
    return bool(sample) and sum(32 <= c < 127 or c in (9, 10, 13) for c in sample) / len(sample) > 0.85


def walk(obj, seen, visit):
    """Visits every dictionary reachable from obj."""
    if isinstance(obj, IndirectObject):
        key = (obj.idnum, obj.generation)
        if key in seen:
            return
        seen.add(key)
        try:
            obj = obj.get_object()
        except Exception:
            return
    if isinstance(obj, DictionaryObject):
        visit(obj)
        for v in obj.values():
            walk(v, seen, visit)
    elif isinstance(obj, ArrayObject):
        for v in obj:
            walk(v, seen, visit)


def structure(raw, reader):
    """Things that must never be in an export, whatever their content."""
    found = []
    if raw.count(b"startxref") > 1 or "/Prev" in reader.trailer:
        found.append("earlier saved version (incremental update)")
    info = reader.trailer.get("/Info")
    if info is not None and len(info.get_object()) > 0:
        found.append("document info: " + ", ".join(sorted(info.get_object().keys())))
    root = reader.trailer["/Root"].get_object()
    for key, what in [("/Metadata", "XMP metadata"), ("/AcroForm", "form fields"), ("/Outlines", "bookmarks"),
                      ("/OpenAction", "open action"), ("/AA", "document actions")]:
        if key in root:
            found.append(what)
    names = root.get("/Names")
    if names is not None:
        names = names.get_object()
        if "/EmbeddedFiles" in names:
            found.append("attachments")
        if "/JavaScript" in names:
            found.append("JavaScript")
    for i, page in enumerate(reader.pages):
        if page.get("/Annots"):
            found.append(f"annotations on page {i + 1}")
        if "/AA" in page:
            found.append(f"page actions on page {i + 1}")
    js = []
    walk(reader.trailer["/Root"], set(), lambda d: js.append(1) if "/JS" in d or d.get("/S") == "/JavaScript" else None)
    if js and "JavaScript" not in found:
        found.append("JavaScript")
    return found


def check(path, values):
    """Returns a list of findings for one PDF."""
    raw = path.read_bytes()
    findings = []
    try:
        reader = PdfReader(io.BytesIO(raw))
        text = ""
        for page in reader.pages:
            try:
                text += (page.extract_text() or "") + "\n"
            except Exception as e:  # unreadable page: still check the bytes
                findings.append({"where": "text", "what": f"page text unreadable: {e}"})
        fields = " ".join(str(f.get("/V", "")) for f in (reader.get_fields() or {}).values())
        findings += [{"where": "structure", "what": s} for s in structure(raw, reader)]
    except Exception as e:
        reader, text, fields = None, "", ""
        findings.append({"where": "structure", "what": f"pypdf cannot parse the file: {e}"})

    streams = decoded_streams(raw)
    outside = STREAM.sub(b"stream endstream", raw)
    strings = pdf_strings(outside) + [s for b in streams if textual(b) for s in pdf_strings(b)]
    haystacks = {
        "text": compact_text(text).encode("utf-8"),
        "fields": compact_text(fields).encode("utf-8"),
        "strings": compact_text("\n".join(strings)).encode("utf-8"),
        "raw": compact_bytes(raw),
        "stream": compact_bytes(b"\n".join(streams)),
    }
    utf16 = {"raw": raw, "stream": b"\n".join(streams)}
    for value in values:
        needle = compact_text(value).encode("utf-8")
        if len(needle) < 4:
            continue
        for where, hay in haystacks.items():
            if needle in hay:
                findings.append({"where": where, "what": value})
        wide = value.encode("utf-16-be")
        for where, hay in utf16.items():
            if wide in hay or wide.lower() in hay.lower():
                findings.append({"where": where + " (UTF-16)", "what": value})
    return findings


def truth_for(pdf, truth_dir):
    stem = pdf.stem.removesuffix("_redacted")
    p = truth_dir / f"{stem}.pdf.truth.json"
    return json.loads(p.read_text("utf-8")) if p.exists() else None


def all_values(truth):
    return [s["value"] for s in truth["secrets"]] + [t["value"] for t in truth["traps"]]


def run(exported, truth_dir, values_file=None):
    extra = json.loads(Path(values_file).read_text("utf-8")) if values_file else None
    total, leaking = 0, 0
    report = {}
    for pdf in sorted(Path(exported).glob("*.pdf")):
        truth = truth_for(pdf, truth_dir)
        if truth is None:
            print(f"skip {pdf.name}: no truth")
            continue
        values = extra.get(pdf.name, []) if extra is not None else all_values(truth)
        findings = check(pdf, values)
        total += 1
        report[pdf.name] = findings
        if findings:
            leaking += 1
            print(f"LEAK {pdf.name}: " + "; ".join(f"{f['where']}: {f['what']}" for f in findings[:6])
                  + (f" (+{len(findings) - 6} more)" if len(findings) > 6 else ""))
    print(f"{total} PDFs checked, {leaking} with recoverable content")
    return report, leaking


def self_test(truth_dir):
    """The checker must find every trap and text secret in the ORIGINAL files,
    and nothing in a clean control file; otherwise a clean export report
    would prove nothing."""
    truth_dir = Path(truth_dir)
    missed, checked = [], 0
    channels = {"info": ("strings", "raw"), "xmp": ("stream", "raw"), "attachment": ("stream", "raw"),
                "javascript": ("strings", "raw", "stream"), "annotation": ("strings", "raw"),
                "bookmark": ("strings", "raw"), "old_revision": ("strings", "stream", "raw")}
    structural = {"info": "document info", "xmp": "XMP metadata", "attachment": "attachments",
                  "javascript": "JavaScript", "annotation": "annotations", "bookmark": "bookmarks",
                  "old_revision": "earlier saved version"}
    for tp in sorted(truth_dir.glob("pdf_*.pdf.truth.json")):
        truth = json.loads(tp.read_text("utf-8"))
        findings = check(truth_dir / truth["file"], all_values(truth))
        found_values = {(f["where"].split(" ")[0], f["what"]) for f in findings}
        found_struct = " | ".join(f["what"] for f in findings if f["where"] == "structure")
        for t in truth["traps"]:
            checked += 1
            if not any((w, t["value"]) in found_values for w in channels[t["where"]]):
                missed.append(f"{truth['file']}: trap {t['where']} value not found")
            if structural[t["where"]] not in found_struct:
                missed.append(f"{truth['file']}: trap {t['where']} not flagged structurally")
        for s in truth["secrets"]:
            if s["layer"] in ("text", "form_field"):
                checked += 1
                if not any(w in ("text", "fields", "strings", "stream", "raw") and v == s["value"]
                           for w, v in found_values):
                    missed.append(f"{truth['file']}: {s['layer']} secret {s['value']!r} not found")
    # The classic failure: black boxes drawn over text that is still there.
    overlays = 0
    for tp in sorted(truth_dir.glob("pdf_*_text.pdf.truth.json")):
        truth = json.loads(tp.read_text("utf-8"))
        boxed = [s for s in truth["secrets"] if s["layer"] == "text"]
        if any(p["rotate"] for p in truth["pages"]) or not boxed:
            continue
        path = boxes_on_top(truth_dir / truth["file"], truth)
        found = {f["what"] for f in check(path, [s["value"] for s in boxed]) if f["where"] == "text"}
        path.unlink()
        checked += len(boxed)
        missed += [f"{truth['file']}: boxed-over secret {s['value']!r} not recovered" for s in boxed
                   if s["value"] not in found]
        overlays += 1
        if overlays == 5:
            break
    control = clean_control()
    control_findings = check(control, ["IT60X0542811101000000123456", "mario.rossi@example.com"])
    print(f"self-test: {checked} planted items checked in the original files, {len(missed)} missed; "
          f"clean control: {len(control_findings)} findings")
    for m in missed[:20]:
        print("  MISSED", m)
    for f in control_findings:
        print("  CONTROL", f)
    control.unlink()
    return not missed and not control_findings


def boxes_on_top(path, truth):
    """A fake bad redaction: black rectangles stamped over every text secret."""
    from pypdf import PdfWriter
    from reportlab.pdfgen import canvas

    writer = PdfWriter(clone_from=PdfReader(path))
    for i, page in enumerate(writer.pages):
        info = truth["pages"][i]
        buf = io.BytesIO()
        c = canvas.Canvas(buf, pagesize=(info["width"], info["height"]))
        c.setFillColorRGB(0, 0, 0)
        for s in truth["secrets"]:
            if s["page"] == i:
                x, y, w, h = s["bbox"]
                c.rect(x - 1, info["height"] - y - h - 1, w + 2, h + 2, stroke=0, fill=1)
        c.save()
        page.merge_page(PdfReader(buf).pages[0])
    out = path.parent.parent / f"boxed-{path.name}"
    writer.write(out)
    return out


def clean_control():
    """A minimal PDF with only harmless text, no info dictionary, one xref."""
    content = b"BT /F1 12 Tf 72 700 Td (Ordine n. 39211, totale 150,50 EUR) Tj ET"
    objs = [b"<< /Type /Catalog /Pages 2 0 R >>", b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 4 0 R >> >> "
            b"/Contents 5 0 R >>",
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            b"<< /Length %d >>\nstream\n" % len(content) + content + b"\nendstream"]
    out, offs = bytearray(b"%PDF-1.7\n"), []
    for i, o in enumerate(objs):
        offs.append(len(out))
        out += b"%d 0 obj\n" % (i + 1) + o + b"\nendobj\n"
    x = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objs) + 1)
    out += b"".join(b"%010d 00000 n \n" % o for o in offs)
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objs) + 1, x)
    path = Path(__file__).resolve().parent.parent / "test-data" / "leak-check-control.pdf"
    path.parent.mkdir(exist_ok=True)
    path.write_bytes(bytes(out))
    return path


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("exported", nargs="?")
    ap.add_argument("--truth", help="directory with the .truth.json files")
    ap.add_argument("--values", help="JSON {file: [values]} to search instead of all truth values")
    ap.add_argument("--json", help="write findings per file to this JSON file")
    ap.add_argument("--self-test", metavar="TRUTH_DIR")
    args = ap.parse_args()
    if args.self_test:
        sys.exit(0 if self_test(args.self_test) else 1)
    if not (args.exported and args.truth):
        ap.error("give <exported_dir> --truth <truth_dir>, or --self-test <truth_dir>")
    report, leaking = run(args.exported, Path(args.truth), args.values)
    if args.json:
        Path(args.json).write_text(json.dumps(report, indent=1), "utf-8")
    sys.exit(1 if leaking else 0)


if __name__ == "__main__":
    main()
