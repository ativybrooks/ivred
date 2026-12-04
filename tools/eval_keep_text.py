"""Go/no-go measurement for the "keep text" PDF export (M8 spike).

Takes the output of `ivred --batch <truth_dir> <out_dir> --keep-text` (a
harness build) and reports, per PDF:

  verifier     ivred's own verification re-scan of the export (text layer,
               decoded streams, OCR of every page): values still readable
  recovery     tools/check_pdf_leaks.py on the export, searching only the
               values ivred redacted (secrets it ticked, by evaluate.py) plus
               every hidden trap: text, strings, raw bytes, every stream
               decompressed, form fields, and forbidden structure
  fidelity     pixels outside the boxes that differ from the original with
               the boxes burned in (content lost, moved or exposed)
  selectable   words of the original's text layer clear of every box that
               are no longer in the export's text
  width leak   boxes with text after them on the line, and how often that
               text is at exactly its original position (which gives away
               the exact width of what was removed): without and with the
               export moving it
  problems     content under a box the export reported it couldn't handle

Usage:
  python tools/eval_keep_text.py <truth_dir> <out_dir> [<truth_dir> <out_dir> ...]

Writes keep_text_eval.md next to the first out_dir and prints it.
"""

import json
import subprocess
import sys
from pathlib import Path

PY = sys.executable
TOOLS = Path(__file__).resolve().parent


def evaluate(truth_dir, out_dir):
    subprocess.run([PY, str(TOOLS / "evaluate.py"), str(truth_dir), str(out_dir)], check=True,
                   stdout=subprocess.DEVNULL)
    return json.loads((out_dir / "evaluation.json").read_text("utf-8"))


