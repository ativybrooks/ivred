"""Scores examples/ocr_probe.rs output against tools/gen_digit_runs.py truth.

For each digit-run line: read by the normal OCR (its digits appear in the
words over the line), else flagged as unread, else missed. Then, for lines
not read, which preprocessing strategy read the digits exactly from the
unread area over the line, and which produced wrong digits.

Usage:  python tools/eval_digit_runs.py <truth_dir> <probe.tsv>
"""

import json
import sys
from collections import defaultdict
from pathlib import Path


def overlap(a, b):
    w = min(a[0] + a[2], b[0] + b[2]) - max(a[0], b[0])
    h = min(a[1] + a[3], b[1] + b[3]) - max(a[1], b[1])
    return max(0, w) * max(0, h) / max(1e-6, min(a[2] * a[3], b[2] * b[3]))


def digits(s):
    return "".join(c for c in s if c.isdigit())


def main():
    truth_dir, probe = Path(sys.argv[1]), sys.argv[2]
    rows = defaultdict(list)  # file -> [(kind, box, text)]
    for line in open(probe, encoding="utf-8"):
        parts = line.rstrip("\n").split("\t")
        box = [float(v) for v in parts[2].split()]
        rows[parts[0]].append((parts[1], box, parts[3] if len(parts) > 3 else ""))
    stats = defaultdict(int)
    strat_ok, strat_wrong = defaultdict(int), defaultdict(int)
    normal_missed = 0
    for t in sorted(truth_dir.glob("*.truth.json")):
        name = t.name.replace(".truth.json", ".png")
        for ln in json.loads(t.read_text(encoding="utf-8"))["lines"]:
            on = [(k, b, s) for k, b, s in rows[name] if overlap(b, ln["bbox"]) > 0.3]
            # Read if the merged text or any single pass has the digits:
            # detection runs on each pass's own reading too.
            kinds = {k for k, b, s in on if k == "base" or k.startswith("pass")}
            read = bool(ln["digits"]) and any(
                ln["digits"] in digits(" ".join(s for kk, b, s in on if kk == k)) for k in kinds
            )
            if not ln["run"]:
                normal_missed += bool(ln["digits"]) and not read
                continue
            stats["run lines"] += 1
            if read:
                stats["read by normal OCR"] += 1
                continue
            if any(k == "unread" for k, b, s in on):
                stats["flagged unread"] += 1
            else:
                stats["MISSED (not read, not flagged)"] += 1
            for k in {k for k, b, s in on if k not in ("base", "unread") and not k.startswith("pass")}:
                got = digits(" ".join(s for kk, b, s in on if kk == k))
                if ln["digits"] in got:
                    strat_ok[k] += 1
                elif got:
                    strat_wrong[k] += 1
    for k, v in stats.items():
        print(f"{k}: {v}")
    print(f"ordinary lines with digits not read: {normal_missed}")
    print("\nstrategy on unread areas: recovered exactly / read wrong digits")
    for k in sorted(set(strat_ok) | set(strat_wrong)):
        print(f"  {k:<8} {strat_ok[k]:>4} / {strat_wrong[k]:>4}")


if __name__ == "__main__":
    main()
