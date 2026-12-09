//! Second OCR engine: PaddleOCR PP-OCRv4 (text detection + recognition),
//! run in-process by rten, a pure-Rust model runtime. Fully offline: the
//! models are embedded in the exe (vendor/paddleocr, SHA-256 checked in
//! build.rs).
//!
//! Windows OCR can drop whole lines, typically runs of one digit
//! ("4111 1111 1111 1111"). PaddleOCR finds every text line on the page,
//! and reads them all as a pass of its own: detection runs on its reading
//! too, and its words fill the gaps where no Windows pass read a word. See docs/ocr-engines.md.
//!
//! Pre- and post-processing follow RapidOCR 1.4.4's defaults (the models'
//! source): detection on the image scaled so its short side is at least
//! 736 px (long side at most 2000), DB post-processing (threshold 0.3, box
//! score 0.5, unclip 1.6), recognition at 48 px height, greedy CTC decoding.

use crate::ocr::OcrWord;
use crate::raster::{PixelRect, Rgba};
use rten::Model;
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;
use std::sync::LazyLock;
use zeroize::Zeroizing;

#[cfg(ivred_ocr_models)]
static DET_MODEL: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/vendor/paddleocr/ch_PP-OCRv4_det_infer.onnx"));
#[cfg(ivred_ocr_models)]
static REC_MODEL: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/vendor/paddleocr/ch_PP-OCRv4_rec_infer.onnx"));

const MAX_SIDE: f32 = 2000.0;
const DET_MIN_SIDE: f32 = 736.0;
const DET_THRESH: f32 = 0.3;
const BOX_THRESH: f32 = 0.5;
const UNCLIP: f32 = 1.6;
const REC_HEIGHT: u32 = 48;
const REC_MIN_WIDTH: u32 = 320;
const TEXT_SCORE: f32 = 0.5;

struct Engine {
    det: Model,
    rec: Model,
    /// Index = model class; 0 is the CTC blank.
    chars: Vec<String>,
}

static ENGINE: LazyLock<Option<Engine>> = LazyLock::new(load);

#[cfg(ivred_ocr_models)]
fn load() -> Option<Engine> {
    let det = Model::load_static_slice(DET_MODEL).ok()?;
    let rec = Model::load_static_slice(REC_MODEL).ok()?;
    let dict = onnx_metadata(REC_MODEL, "character")?;
    let mut chars: Vec<String> = std::iter::once(String::new()).chain(dict.lines().map(str::to_string)).collect();
    chars.push(" ".into());
    Some(Engine { det, rec, chars })
}

#[cfg(not(ivred_ocr_models))]
fn load() -> Option<Engine> {
    None
}

/// Whether the second engine is built in.
pub fn available() -> bool {
    ENGINE.is_some()
}

/// One value of an ONNX model's `metadata_props` (ModelProto field 14).
/// The recognition model stores its character list there.
pub fn onnx_metadata(model: &[u8], key: &str) -> Option<String> {
    fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *b.get(*i)?;
            *i += 1;
            v |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    /// (field, payload) for each length-delimited field; other wire types skipped.
    fn fields(b: &[u8]) -> Option<Vec<(u64, &[u8])>> {
        let (mut i, mut out) = (0, Vec::new());
        while i < b.len() {
            let tag = varint(b, &mut i)?;
            match tag & 7 {
                0 => {
                    varint(b, &mut i)?;
                }
                1 => i += 8,
                5 => i += 4,
                2 => {
                    let n = usize::try_from(varint(b, &mut i)?).ok()?;
                    out.push((tag >> 3, b.get(i..i.checked_add(n)?)?));
                    i += n;
                }
                _ => return None,
            }
        }
        Some(out)
    }
    for (field, entry) in fields(model)? {
        if field != 14 {
            continue;
        }
        let kv = fields(entry)?;
        let get = |f: u64| kv.iter().find(|(n, _)| *n == f).map(|(_, v)| *v);
        if get(1)? == key.as_bytes() {
            return String::from_utf8(get(2)?.to_vec()).ok();
        }
    }
    None
}

/// `img` resized to exactly `w` x `h` (Catmull-Rom).
fn resize_exact(img: &Rgba, x: u32, y: u32, cw: u32, ch: u32, w: u32, h: u32) -> Rgba {
    let stride = img.width as usize * 4;
    let mut crop = Zeroizing::new(Vec::with_capacity(cw as usize * ch as usize * 4));
    for row in y..y + ch {
        let start = row as usize * stride + x as usize * 4;
        crop.extend_from_slice(&img.pixels[start..start + cw as usize * 4]);
    }
    let view = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(cw, ch, &crop[..]).expect("crop");
    let out = image::imageops::resize(&view, w, h, image::imageops::FilterType::CatmullRom);
    Rgba { width: w, height: h, pixels: Zeroizing::new(out.into_raw()) }
}

