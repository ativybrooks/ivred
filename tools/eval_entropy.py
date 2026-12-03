"""Measure the random-looking-strings detector (rule "entropy").

Runs `ivred --batch` over:
  - <gen>/secrets   prefix-less fake tokens/keys and unlabelled passwords
                    (tools/gen_synth_entropy.py), for recall;
  - <gen>/normal    generated code, config, log, HTML, lock-file and invoice
                    text with no secrets, for false positives;
  - <synth>         the main synthetic corpus (tools/gen_synth.py): entropy
                    flags not on a planted secret are false positives;
  - each --clean dir (e.g. FUNSD/SROIE scans): every flag is a false
                    positive.

Recall counts only the secrets no specific rule covers (a labelled password
is the password rule's, a ghp_ token the api_keys rule's): those are the
ones this detector exists for.

Writes <out>/entropy_eval.md and prints it.

Usage: python tools/eval_entropy.py [--exe PATH] [--out DIR] [--jobs N]
           [--gen DIR] [--synth DIR] [--clean DIR ...]
Only generated fake data and local datasets are read; nothing is uploaded.
"""

import argparse
import json
import shutil
import subprocess
from collections import Counter, defaultdict
from pathlib import Path

RULE = "entropy"


def run(exe, src, out, jobs):
    if out.exists():
        shutil.rmtree(out)
    cmd = [str(Path(exe).resolve()), "--batch", str(src), str(out)] + (["--jobs", str(jobs)] if jobs else [])
    subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL)
    return json.loads((out / "report.json").read_text("utf-8"))["files"]


def overlaps_range(d, s):
    return "range" in d and "start" in s and d["range"][0] < s["end"] and s["start"] < d["range"][1]


def overlaps_box(d, s):
    if "boxes" not in d or "bbox" not in s:
        return False
    x, y, w, h = s["bbox"]
    return any(b[0] < x + w and x < b[0] + b[2] and b[1] < y + h and y < b[1] + b[3] for b in d["boxes"])


def hits(d, s):
    return overlaps_range(d, s) or overlaps_box(d, s)


def truth_of(src, name):
    p = src / f"{name}.truth.json"
    return json.loads(p.read_text("utf-8"))["secrets"] if p.exists() else []


def false_positives(src, files):
    """Entropy flags that are not on a planted secret: [(file, text or box)]."""
    out = []
    for f in files:
        truth = truth_of(src, f["file"])
        for d in f["detections"]:
            if d["rule"] != RULE or any(hits(d, s) for s in truth):
                continue
            if "range" in d:
                raw = (src / f["file"]).read_bytes()[d["range"][0]:d["range"][1]]
                out.append((f["file"], raw.decode("utf-8", "replace")))
            else:
                out.append((f["file"], f"box {d['boxes'][0]}"))
    return out


def shape(s):
    """A coarse description of a flagged string, for grouping."""
    if s.startswith("box "):
        return "OCR text (box)"
    kinds = []
    if any(c.islower() for c in s):
        kinds.append("lower")
    if any(c.isupper() for c in s):
        kinds.append("upper")
    if any(c.isdigit() for c in s):
        kinds.append("digits")
    if any(not c.isalnum() for c in s):
        kinds.append("symbols " + "".join(sorted({c for c in s if not c.isalnum()})))
    return f"{len(s) // 10 * 10}-{len(s) // 10 * 10 + 9} chars, " + "+".join(kinds)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", default="target/release/ivred.exe", help="a --features harness build")
    ap.add_argument("--out", default="test-data/entropy-eval")
    ap.add_argument("--jobs", type=int, default=2)
    ap.add_argument("--gen", default="test-data/synth-entropy")
    ap.add_argument("--synth", default="test-data/synth")
    ap.add_argument("--clean", nargs="*", default=[])
    args = ap.parse_args()
    out, gen = Path(args.out), Path(args.gen)
    out.mkdir(parents=True, exist_ok=True)
    md = ["# Random-looking strings: recall and false positives", ""]

    # Recall.
    sec_dir = gen / "secrets"
    files = run(args.exe, sec_dir, out / "secrets", args.jobs)
    by_kind = defaultdict(Counter)
    missed = []
    for f in files:
        for s in truth_of(sec_dir, f["file"]):
            near = [d for d in f["detections"] if overlaps_range(d, s)]
            specific = sorted({d["rule"] for d in near if d["rule"] != RULE})
            c = by_kind[s["kind"]]
            c["total"] += 1
            if specific:
                c["specific"] += 1
            elif any(d["rule"] == RULE for d in near):
                c["entropy"] += 1
            else:
                c["missed"] += 1
                missed.append((s["kind"], s["value"]))
    md += ["## Recall on secrets no specific rule covers", "",
           "| Kind | Secrets | Caught by a specific rule | Left to this detector | Flagged by it | Recall |",
           "|---|---:|---:|---:|---:|---:|"]
    tot = Counter()
    for kind, c in sorted(by_kind.items()):
        left = c["total"] - c["specific"]
        rec = f"{100 * c['entropy'] / left:.1f}%" if left else "-"
        md.append(f"| {kind} | {c['total']} | {c['specific']} | {left} | {c['entropy']} | {rec} |")
        if kind != "password":
            tot.update(c)
    left = tot["total"] - tot["specific"]
    md += [f"| **tokens and keys** | {tot['total']} | {tot['specific']} | {left} | {tot['entropy']} | "
           f"**{100 * tot['entropy'] / max(left, 1):.1f}%** |", ""]
    by_len = Counter(len(v) for k, v in missed if k != "password")
    md += [f"Missed tokens by length: {dict(sorted(by_len.items()))}", ""]

    # False positives.
    md += ["## False positives", "",
           "| Corpus | Documents | Flags | Documents with a flag | Flags per 20 documents |",
           "|---|---:|---:|---:|---:|"]
    corpora = [("generated code/config/logs (normal)", gen / "normal"), ("synthetic corpus", Path(args.synth))]
    corpora += [(f"clean: {c}", Path(c)) for c in args.clean]
    all_fp = []
    sec_fp = false_positives(sec_dir, files)
    for name, src in corpora:
        if not src.exists():
            continue
        res = run(args.exe, src, out / name.split(":")[-1].strip().replace("/", "_").replace(" ", "_"), args.jobs)
        fp = false_positives(src, res)
        all_fp += [(name, f, t) for f, t in fp]
        n = len(res)
        md.append(f"| {name} | {n} | {len(fp)} | {len({f for f, _ in fp})} | {20 * len(fp) / max(n, 1):.2f} |")
    md.append(f"| (stray flags in the secrets documents) | {len(files)} | {len(sec_fp)} | "
              f"{len({f for f, _ in sec_fp})} | {20 * len(sec_fp) / max(len(files), 1):.2f} |")
    all_fp += [("secrets documents", f, t) for f, t in sec_fp]
    md += ["", "## Top false positives", ""]
    if not all_fp:
        md.append("None.")
    shapes = Counter(shape(t) for _, _, t in all_fp)
    for s, n in shapes.most_common(10):
        md.append(f"- {n} x {s}")
    md += [""] + [f"- `{t}` ({name}, {f})" for name, f, t in all_fp[:30]]
    text = "\n".join(md) + "\n"
    (out / "entropy_eval.md").write_text(text, "utf-8")
    print(text)


if __name__ == "__main__":
    main()