def main():
    args = sys.argv[1:]
    if len(args) < 2 or len(args) % 2:
        sys.exit(__doc__)
    rows, fails, totals = [], [], {}
    for truth_dir, out_dir in zip(args[::2], args[1::2]):
        truth_dir, out_dir = Path(truth_dir), Path(out_dir)
        ev = evaluate(truth_dir, out_dir)
        not_redacted = {(m["file"], m["value"]) for m in ev["missed"] + ev["not_redacted_by_default"]}
        report = json.loads((out_dir / "report.json").read_text("utf-8"))
        values = {}
        for f in report["files"]:
            if f["kind"] != "pdf" or f["error"]:
                continue
            truth = json.loads((truth_dir / f"{f['file']}.truth.json").read_text("utf-8"))
            vals = [s["value"] for s in truth["secrets"] if (f["file"], s["value"]) not in not_redacted]
            vals += [t["value"] for t in truth["traps"]]
            values[Path(f["file"]).stem + "_redacted.pdf"] = vals
        vfile = out_dir / "keep_text_values.json"
        vfile.write_text(json.dumps(values), "utf-8")
        leaks_json = out_dir / "keep_text_leaks.json"
        subprocess.run([PY, str(TOOLS / "check_pdf_leaks.py"), str(out_dir), "--truth", str(truth_dir),
                        "--values", str(vfile), "--json", str(leaks_json)], stdout=subprocess.DEVNULL)
        leaks = json.loads(leaks_json.read_text("utf-8")) if leaks_json.exists() else {}
        for f in report["files"]:
            if f["kind"] != "pdf":
                continue
            name = f["file"]
            if f["error"]:
                rows.append((name, "error", f["error"]))
                continue
            kt = f.get("keep_text") or {}
            out_name = Path(name).stem + "_redacted.pdf"
            found = leaks.get(out_name)
            cases = []
            if f["still_readable"]:
                cases.append(f"verifier: {f['still_readable']} ticked value(s) still readable")
            if found is None:
                cases.append("recovery: export missing (blocked or not written)")
            elif found:
                cases.append("recovery: " + "; ".join(f"{x['where']}: {x['what']}" for x in found[:4]))
            for p in kt.get("problems", []):
                cases.append(f"problem on page {p['page'] + 1}: {p['why']}")
            truth = json.loads((truth_dir / f"{name}.truth.json").read_text("utf-8"))
            # The note-annotation trap's icon (about 2600 px at the top of
            # page 1 of files with one) is removed by every export on purpose.
            note = any(t["where"] == "annotation" for t in truth["traps"])
            diff_pages, icon_pages = [], []
            for i, p in enumerate(kt.get("pages", [])):
                if p["diff_far_px"] == 0:
                    continue
                if note and i == 0 and 2400 <= p["diff_far_px"] <= 2900:
                    icon_pages.append(i + 1)
                else:
                    diff_pages.append(i + 1)
            if diff_pages:
                cases.append(f"fidelity: pixels changed away from the boxes on page(s) {diff_pages}")
            if kt.get("missing_words"):
                cases.append(f"selectable: {kt['missing_words']} of {kt['words']} words no longer in the text")
            if kt.get("exact_moved"):
                cases.append(f"width leak: text after {kt['exact_moved']} box(es) at its exact original position")
            totals["icon_pages"] = totals.get("icon_pages", 0) + len(icon_pages)
            for k in ("words", "missing_words", "after_box", "exact_plain", "exact_moved", "by_chance", "diff_px", "diff_far_px",
                      "text_objects_split", "glyphs_redrawn", "glyphs_removed", "glyphs_moved", "images_blanked",
                      "paths_removed", "paths_partly_covered"):
                totals[k] = totals.get(k, 0) + kt.get(k, 0)
            totals["files"] = totals.get("files", 0) + 1
            totals["pages"] = totals.get("pages", 0) + len(kt.get("pages", []))
            totals["diff_pages"] = totals.get("diff_pages", 0) + len(diff_pages)
            totals["values"] = totals.get("values", 0) + len(values.get(out_name, []))
            if cases:
                fails.append((name, ", ".join(truth.get("conditions", [])), cases))
            rows.append((name, "fail" if cases else "pass", f"pages {diff_pages}" if diff_pages else ""))

    t = totals
    passed = sum(1 for r in rows if r[1] == "pass")
    md = ["# Keep text export: go/no-go", "",
          f"{len(rows)} PDFs ({t.get('pages', 0)} pages), {t.get('values', 0)} redacted values and traps searched. "
          f"**{passed} of {len(rows)} pass every check.**", "",
          "| Check | Result |", "|---|---|",
          f"| Verifier + independent recovery | {sum(1 for f in fails if any(c.startswith(('verifier', 'recovery')) for c in f[2]))} PDFs fail |",
          f"| Reported problems (content it can't remove) | {sum(1 for f in fails if any(c.startswith('problem') for c in f[2]))} PDFs |",
          f"| Selectable text | {t.get('missing_words', 0)} of {t.get('words', 0)} words clear of boxes lost |",
          f"| Width leak, text not moved | {t.get('exact_plain', 0)} of {t.get('after_box', 0)} boxes with text after them: exact original position |",
          f"| Width leak, text moved (as exported) | {t.get('exact_moved', 0)} of {t.get('after_box', 0)} "
          f"(another {t.get('by_chance', 0)} were already a fixed gap after the box: moved by under 0.5 px) |",
          f"| Fidelity | {t.get('diff_pages', 0)} pages with pixels changed more than 4 px from any box "
          f"({t.get('diff_far_px', 0)} px; {t.get('icon_pages', 0)} more pages lost only the note-annotation icon, as "
          f"every export does; {t.get('diff_px', 0)} px changed in all, the rest at box edges) |",
          "",
          f"Edits: {t.get('text_objects_split', 0)} text objects rebuilt, {t.get('glyphs_redrawn', 0)} glyphs redrawn, "
          f"{t.get('glyphs_removed', 0)} removed, {t.get('glyphs_moved', 0)} moved; {t.get('images_blanked', 0)} images "
          f"blanked; {t.get('paths_removed', 0)} paths removed, {t.get('paths_partly_covered', 0)} only partly under a box.",
          "", "## Failing PDFs", ""]
    md += [f"- `{n}` ({conds}): " + "; ".join(c) for n, conds, c in fails] or ["None."]
    md += ["", "## Pages with pixels changed more than 4 px from any box", ""]
    md += [f"- `{n}`: {d}" for n, s, d in rows if d and s != "error"] or ["None."]
    text = "\n".join(md) + "\n"
    (Path(args[1]) / "keep_text_eval.md").write_text(text, "utf-8")
    print(text)


if __name__ == "__main__":
    main()
