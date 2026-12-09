"""Write THIRD_PARTY_NOTICES.txt: the licences of everything in ivred.exe.

Walks the dependency graph Cargo resolves for the Windows release build
(default features, normal dependencies only: no dev, build or harness-only
crates) and copies each crate's own licence and notice files from Cargo's
local registry. Identical texts are printed once, with every crate that
uses them. PDFium's licences ship as files in the release zip
(licenses/pdfium/); this file points to them.

Usage:
  python tools/gen_notices.py           # rewrite THIRD_PARTY_NOTICES.txt
  python tools/gen_notices.py --check   # exit 1 if it is out of date (CI)

Reads only local files (`cargo metadata --offline`); nothing is downloaded.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "THIRD_PARTY_NOTICES.txt"
ICON_FONT_LICENCE = ROOT / "assets" / "icon" / "OFL-YujiBoku.txt"
TARGET = "x86_64-pc-windows-msvc"
LICENCE_FILE = re.compile(r"^(licen[cs]e|copying|notice|copyright|unlicense)([-_.].*)?$", re.I)


def metadata():
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--offline", "--filter-platform", TARGET],
        cwd=ROOT, check=True, capture_output=True, text=True, encoding="utf-8").stdout
    return json.loads(out)


def shipped(meta):
    """Packages reachable from IVRed through normal dependencies."""
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = meta["resolve"]["root"]
    seen, todo = set(), [root]
    while todo:
        pid = todo.pop()
        if pid in seen:
            continue
        seen.add(pid)
        for d in nodes[pid]["deps"]:
            if any(k["kind"] is None for k in d["dep_kinds"]):
                todo.append(d["pkg"])
    seen.discard(root)
    pkgs = {p["id"]: p for p in meta["packages"]}
    return sorted((pkgs[i] for i in seen), key=lambda p: (p["name"], p["version"]))


def licence_files(pkg):
    folder = Path(pkg["manifest_path"]).parent
    files = sorted(f for f in folder.iterdir() if f.is_file() and LICENCE_FILE.match(f.name))
    # Bundled fonts and vendored code keep their licences in a subfolder
    # (epaint_default_fonts: fonts/OFL.txt, fonts/UFL.txt, ...).
    for sub in ("fonts", "licenses", "LICENSES"):
        if (folder / sub).is_dir():
            files += sorted(f for f in (folder / sub).iterdir() if f.suffix == ".txt")
    if pkg.get("license_file") and not files and (folder / pkg["license_file"]).is_file():
        files.append(folder / pkg["license_file"])
    return files


def licence_texts(pkg):
    texts = []
    for f in licence_files(pkg):
        t = f.read_text("utf-8", "replace").replace("\r\n", "\n").strip("\n")
        if t:
            texts.append(t)
    return texts


def authors(pkg):
    return ", ".join(re.sub(r"\s*<[^>]*>", "", a) for a in pkg.get("authors") or []) or "its authors"


def render(pkgs):
    lines = [
        "Third-party notices for IVRed",
        "=" * 29,
        "",
        "IVRed is MIT-licensed (see LICENSE.txt). The release contains the",
        "following third-party software.",
        "",
        "PDFium",
        "------",
        "",
        "pdfium.dll is PDFium (https://pdfium.googlesource.com/pdfium/), built by",
        "the pdfium-binaries project (https://github.com/bblanchon/pdfium-binaries),",
        "at the version pinned in src/pdfium_pin.rs. Its licence and the licences",
        "of the libraries compiled into it are in the folder licenses/pdfium/ of",
        "the release zip; the pdfium-binaries licence is",
        "licenses/pdfium-binaries.txt.",
        "",
        "PaddleOCR models (second OCR engine)",
        "------------------------------------",
        "",
        "ivred.exe embeds the PP-OCRv4 text detection and recognition models of",
        "PaddleOCR (https://github.com/PaddlePaddle/PaddleOCR, Copyright (c)",
        "PaddlePaddle Authors), converted to ONNX by RapidOCR",
        "(https://github.com/RapidAI/RapidOCR) and taken unchanged from the",
        "rapidocr-onnxruntime 1.4.4 package. Both are under the Apache License,",
        "Version 2.0; its full text is under \"Licence texts\" below.",
        "",
        "BIP39 English word list",
        "-----------------------",
        "",
        "ivred.exe embeds the English BIP39 word list (to find seed phrases), as",
        "shipped by python-mnemonic (https://github.com/trezor/python-mnemonic):",
        "",
        "The MIT License (MIT)",
        "",
        "Copyright (c) 2013-2016 Pavol Rusnak",
        "",
        "Permission is hereby granted, free of charge, to any person obtaining a copy of",
        "this software and associated documentation files (the \"Software\"), to deal in",
        "the Software without restriction, including without limitation the rights to",
        "use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies",
        "of the Software, and to permit persons to whom the Software is furnished to do",
        "so, subject to the following conditions:",
        "",
        "The above copyright notice and this permission notice shall be included in all",
        "copies or substantial portions of the Software.",
        "",
        "THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR",
        "IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS",
        "FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR",
        "COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER",
        "IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN",
        "CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.",
        "",
        "Yuji Boku (app icon)",
        "--------------------",
        "",
        "The kanji in the app icon is drawn from the glyph outlines of the Yuji",
        "Boku font (https://github.com/Kinutafontfactory/Yuji), under the SIL Open",
        "Font License 1.1:",
        "",
        ICON_FONT_LICENCE.read_text("utf-8").replace("\r\n", "\n").strip("\n"),
        "",
        "Rust crates compiled into ivred.exe",
        "-----------------------------------",
        "",
    ]
    width = max(len(f"{p['name']} {p['version']}") for p in pkgs)
    for p in pkgs:
        lines.append(f"{p['name'] + ' ' + p['version']:<{width}}  {p.get('license') or 'see below'}")
    lines.append("")

    by_text = {}
    missing = []
    for p in pkgs:
        texts = licence_texts(p)
        if not any(LICENCE_FILE.match(Path(f).name) for f in licence_files(p)):
            missing.append(p)
        for t in texts:
            by_text.setdefault(t, []).append(f"{p['name']} {p['version']}")
    lines += ["Licence texts", "-------------", "",
              "Each text below is followed by the crates it comes with.", ""]
    for t, users in sorted(by_text.items(), key=lambda kv: kv[1][0]):
        lines += ["=" * 76, "Used by: " + ", ".join(users), "=" * 76, "", t, ""]
    if missing:
        lines += ["=" * 76,
                  "These crates ship no licence file of their own. They are under the",
                  "licences listed for them above, whose standard texts appear in this",
                  "file, with the copyright of the authors named here:",
                  "=" * 76, ""]
        lines += [f"{p['name']} {p['version']} ({p.get('license')}): copyright {authors(p)}" for p in missing]
        lines.append("")
    return "\n".join(lines)


def main():
    text = render(shipped(metadata()))
    if "--check" in sys.argv[1:]:
        current = OUT.read_text("utf-8").replace("\r\n", "\n") if OUT.exists() else ""
        if current != text:
            sys.exit("THIRD_PARTY_NOTICES.txt is out of date: run python tools/gen_notices.py")
        print("THIRD_PARTY_NOTICES.txt is up to date")
        return
    OUT.write_text(text, "utf-8", newline="\n")
    print(f"wrote {OUT.name}: {text.count(chr(10))} lines")


if __name__ == "__main__":
    main()
