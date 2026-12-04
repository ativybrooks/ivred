"""Compare an IVRed batch report with the ground truth from gen_synth.py.

Usage:  python tools/evaluate.py <in_dir> <out_dir>
  in_dir:  generated files + *.truth.json      (e.g. test-data/synth)
  out_dir: output of `ivred --batch in_dir out_dir` (contains report.json)

For every fake secret:
- redacted: covered by what IVRed burns/redacts by default (checked items).
  Text: every byte of the secret. Images and PDFs: >= 90% of the secret's
  box (PDF truth boxes, in points from the top-left of the unrotated page,
  are mapped onto the page image IVRed reports, rotation included).
- flagged:  touched by any detection, including unchecked low-confidence
  matches and unread-text areas (the user sees it and can tick it).
- missed:   neither. Every missed secret is listed with its file name.

Writes evaluation.md and evaluation.json to out_dir and prints the summary.
"""

import json
import sys
from collections import defaultdict
from pathlib import Path

IMAGE_COVERED = 0.90
FLAG_TOUCH = 0.30


def coverage_ranges(start, end, ranges):
    covered = [False] * (end - start)
    for s, e in ranges:
        for i in range(max(s, start), min(e, end)):
            covered[i - start] = True
    return sum(covered) / max(1, len(covered))


def coverage_boxes(bbox, boxes):
    x, y, w, h = bbox
    x0, y0, x1, y1 = int(x), int(y), int(x + w + 0.999), int(y + h + 0.999)
    if x1 <= x0 or y1 <= y0:
        return 0.0
    boxes = [b for b in boxes if b[0] < x1 and b[0] + b[2] > x0 and b[1] < y1 and b[1] + b[3] > y0]
    if not boxes:
        return 0.0
    # Sampled on a grid of at most ~4000 points (every pixel for small boxes).
    step = max(1, int(((x1 - x0) * (y1 - y0) / 4000) ** 0.5))
    hit = total = 0
    for py in range(y0, y1, step):
        for px in range(x0, x1, step):
            total += 1
            if any(bx <= px < bx + bw and by <= py < by + bh for bx, by, bw, bh in boxes):
                hit += 1
    return hit / total


def pdf_box(truth, secret, dpi):
    """Truth box (points, top-left of the unrotated page) in page-image pixels."""
    page = truth["pages"][secret["page"]]
    w, h, rot = page["width"], page["height"], page["rotate"] % 360
    x, y, bw, bh = secret["bbox"]
    s = dpi / 72.0
    corners = [(x, y), (x + bw, y + bh)]
    if rot == 90:
        corners = [(h - cy, cx) for cx, cy in corners]
    elif rot == 180:
        corners = [(w - cx, h - cy) for cx, cy in corners]
    elif rot == 270:
        corners = [(cy, w - cx) for cx, cy in corners]
    (ax, ay), (bx, by) = corners
    return [min(ax, bx) * s, min(ay, by) * s, abs(bx - ax) * s, abs(by - ay) * s]


