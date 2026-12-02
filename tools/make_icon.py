"""Build the app icon from its SVG sources.

Sources (hand-written, on a pixel grid):
  assets/icon/icon-256.svg   master, used for 40 px and up
  assets/icon/icon-{16,20,24,32}.svg   hand-tuned small sizes

Writes:
  assets/icon.ico   16, 20, 24, 32, 40, 48, 64, 256 px (embedded in the exe by build.rs)
  assets/icon.png   256 px (README header, fallback window icon)

The SVGs only use <rect> (optional rx) filled with a flat colour or a
vertical <linearGradient>. This script renders exactly that subset and
refuses anything else, so the SVGs stay the single source of truth.

Usage:  python tools/make_icon.py
"""

import io
import struct
import xml.etree.ElementTree as ET
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "assets" / "icon"
NS = "{http://www.w3.org/2000/svg}"
SS = 16  # supersampling factor
ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 256]
HAND_TUNED = [16, 20, 24, 32]


def colour(s):
    s = s.lstrip("#")
    return tuple(int(s[i:i + 2], 16) for i in (0, 2, 4)) + (255,)


def gradients(root):
    grads = {}
    for g in root.iter(NS + "linearGradient"):
        if (g.get("x1", "0"), g.get("x2", "0")) != ("0", "0"):
            raise ValueError("only vertical gradients are supported")
        grads[g.get("id")] = [(float(s.get("offset")), colour(s.get("stop-color"))) for s in g.iter(NS + "stop")]
    return grads


def vertical(w, h, stops):
    img = Image.new("RGBA", (w, h))
    d = ImageDraw.Draw(img)
    (o0, c0), (o1, c1) = stops[0], stops[-1]
    for y in range(h):
        t = min(1.0, max(0.0, (y / max(1, h - 1) - o0) / max(1e-9, o1 - o0)))
        d.line([(0, y), (w, y)], fill=tuple(round(a + (b - a) * t) for a, b in zip(c0, c1)))
    return img


def render(svg_path, size):
    root = ET.parse(svg_path).getroot()
    vb = [float(v) for v in root.get("viewBox").split()]
    if not (vb[0] == vb[1] == 0 and vb[2] == vb[3]):
        raise ValueError(f"{svg_path}: square viewBox from 0 0 expected")
    k = size / vb[2] * SS
    canvas = Image.new("RGBA", (size * SS, size * SS), (0, 0, 0, 0))
    grads = gradients(root)
    for el in root:
        tag = el.tag.replace(NS, "")
        if tag == "defs":
            continue
        if tag != "rect":
            raise ValueError(f"{svg_path}: unsupported element <{tag}>")
        x, y, w, h = (float(el.get(a)) for a in ("x", "y", "width", "height"))
        rx = float(el.get("rx", 0))
        x0, y0, x1, y1 = round(x * k), round(y * k), round((x + w) * k), round((y + h) * k)
        mask = Image.new("L", canvas.size, 0)
        md = ImageDraw.Draw(mask)
        if rx:
            md.rounded_rectangle([x0, y0, x1 - 1, y1 - 1], radius=rx * k, fill=255)
        else:
            md.rectangle([x0, y0, x1 - 1, y1 - 1], fill=255)
        fill = el.get("fill")
        if fill.startswith("url(#"):
            layer = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
            layer.paste(vertical(x1 - x0, y1 - y0, grads[fill[5:-1]]), (x0, y0))
        else:
            layer = Image.new("RGBA", canvas.size, colour(fill))
        layer.putalpha(Image.composite(layer.getchannel("A"), Image.new("L", canvas.size, 0), mask))
        canvas.alpha_composite(layer)
    # Box filter on premultiplied alpha: exact pixel averages, no ringing.
    return canvas.convert("RGBa").resize((size, size), Image.BOX).convert("RGBA")


def write_ico(images, path):
    """PNG-compressed .ico, one entry per size."""
    blobs = []
    for n in sorted(images):
        buf = io.BytesIO()
        images[n].save(buf, "PNG", optimize=True)
        blobs.append((n, buf.getvalue()))
    entries, data = b"", b""
    offset = 6 + 16 * len(blobs)
    for n, b in blobs:
        entries += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(b), offset + len(data))
        data += b
    Path(path).write_bytes(struct.pack("<HHH", 0, 1, len(blobs)) + entries + data)


def main():
    frames = {n: render(SRC / (f"icon-{n}.svg" if n in HAND_TUNED else "icon-256.svg"), n) for n in ICO_SIZES}
    write_ico(frames, ROOT / "assets" / "icon.ico")
    frames[256].save(ROOT / "assets" / "icon.png", optimize=True)
    print(f"wrote assets/icon.ico ({', '.join(map(str, ICO_SIZES))} px) and assets/icon.png")


if __name__ == "__main__":
    main()
