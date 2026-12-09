"""Write the ground-truth text of FUNSD and SROIE as plain .txt files, one
per document, for the fast text-only detector run (examples/corpus_hits.rs).

Line N of <id>.txt is row N of the SROIE box CSV / entity N of the FUNSD
annotation, so a hit can be traced back to its box. Output goes to
test-data/corpus-text/<name>/ (git-ignored, like the datasets).

Usage:  python tools/corpus_text.py
"""

import csv
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent / "test-data"
SROIE_BOX = ROOT / "datasets/sroie/raw/ICDAR-2019-SROIE-master/data/box"
FUNSD = ROOT / "datasets/funsd/raw/dataset"
OUT = ROOT / "corpus-text"


def sroie_lines(path):
    """(box, text) per CSV row; box is x, y, w, h in image pixels."""
    rows = []
    with open(path, encoding="utf-8", errors="replace", newline="") as f:
        for row in csv.reader(f):
            if len(row) < 9:
                continue
            xs, ys = [int(v) for v in row[0:8:2]], [int(v) for v in row[1:8:2]]
            # The text itself may contain commas.
            rows.append(((min(xs), min(ys), max(xs) - min(xs), max(ys) - min(ys)), ",".join(row[8:])))
    return rows


def funsd_lines(path):
    form = json.loads(path.read_text(encoding="utf-8"))["form"]
    return [((e["box"][0], e["box"][1], e["box"][2] - e["box"][0], e["box"][3] - e["box"][1]), e["text"]) for e in form]


def docs():
    """(corpus, doc id, lines). The doc id is the image's stem in datasets/<name>/images."""
    for p in sorted(SROIE_BOX.glob("*.csv")):
        yield "sroie", f"img_{p.stem}", sroie_lines(p)
    for p in sorted(FUNSD.glob("*/annotations/*.json")):
        yield "funsd", f"images_{p.stem}", funsd_lines(p)


def main():
    n = {}
    for corpus, doc, lines in docs():
        d = OUT / corpus
        d.mkdir(parents=True, exist_ok=True)
        (d / f"{doc}.txt").write_text("\n".join(t.replace("\n", " ") for _, t in lines), encoding="utf-8")
        n[corpus] = n.get(corpus, 0) + 1
    print(", ".join(f"{c}: {k} docs" for c, k in n.items()), "->", OUT)


if __name__ == "__main__":
    main()
