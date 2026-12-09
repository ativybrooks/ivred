//! Fast detector run on plain text (no OCR): every .txt in a folder is
//! scanned as OCR text with the default rules, all enabled. Hits go to
//! stdout as TSV (doc, line, start, end, rule, kind, confidence, text);
//! per-rule counts go to stderr. Used to iterate on rules against the
//! ground-truth text of FUNSD and SROIE (tools/corpus_text.py) in seconds;
//! the full OCR batch run stays the final measure.
//!
//!   cargo run --release --example corpus_hits -- test-data/corpus-text/sroie > hits.tsv

use ivred::detect::{Confidence, Registry, Source};
use std::collections::BTreeMap;

fn main() {
    let dir = std::env::args().nth(1).expect("usage: corpus_hits <dir of .txt>");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("readable dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "txt"))
        .collect();
    files.sort();
    let registry = Registry::with_default_rules();
    // rule -> (high, low, docs with a hit)
    let mut counts: BTreeMap<&str, (usize, usize, usize)> = BTreeMap::new();
    for path in &files {
        let text = std::fs::read_to_string(path).expect("utf-8 text");
        let doc = path.file_stem().unwrap().to_string_lossy();
        let line_starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect();
        let mut seen = Vec::new();
        for m in registry.scan(&text, Source::Ocr, |_| true) {
            let line = line_starts.partition_point(|&s| s <= m.range.start) - 1;
            let off = line_starts[line];
            let high = m.confidence == Confidence::High;
            let c = counts.entry(m.rule_id).or_default();
            if high {
                c.0 += 1
            } else {
                c.1 += 1
            }
            if !seen.contains(&m.rule_id) {
                seen.push(m.rule_id);
                c.2 += 1;
            }
            let hit = text[m.range.clone()].replace(['\n', '\t'], " ");
            println!(
                "{doc}\t{line}\t{}\t{}\t{}\t{}\t{}\t{hit}",
                m.range.start - off,
                m.range.end - off,
                m.rule_id,
                m.kind,
                if high { "high" } else { "low" }
            );
        }
    }
    eprintln!("{} docs", files.len());
    eprintln!("{:<16}{:>6}{:>6}{:>6}", "rule", "high", "low", "docs");
    for (rule, (h, l, d)) in counts {
        eprintln!("{rule:<16}{h:>6}{l:>6}{d:>6}");
    }
}