def condition_tags(truth, secret=None):
    if truth["kind"] == "pdf":
        tags = ["[all PDFs]", f"pdf:{truth['pdf_type']}"]
        if secret is not None:
            tags.append(f"layer:{secret.get('layer', '?')}")
        if any(p["rotate"] for p in truth["pages"]):
            tags.append("rotated page")
        return tags + truth.get("conditions", [])
    tags = ["[all images]" if truth["kind"] == "image" else "[all text files]"]
    for c in truth.get("conditions", []):
        key = c.split(":")[0]
        if key == "size":
            n = int(c.split(":")[1])
            tags.append("text <=13px" if n <= 13 else "text 14-20px" if n <= 20 else "text >20px")
        elif key == "font":
            tags.append(c)
        else:
            tags.append(key)
    if truth["kind"] == "image" and not any(t in tags for t in ("rotated", "blur", "noise", "downscaled", "jpeg")):
        tags.append("clean")
    return tags


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    in_dir, out_dir = Path(sys.argv[1]), Path(sys.argv[2])
    report = json.loads((out_dir / "report.json").read_text("utf-8"))
    by_file = {f["file"]: f for f in report["files"]}

    stats = defaultdict(lambda: {"total": 0, "redacted": 0, "flagged": 0})
    cond_stats = defaultdict(lambda: {"total": 0, "redacted": 0, "flagged": 0})
    kind_stats = defaultdict(lambda: {"total": 0, "redacted": 0, "flagged": 0})
    missed, partial = [], []
    unmatched = defaultdict(int)
    ms_images = []
    # Password-protected PDFs are out of scope (IVRed refuses them with a
    # message); they are counted apart instead of as misses.
    unsupported = {"files": 0, "secrets": 0}

    for tpath in sorted(in_dir.glob("*.truth.json")):
        truth = json.loads(tpath.read_text("utf-8"))
        rep = by_file.get(truth["file"])
        if rep is not None and rep["error"] and truth.get("pdf_type") == "encrypted":
            unsupported["files"] += 1
            unsupported["secrets"] += len(truth["secrets"])
            continue
        if rep is None or rep["error"]:
            err = "not processed" if rep is None else rep["error"]
            for s in truth["secrets"]:
                stats[s["category"]]["total"] += 1
                missed.append({"file": truth["file"], "category": s["category"], "value": s["value"],
                               "why": err, "conditions": truth.get("conditions", [])})
            continue
        if truth["kind"] == "image":
            ms_images.append(rep["millis"])
        dets = rep["detections"]
        used = [False] * len(dets)
        for s in truth["secrets"]:
            cat = s["category"]
            if truth["kind"] == "text":
                checked = [tuple(d["range"]) for d in dets if d["checked"]]
                red = coverage_ranges(s["start"], s["end"], checked)
                is_red = red >= 1.0
                touches = [i for i, d in enumerate(dets)
                           if coverage_ranges(s["start"], s["end"], [tuple(d["range"])]) >= FLAG_TOUCH]
            else:
                bbox, on_page = s["bbox"], lambda d: True
                if truth["kind"] == "pdf":
                    bbox = pdf_box(truth, s, rep["dpi"])
                    on_page = lambda d: d["page"] == s["page"]  # noqa: E731
                checked = [b for d in dets if d["checked"] and on_page(d) for b in d["boxes"]]
                red = coverage_boxes(bbox, checked)
                is_red = red >= IMAGE_COVERED
                touches = [i for i, d in enumerate(dets)
                           if on_page(d) and coverage_boxes(bbox, d["boxes"]) >= FLAG_TOUCH]
            for i in touches:
                used[i] = True
            is_flag = is_red or bool(touches)
            buckets = [stats[cat]] + [cond_stats[t] for t in condition_tags(truth, s)]
            if cat == "api_keys":
                buckets.append(kind_stats[s.get("kind", "?")])
            for bucket in buckets:
                bucket["total"] += 1
                bucket["redacted"] += is_red
                bucket["flagged"] += is_flag
            entry = {"file": truth["file"], "category": cat, "value": s["value"], "coverage": round(red, 2),
                     "conditions": truth.get("conditions", []),
                     "flagged_as": sorted({f'{dets[i]["rule"]}/{dets[i]["confidence"]}' for i in touches})}
            if not is_flag:
                missed.append({**entry, "why": "not detected"})
            elif not is_red:
                partial.append(entry)
        for i, d in enumerate(dets):
            if not used[i] and d["rule"] != "unread":
                unmatched[d["rule"]] += 1

    def pct(n, d):
        return f"{100 * n / d:.1f}%" if d else "-"

    total = {k: sum(v[k] for v in stats.values()) for k in ("total", "redacted", "flagged")}
    lines = ["# IVRed recall on synthetic data", "",
             f"{total['total']} fake secrets. **Redacted by default: {pct(total['redacted'], total['total'])}**, "
             f"flagged for review (incl. low-confidence / unread areas): {pct(total['flagged'], total['total'])}.", ""]
    if unsupported["files"]:
        lines += [f"Not counted: {unsupported['files']} password-protected PDFs with {unsupported['secrets']} "
                  "secrets (not supported; IVRed refuses them with a message).", ""]
    if ms_images:
        ms_images.sort()
        lines += [f"OCR time per image: median {ms_images[len(ms_images) // 2]} ms, max {ms_images[-1]} ms.", ""]
    lines += ["| Category | Secrets | Redacted by default | Flagged (any) |", "|---|---:|---:|---:|"]
    for cat in sorted(stats):
        v = stats[cat]
        lines.append(f"| {cat} | {v['total']} | {pct(v['redacted'], v['total'])} | {pct(v['flagged'], v['total'])} |")
    lines += ["", "| Token type | Secrets | Redacted by default | Flagged (any) |", "|---|---:|---:|---:|"]
    for k in sorted(kind_stats):
        v = kind_stats[k]
        lines.append(f"| {k} | {v['total']} | {pct(v['redacted'], v['total'])} | {pct(v['flagged'], v['total'])} |")
    lines += ["", "| Condition | Secrets | Redacted by default | Flagged (any) |", "|---|---:|---:|---:|"]
    for c in sorted(cond_stats):
        v = cond_stats[c]
        lines.append(f"| {c} | {v['total']} | {pct(v['redacted'], v['total'])} | {pct(v['flagged'], v['total'])} |")
    lines += ["", f"## Missed ({len(missed)})", ""]
    lines += [f"- `{m['file']}` {m['category']}: `{m['value']}` ({m['why']}; {', '.join(m['conditions'])})"
              for m in missed]
    lines += ["", f"## Flagged but not redacted by default ({len(partial)})", ""]
    lines += [f"- `{p['file']}` {p['category']}: `{p['value']}` (coverage {p['coverage']}, "
              f"flagged as {', '.join(p['flagged_as']) or '-'}; {', '.join(p['conditions'])})" for p in partial]
    lines += ["", "## Detections not matching any secret (possible false positives)", ""]
    lines += [f"- {k}: {v}" for k, v in sorted(unmatched.items())] or ["- none"]

    md = "\n".join(lines) + "\n"
    (out_dir / "evaluation.md").write_text(md, "utf-8")
    (out_dir / "evaluation.json").write_text(json.dumps(
        {"total": total, "per_category": stats, "per_condition": cond_stats, "per_token_type": kind_stats, "missed": missed,
         "not_redacted_by_default": partial, "unmatched_detections": unmatched}, indent=1), "utf-8")
    print(md)


if __name__ == "__main__":
    main()
