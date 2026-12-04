"""Recall and false positives of "My info" detection (M6).

Runs a harness build of IVRed once per fake profile from
tools/gen_synth_myinfo.py, with that profile as the user's My info, over the
whole My info corpus, and optionally over other corpora that contain no
My info at all:

  recall           each mention of the profile's own entries (in that
                   profile's documents) must be covered by a ticked My info
                   detection; reported per variant, per file type and for
                   clean vs blurred images
  near misses      a My info detection on a planted near miss (same first
                   name, phone two digits off, ...) is a false positive
  other profiles   any My info detection in another profile's documents is
                   a false positive (the user's details aren't in them)
  --clean DIR      any My info detection in DIR (e.g. test-data/synth) is a
                   false positive; reported per document

Usage:
  python tools/eval_myinfo.py [--corpus test-data/synth-myinfo] [--clean DIR ...]
      [--exe target/agent/release/ivred.exe] [--out test-data/myinfo-eval] [--jobs N]

Writes <out>/myinfo_eval.md and prints it. Build first with
`cargo build --release --features harness`.
"""

import argparse
import json
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from evaluate import coverage_boxes, coverage_ranges, pdf_box  # noqa: E402

COVERED = 0.9


def run(exe, in_dir, out_dir, tsv, jobs):
    extra = ["--jobs", str(jobs)] if jobs else []
    subprocess.run([str(exe), "--batch", str(in_dir), str(out_dir), "--myinfo", str(tsv), *extra],
                   check=True, capture_output=True)
    return {f["file"]: f for f in json.loads((out_dir / "report.json").read_text("utf-8"))["files"]}


def place(truth, rep, item):
    """(coverage(detections), touches(detection)) for one truth item."""
    if truth["kind"] == "text":
        s, e = item["range"]
        return (lambda dets: coverage_ranges(s, e, [tuple(d["range"]) for d in dets]),
                lambda d: coverage_ranges(s, e, [tuple(d["range"])]) > 0)
    bbox, page = item["bbox"], item.get("page", 0)
    if truth["kind"] == "pdf" and isinstance(truth["pages"], list):
        bbox = pdf_box(truth, item, rep["dpi"])
    elif truth["kind"] == "pdf":  # unrotated pages, box in points from the top-left
        bbox = [v * rep["dpi"] / 72.0 for v in bbox]
    return (lambda dets: coverage_boxes(bbox, [b for d in dets if d["page"] == page for b in d["boxes"]]),
            lambda d: d["page"] == page and coverage_boxes(bbox, d["boxes"]) > 0.3)


def blur(truth):
    return "blurred" if any(c.startswith("blur:") for c in truth.get("conditions", [])) else "clean"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--corpus", type=Path, default=Path("test-data/synth-myinfo"))
    ap.add_argument("--clean", type=Path, nargs="*", default=[])
    ap.add_argument("--exe", type=Path, default=Path("target/agent/release/ivred.exe"))
    ap.add_argument("--out", type=Path, default=Path("test-data/myinfo-eval"))
    ap.add_argument("--jobs", type=int, help="files IVRed processes at once (fewer use less memory)")
    args = ap.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)

    profiles = json.loads((args.corpus / "myinfo.json").read_text("utf-8"))
    truths = [json.loads(p.read_text("utf-8")) for p in sorted(args.corpus.glob("*.truth.json"))]
    recall = defaultdict(lambda: [0, 0])  # bucket -> [redacted, total]
    misses, near_fp, other_fp = [], [], []
    other_docs = other_docs_hit = near_total = 0
    clean = defaultdict(lambda: [0, 0, 0])  # dir -> [docs, docs with a hit, hits]

    for prof in profiles:
        n = prof["profile"]
        tsv = args.out / f"profile_{n}.tsv"
        tsv.write_text("".join(f"{e['label']}\t{e['value']}\n" for e in prof["entries"]), "utf-8")
        reports = run(args.exe, args.corpus, args.out / f"profile_{n}", tsv, args.jobs)
        for truth in truths:
            rep = reports[truth["file"]]
            if rep["error"]:
                sys.exit(f"{truth['file']}: {rep['error']}")
            mine = [d for d in rep["detections"] if d["rule"] == "myinfo"]
            if truth["profile"] != n:
                other_docs += 1
                other_docs_hit += bool(mine)
                other_fp += [(truth["file"], n)] * len(mine)
                continue
            checked = [d for d in mine if d["checked"]]
            for s in truth["secrets"]:
                cover, _ = place(truth, rep, s)
                ok = cover(checked) >= COVERED
                keys = ["all", f"variant: {s['variant']}", f"entry: {s['entry']}", f"file: {truth['kind']}"]
                if truth["kind"] == "image":
                    keys.append(f"image: {blur(truth)}")
                for k in keys:
                    recall[k][0] += ok
                    recall[k][1] += 1
                if not ok:
                    misses.append((truth["file"], s["entry"], s["variant"], s["value"], truth["kind"]))
            for neg in truth.get("negatives", []):
                near_total += 1
                _, touches = place(truth, rep, neg)
                if any(touches(d) for d in mine):
                    near_fp.append((truth["file"], neg["why"], neg["value"]))
        for d in args.clean:
            reports = run(args.exe, d, args.out / f"clean_{d.name}_{n}", tsv, args.jobs)
            for rep in reports.values():
                hits = sum(1 for x in rep["detections"] if x["rule"] == "myinfo")
                c = clean[d.name]
                c[0] += 1
                c[1] += bool(hits)
                c[2] += hits

    def pct(a, b):
        return f"{100 * a / b:.1f}%" if b else "-"

    lines = ["# My info detection", "",
             f"{len(profiles)} fake profiles; each run uses one as the user's My info.", "",
             "| Mentions | Count | Redacted by default |", "|---|---:|---:|"]
    lines += [f"| {k} | {v[1]} | {pct(*v)} |" for k, v in sorted(recall.items(), key=lambda kv: (kv[0] != "all", kv[0]))]
    lines += ["", "| False positives | Checked | Flagged |", "|---|---:|---:|",
              f"| near misses in the profile's documents | {near_total} | {len(near_fp)} |",
              f"| other profiles' documents (docs with any hit) | {other_docs} | {other_docs_hit} |"]
    for name, (docs, hit, n) in clean.items():
        lines.append(f"| {name} documents, no My info in them (docs with any hit; hits) | {docs} | {hit}; {n} |")
    lines += ["", f"## Missed ({len(misses)})", ""]
    lines += [f"- `{f}` {e} ({v}, {k}): `{val}`" for f, e, v, val, k in misses]
    lines += ["", f"## Near misses flagged ({len(near_fp)})", ""]
    lines += [f"- `{f}` {why}: `{val}`" for f, why, val in near_fp]
    text = "\n".join(lines) + "\n"
    (args.out / "myinfo_eval.md").write_text(text, "utf-8")
    print(text)


if __name__ == "__main__":
    main()
