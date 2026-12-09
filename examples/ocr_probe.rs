//! OCR experiment for lines Windows OCR skips (runs of one digit). For each
//! image: the production multi-pass OCR, then every "unread" area re-read
//! with each candidate preprocessing. Prints TSV for tools/eval_digit_runs.py:
//!
//!   file  base    x y w h  text      (one row per word of the normal OCR)
//!   file  unread  x y w h            (areas no pass read)
//!   file  <strategy>  x y w h  text  (the unread area and what it read as)
//!
//!   cargo run --release --example ocr_probe -- test-data/digit-runs > probe.tsv

use image::{ImageBuffer, Rgba as Px, imageops};
use ivred::ocr::Passes;
use ivred::platform::ocr_with as ocr;
use ivred::raster::{PixelRect, Rgba, decode_image};
use std::time::Instant;
use zeroize::Zeroizing;

type Buf = ImageBuffer<Px<u8>, Vec<u8>>;
type Strategy<'a> = Box<dyn Fn() -> String + 'a>;

fn to_buf(img: &Rgba) -> Buf {
    Buf::from_raw(img.width, img.height, img.pixels.to_vec()).unwrap()
}

fn from_buf(b: Buf) -> Rgba {
    Rgba { width: b.width(), height: b.height(), pixels: Zeroizing::new(b.into_raw()) }
}

/// The area plus a white margin of half its height on each side.
fn crop(img: &Buf, r: &PixelRect) -> Buf {
    let m = r.h * 0.5;
    let (x0, y0) = ((r.x - m).max(0.0) as u32, (r.y - m).max(0.0) as u32);
    let (x1, y1) = (((r.right() + m) as u32).min(img.width()), ((r.bottom() + m) as u32).min(img.height()));
    let inner = imageops::crop_imm(img, x0, y0, x1 - x0, y1 - y0).to_image();
    let pad = (r.h * 0.5) as u32;
    let mut out = Buf::from_pixel(inner.width() + 2 * pad, inner.height() + 2 * pad, Px([255, 255, 255, 255]));
    imageops::overlay(&mut out, &inner, i64::from(pad), i64::from(pad));
    out
}

fn scale(b: &Buf, sx: f32, sy: f32) -> Buf {
    let w = ((b.width() as f32 * sx) as u32).max(1);
    let h = ((b.height() as f32 * sy) as u32).max(1);
    imageops::resize(b, w, h, imageops::FilterType::CatmullRom)
}

/// Grayscale, contrast-stretched (the app's own preprocessing), then black/white at mid gray.
fn binarize(b: &Buf) -> Buf {
    let mut img = from_buf(b.clone());
    img.preprocess_for_ocr();
    let mut out = to_buf(&img);
    for p in out.pixels_mut() {
        let v = if p[0] < 140 { 0 } else { 255 };
        *p = Px([v, v, v, 255]);
    }
    out
}

/// Pieces of the line split at blank columns at least `gap` px wide.
fn split_words(b: &Buf, gap: u32) -> Vec<Buf> {
    let dark: Vec<bool> = (0..b.width())
        .map(|x| {
            (0..b.height()).any(|y| {
                let p = b.get_pixel(x, y);
                (u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])) / 3 < 160
            })
        })
        .collect();
    let mut pieces = Vec::new();
    let (mut start, mut blank) = (None, 0);
    for (x, &d) in dark.iter().enumerate().chain(std::iter::once((dark.len(), &false))) {
        if d {
            start.get_or_insert(x);
            blank = 0;
        } else if let Some(s) = start {
            blank += 1;
            if blank >= gap || x == dark.len() {
                let e = x + 1 - blank as usize;
                let pad = 8;
                let piece = imageops::crop_imm(b, s as u32, 0, (e - s) as u32, b.height()).to_image();
                let mut out = Buf::from_pixel(piece.width() + 2 * pad, piece.height(), Px([255, 255, 255, 255]));
                imageops::overlay(&mut out, &piece, i64::from(pad), 0);
                pieces.push(out);
                start = None;
            }
        }
    }
    pieces
}

/// Pieces side by side, `gap` px apart, vertically centred.
fn hcat(pieces: &[Buf], gap: u32) -> Buf {
    let w: u32 = pieces.iter().map(|p| p.width() + gap).sum::<u32>() + gap;
    let h = pieces.iter().map(|p| p.height()).max().unwrap_or(1) + 2 * gap;
    let mut out = Buf::from_pixel(w.max(1), h, Px([255, 255, 255, 255]));
    let mut x = gap;
    for p in pieces {
        imageops::overlay(&mut out, p, i64::from(x), i64::from((h - p.height()) / 2));
        x += p.width() + gap;
    }
    out
}

/// Slants the text (x shifted by `k` x height above the bottom).
fn shear(b: &Buf, k: f32) -> Buf {
    let extra = (b.height() as f32 * k) as u32;
    let mut out = Buf::from_pixel(b.width() + extra, b.height(), Px([255, 255, 255, 255]));
    for (x, y, p) in b.enumerate_pixels() {
        let dx = ((b.height() - y) as f32 * k) as u32;
        out.put_pixel(x + dx, y, *p);
    }
    out
}