/// [1, 3, h, w] in BGR order, (v / 255 - 0.5) / 0.5, transparent pixels on
/// white; the tensor is `width` wide, padded with zeros on the right.
fn tensor(img: &Rgba, width: u32) -> NdTensor<f32, 4> {
    let (w, h) = (img.width as usize, img.height as usize);
    let mut t = NdTensor::zeros([1, 3, h, width as usize]);
    for (i, p) in img.pixels.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i % w, i / w);
        let a = f32::from(p[3]) / 255.0;
        for (c, &v) in [p[2], p[1], p[0]].iter().enumerate() {
            let v = f32::from(v) * a + 255.0 * (1.0 - a);
            t[[0, c, y, x]] = v / 127.5 - 1.0;
        }
    }
    t
}

fn run(model: &Model, input: NdTensor<f32, 4>) -> Option<rten_tensor::Tensor<f32>> {
    let id = *model.input_ids().first()?;
    let out = *model.output_ids().first()?;
    let mut input = input;
    let result = model.run(vec![(id, input.view().into())], &[out], None);
    // Best effort: don't leave the page's pixels in a freed buffer.
    input.iter_mut().for_each(|v| *v = 0.0);
    result.ok()?.into_iter().next()?.try_into().ok()
}

/// Text lines, as boxes in `img` pixels (unclipped, as cropped for recognition).
fn detect(engine: &Engine, img: &Rgba) -> Vec<PixelRect> {
    let (w0, h0) = (img.width as f32, img.height as f32);
    let (w, h) = det_size(img);
    let small = resize_exact(img, 0, 0, img.width, img.height, w, h);
    let Some(prob) = run(&engine.det, tensor(&small, w)) else { return Vec::new() };
    drop(small);
    let (w, h) = (w as usize, h as usize);
    let p = |x: usize, y: usize| prob.get([0, 0, y, x]).copied().unwrap_or(0.0);

    // Threshold, then a 2x2 dilation.
    let mut on = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            on[y * w + x] = [(0, 0), (1, 0), (0, 1), (1, 1)]
                .iter()
                .any(|&(dx, dy)| x >= dx && y >= dy && p(x - dx, y - dy) > DET_THRESH);
        }
    }
    // Connected components (8-neighbour), each as a bounding box.
    let (sx, sy) = (w0 / w as f32, h0 / h as f32);
    let mut seen = vec![false; w * h];
    let mut lines = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        if !on[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                        let j = ny as usize * w + nx as usize;
                        if on[j] && !seen[j] {
                            seen[j] = true;
                            stack.push(j);
                        }
                    }
                }
            }
        }
        let (bw, bh) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
        if bw.min(bh) < 3.0 {
            continue;
        }
        let mut sum = 0.0;
        for y in y0..=y1 {
            for x in x0..=x1 {
                sum += p(x, y);
            }
        }
        if sum / (bw * bh) < BOX_THRESH {
            continue;
        }
        let d = bw * bh * UNCLIP / (2.0 * (bw + bh));
        if bh + 2.0 * d < 5.0 {
            continue;
        }
        lines.push(PixelRect::new(
            (x0 as f32 - d).max(0.0) * sx,
            (y0 as f32 - d).max(0.0) * sy,
            ((x1 as f32 + 1.0 + d).min(w as f32) - (x0 as f32 - d).max(0.0)) * sx,
            ((y1 as f32 + 1.0 + d).min(h as f32) - (y0 as f32 - d).max(0.0)) * sy,
        ));
    }
    lines
}

