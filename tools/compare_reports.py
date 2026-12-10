"""Compares two batch runs (report.json of `ivred --batch`): every detection
of the first must still be found by the second (same file, page and rule,
boxes overlapping). For checking that a speed change costs no detection.

    python tools/compare_reports.py <before_dir> <after_dir>

Prints the detections lost and gained per rule, ticked and shown apart, and
the total analysis time of each run.
"""

import json
import sys
from collections import Counter
from pathlib import Path


def load(d):
    r = json.loads((Path(d) / "report.json").read_text(encoding="utf-8"))
    return {f["file"]: f for f in r["files"]}


def overlaps(a, b):
    ax, ay, aw, ah = a
    bx, by, bw, bh = b
    iw = min(ax + aw, bx + bw) - max(ax, bx)
    ih = min(ay + ah, by + bh) - max(ay, by)
    return iw > 0 and ih > 0 and iw * ih >= 0.3 * min(aw * ah, bw * bh)


def same_place(d, o):
    if "range" in d:  # text files: byte ranges
        return "range" in o and d["range"][0] < o["range"][1] and o["range"][0] < d["range"][1]
    return any(overlaps(a, b) for a in d.get("boxes", []) for b in o.get("boxes", []))


def found(d, others):
    return any(o["rule"] == d["rule"] and o["page"] == d["page"] and same_place(d, o) for o in others)


def main():
    before, after = load(sys.argv[1]), load(sys.argv[2])
    lost, gained = Counter(), Counter()
    examples = []
    for name, f in before.items():
        g = after.get(name)
        if g is None:
            print(f"missing in second run: {name}")
            continue
        for d in f["detections"]:
            if not found(d, g["detections"]):
                key = (d["rule"], "ticked" if d["checked"] else "shown")
                lost[key] += 1
                if len(examples) < 20:
                    examples.append(f"{name} p{d['page']} {d['rule']} {(d.get('boxes') or [d.get('range')])[0]}")
        for d in g["detections"]:
            if not found(d, f["detections"]):
                gained[(d["rule"], "ticked" if d["checked"] else "shown")] += 1
    t0 = sum(f["millis"] for f in before.values()) / 1000
    t1 = sum(f["millis"] for f in after.values()) / 1000
    print(f"files: {len(before)}  analysis time: {t0:.0f} s -> {t1:.0f} s")
    print("lost:", dict(lost) or "none")
    print("gained:", dict(gained) or "none")
    for e in examples:
        print("  lost", e)


if __name__ == "__main__":
    main()