/// Thicker strokes: each pixel takes the darkest of its row neighbours.
fn bold(b: &Buf) -> Buf {
    let mut out = b.clone();
    for (x, y, p) in out.enumerate_pixels_mut() {
        let l = b.get_pixel(x.saturating_sub(1), y);
        let r = b.get_pixel((x + 1).min(b.width() - 1), y);
        let c = b.get_pixel(x, y);
        let v = l[0].min(r[0]).min(c[0]);
        *p = Px([v, v, v, 255]);
    }
    out
}

fn read(b: &Buf) -> String {
    match ocr(&from_buf(b.clone()), Passes::One) {
        Ok(p) => p.lines.iter().flatten().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "),
        Err(e) => format!("ERR {e}"),
    }
}

fn main() {
    let dir = std::env::args().nth(1).expect("usage: ocr_probe <dir>");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "png" || e == "jpg"))
        .collect();
    files.sort();
    let mut times: Vec<(&str, f64)> = Vec::new();
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let img = decode_image(&std::fs::read(&path).unwrap()).unwrap();
        let t = Instant::now();
        let page = ocr(&img, Passes::Full).expect("OCR language installed");
        times.push(("base", t.elapsed().as_secs_f64()));
        for w in page.lines.iter().flatten() {
            let r = w.rect;
            println!("{name}\tbase\t{} {} {} {}\t{}", r.x, r.y, r.w, r.h, w.text.as_str());
        }
        // Each pass's own reading: detection runs on these too.
        for (i, pass) in page.passes.iter().enumerate() {
            for w in pass.iter().flatten() {
                let r = w.rect;
                println!("{name}\tpass{i}\t{} {} {} {}\t{}", r.x, r.y, r.w, r.h, w.text.as_str());
            }
        }
        let buf = to_buf(&img);
        // A word the normal OCR read (letters only), to put in front of
        // unread pieces as context.
        let ctx_word = page
            .lines
            .iter()
            .flatten()
            .find(|w| w.text.len() >= 4 && w.text.chars().all(char::is_alphabetic))
            .map(|w| w.rect);
        for r in &page.unread {
            println!("{name}\tunread\t{} {} {} {}", r.x, r.y, r.w, r.h);
            let c = crop(&buf, r);
            let gap = (r.h * 0.35).max(3.0) as u32;
            let strategies: Vec<(&str, Strategy)> = vec![
                ("crop", Box::new(|| read(&c))),
                ("up2", Box::new(|| read(&scale(&c, 2.0, 2.0)))),
                ("up3", Box::new(|| read(&scale(&c, 3.0, 3.0)))),
                ("bin2", Box::new(|| read(&binarize(&scale(&c, 2.0, 2.0))))),
                ("wide", Box::new(|| read(&scale(&c, 3.0, 2.0)))),
                ("narrow", Box::new(|| read(&scale(&c, 1.4, 2.0)))),
                (
                    "words",
                    Box::new(|| {
                        split_words(&scale(&c, 2.0, 2.0), gap * 2).iter().map(read).collect::<Vec<_>>().join(" ")
                    }),
                ),
                (
                    "spaced",
                    Box::new(|| {
                        let up = scale(&c, 2.0, 2.0);
                        read(&hcat(&split_words(&up, 1), (r.h * 1.2) as u32))
                    }),
                ),
                ("shear", Box::new(|| read(&shear(&scale(&c, 2.0, 2.0), 0.25)))),
                ("bold", Box::new(|| read(&bold(&scale(&c, 2.0, 2.0))))),
                (
                    "ctx",
                    Box::new(|| {
                        let Some(w) = ctx_word else { return String::new() };
                        let word = crop(&buf, &w);
                        let word = scale(&word, 2.0 * r.h / w.h, 2.0 * r.h / w.h);
                        split_words(&scale(&c, 2.0, 2.0), gap * 2)
                            .iter()
                            .map(|p| {
                                let t = read(&hcat(&[word.clone(), p.clone()], (r.h * 0.8) as u32));
                                // Drop the context word itself.
                                t.split_whitespace().skip(1).collect::<Vec<_>>().join(" ")
                            })
                            .collect::<Vec<_>>()
                            .join(" ")
                    }),
                ),
            ];
            for (s, f) in strategies {
                let t = Instant::now();
                let text = f();
                times.push((s, t.elapsed().as_secs_f64()));
                println!("{name}\t{s}\t{} {} {} {}\t{}", r.x, r.y, r.w, r.h, text.replace(['\t', '\n'], " "));
            }
        }
    }
    let mut by: std::collections::BTreeMap<&str, (f64, usize)> = Default::default();
    for (s, t) in times {
        let e = by.entry(s).or_default();
        e.0 += t;
        e.1 += 1;
    }
    for (s, (t, n)) in by {
        eprintln!("{s}: {n} calls, {:.0} ms each", t * 1000.0 / n as f64);
    }
}