/// Reads one line; words with boxes in `img` pixels.
fn recognize(engine: &Engine, img: &Rgba, r: &PixelRect) -> Vec<OcrWord> {
    let (x, y) = (r.x.max(0.0) as u32, r.y.max(0.0) as u32);
    let cw = (r.w as u32).min(img.width.saturating_sub(x));
    let ch = (r.h as u32).min(img.height.saturating_sub(y));
    if cw < 2 || ch < 2 {
        return Vec::new();
    }
    let rw = ((REC_HEIGHT as f32 * cw as f32 / ch as f32).ceil() as u32).max(1);
    let line = resize_exact(img, x, y, cw, ch, rw, REC_HEIGHT);
    let width = rw.max(REC_MIN_WIDTH);
    let Some(out) = run(&engine.rec, tensor(&line, width)) else { return Vec::new() };
    let [_, steps, classes] = out.shape() else { return Vec::new() };
    let (steps, classes) = (*steps, *classes);

    // Greedy CTC: best class per step, repeats collapsed, blanks dropped.
    let mut picked: Vec<(usize, usize, f32)> = Vec::new(); // (step, class, prob)
    let mut prev = 0;
    for t in 0..steps {
        let (mut best, mut bp) = (0, f32::MIN);
        for c in 0..classes {
            let v = out[[0, t, c]];
            if v > bp {
                (best, bp) = (c, v);
            }
        }
        if best != 0 && best != prev && best < engine.chars.len() {
            picked.push((t, best, bp));
        }
        prev = best;
    }
    if picked.is_empty() || picked.iter().map(|p| p.2).sum::<f32>() / (picked.len() as f32) < TEXT_SCORE {
        return Vec::new();
    }
    // Step t covers x = t..t+1 steps of the padded tensor; map to the crop.
    let step = width as f32 / steps as f32 * cw as f32 / rw as f32;
    let mut words = Vec::new();
    let mut cur: Option<(Zeroizing<String>, f32, f32)> = None;
    for &(t, c, _) in &picked {
        let ch_str = &engine.chars[c];
        let cx = x as f32 + (t as f32 + 0.5) * step;
        if ch_str == " " {
            words.extend(cur.take());
            continue;
        }
        let w = cur.get_or_insert_with(|| (Zeroizing::new(String::new()), cx - step, cx));
        w.0.push_str(ch_str);
        w.2 = cx + step;
    }
    words.extend(cur);
    words
        .into_iter()
        .map(|(text, x0, x1)| {
            let x0 = x0.max(r.x);
            let x1 = x1.min(r.right());
            OcrWord { text, rect: PixelRect::new(x0, r.y, (x1 - x0).max(1.0), r.h) }
        })
        .collect()
}

/// Size of the detection image for `img` (short side at least 736, long
/// side at most 2000, multiples of 32).
fn det_size(img: &Rgba) -> (u32, u32) {
    let (w0, h0) = (img.width as f32, img.height as f32);
    let mut s = (MAX_SIDE / w0.max(h0)).min(1.0);
    if w0.min(h0) * s < DET_MIN_SIDE {
        s = DET_MIN_SIDE / w0.min(h0);
    }
    let round32 = |v: f32| ((v / 32.0).round() as u32 * 32).max(32);
    (round32(w0 * s), round32(h0 * s))
}

/// Estimated peak memory of [`read_gaps`] on `img`: the scaled copy, the
/// input tensor, the probability map and the model's own activations
/// (about 32 floats per detection pixel at its widest layer).
pub fn memory_needed(img: &Rgba) -> usize {
    if !available() {
        return 0;
    }
    let (w, h) = det_size(img);
    w as usize * h as usize * (4 + 12 + 4 + 2 + 128)
}

/// Every text line PaddleOCR finds, as read by PaddleOCR. Empty when the
/// engine isn't built in.
pub fn read_page(img: &Rgba) -> Vec<Vec<OcrWord>> {
    let Some(engine) = ENGINE.as_ref() else { return Vec::new() };
    detect(engine, img).iter().map(|l| recognize(engine, img, l)).filter(|w| !w.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onnx_metadata_entry() {
        // ModelProto { metadata_props (14): { key (1): "character", value (2): "a\nb" } }
        let entry = [&[0x0a, 9][..], b"character", &[0x12, 3], b"a\nb"].concat();
        let model = [&[0x72, entry.len() as u8][..], &entry, &[0x08, 7]].concat();
        assert_eq!(onnx_metadata(&model, "character").as_deref(), Some("a\nb"));
        assert_eq!(onnx_metadata(&model, "other"), None);
        assert_eq!(onnx_metadata(&[0x72, 50, 1], "character"), None);
    }

    #[test]
    #[cfg(ivred_ocr_models)]
    fn engine_loads_with_its_dictionary() {
        let e = ENGINE.as_ref().expect("models embedded");
        // blank + 6623 characters + space = the model's 6625 classes.
        assert_eq!(e.chars.len(), 6625);
        assert!(e.chars.iter().any(|c| c == "7"));
    }
}
