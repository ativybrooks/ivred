"""Per-rule detection counts on corpora without ground truth (FUNSD, SROIE,
the synthetic sets' false-positive side), plus recall and false hits of the
phone and card rules on SROIE against the hand labels in
tools/labels/sroie_{phones,cards}.tsv.

  python tools/rule_report.py text  <hits.tsv> <n_docs> [--labels]
      hits.tsv from examples/corpus_hits.rs (SROIE ground-truth text)
  python tools/rule_report.py batch <out_dir> [--labels]
      out_dir from `ivred --batch` on test-data/datasets/<name>/images

"ticked" = high confidence (text) / checked by default (batch): the false
positives that matter. "shown" = low confidence, unticked. The bar for a
rule to ship: 0 ticked and at most 1 shown per 100 documents on FUNSD,
SROIE and the manual set.

--labels (SROIE only), for phones and cards: a real value counts as found
when a ticked hit of its rule overlaps it (text: its characters; batch: its
ground-truth line box). A hit that overlaps no real value is a false hit.
"""

import csv
import json
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LABELS = {"phone": ROOT / "tools/labels/sroie_phones.tsv", "card": ROOT / "tools/labels/sroie_cards.tsv"}
SROIE_BOX = ROOT / "test-data/datasets/sroie/raw/ICDAR-2019-SROIE-master/data/box"


def labels(rule):
    spans = defaultdict(list)  # (doc, line) -> [(start, end)]
    for row in LABELS[rule].read_text(encoding="utf-8").splitlines():
        if row and not row.startswith("#"):
            d, i, s, e = row.split("\t")
            spans[(d, int(i))].append((int(s), int(e)))
    return spans


def table(counts, n_docs):
    print(f"{n_docs} docs")
    print(f"{'rule':<16}{'ticked':>8}{'shown':>8}{'docs':>6}{'shown/100':>11}")
    for rule, c in sorted(counts.items()):
        print(f"{rule:<16}{c['ticked']:>8}{c['shown']:>8}{len(c['docs']):>6}{100 * c['shown'] / max(1, n_docs):>11.1f}")


def new_counts():
    return defaultdict(lambda: {"ticked": 0, "shown": 0, "docs": set()})


def score_line(rule, found, total, false_ticked, false_shown, unit=""):
    print(f"{rule}{unit}: {found}/{total} real found ticked ({100 * found / max(1, total):.1f}%), "
          f"{false_ticked} false ticked, {false_shown} false shown")


def text_mode(hits_path, n_docs, scored):
    counts = new_counts()
    hits = []
    with open(hits_path, encoding="utf-8", newline="") as f:
        for doc, line, s, e, rule, _kind, conf, *_ in csv.reader(f, delimiter="\t", quoting=csv.QUOTE_NONE):
            c = counts[rule]
            c["ticked" if conf == "high" else "shown"] += 1
            c["docs"].add(doc)
            hits.append((doc, int(line), int(s), int(e), rule, conf == "high"))
    table(counts, n_docs)
    if scored:
        print()
    for want in scored:
        real = labels(want)
        found, false_ticked, false_shown = set(), 0, 0
        for doc, line, s, e, rule, ticked in hits:
            if rule != want:
                continue
            overlap = [r for r in real.get((doc, line), []) if r[0] < e and s < r[1]]
            if not overlap:
                false_ticked += ticked
                false_shown += not ticked
            elif ticked:
                found.update((doc, line, r) for r in overlap)
        score_line(want, len(found), sum(len(v) for v in real.values()), false_ticked, false_shown)


def gt_boxes(doc):
    """Ground-truth line boxes of an SROIE receipt (x, y, w, h)."""
    p = SROIE_BOX / f"{doc.removeprefix('img_')}.csv"
    out = []
    with open(p, encoding="utf-8", errors="replace", newline="") as f:
        for row in csv.reader(f):
            if len(row) >= 9:
                xs, ys = [int(v) for v in row[0:8:2]], [int(v) for v in row[1:8:2]]
                out.append((min(xs), min(ys), max(xs) - min(xs), max(ys) - min(ys)))
    return out


def overlap_frac(a, b):
    """Share of box b covered by box a."""
    w = min(a[0] + a[2], b[0] + b[2]) - max(a[0], b[0])
    h = min(a[1] + a[3], b[1] + b[3]) - max(a[1], b[1])
    return max(0, w) * max(0, h) / max(1, b[2] * b[3])


def batch_mode(out_dir, scored):
    report = json.loads((Path(out_dir) / "report.json").read_text(encoding="utf-8"))
    files = [f for f in report["files"] if not f["error"]]
    counts = new_counts()
    for f in files:
        for d in f["detections"]:
            if d["rule"] == "unread":
                continue
            c = counts[d["rule"]]
            c["ticked" if d["checked"] else "shown"] += 1
            c["docs"].add(f["file"])
    table(counts, len(files))
    if scored:
        print()
    for want in scored:
        real = labels(want)
        found, total, false_ticked, false_shown = 0, 0, 0, 0
        for f in files:
            doc = Path(f["file"]).stem
            if not (SROIE_BOX / f"{doc.removeprefix('img_')}.csv").exists():
                continue
            boxes = gt_boxes(doc)
            real_lines = {i for (d, i) in real if d == doc}
            total += len(real_lines)
            hit_lines = set()
            for d in f["detections"]:
                if d["rule"] != want:
                    continue
                lines = {
                    i
                    for i, g in enumerate(boxes)
                    for b in d["boxes"]
                    if overlap_frac(b, g) > 0.2 or overlap_frac(g, b) > 0.5
                }
                if lines & real_lines:
                    if d["checked"]:
                        hit_lines |= lines & real_lines
                elif d["checked"]:
                    false_ticked += 1
                else:
                    false_shown += 1
            found += len(hit_lines)
        score_line(want, found, total, false_ticked, false_shown, " (by line)")


def main():
    args = [a for a in sys.argv[1:] if a != "--labels"]
    scored = ["phone", "card"] if "--labels" in sys.argv else []
    if len(args) == 3 and args[0] == "text":
        text_mode(args[1], int(args[2]), scored)
    elif len(args) == 2 and args[0] == "batch":
        batch_mode(args[1], scored)
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
