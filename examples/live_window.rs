//! One Live mode frame of a real window, for checking by hand: captures the
//! first window whose title contains the text, redacts it as Live mode does,
//! prints what OCR read and what was found, and saves the frame.
//!
//!   cargo run --release --example live_window -- Notepad out.png

fn main() {
    let mut args = std::env::args().skip(1);
    let title = args.next().expect("usage: live_window <title part> <out.png>");
    let out = args.next().expect("usage: live_window <title part> <out.png>");
    let (id, name) =
        ivred::platform::list_windows().into_iter().find(|(_, t)| t.contains(&title)).expect("no such window");
    let img = ivred::platform::capture_window(id).expect("captured");
    let t0 = std::time::Instant::now();
    let page = ivred::platform::ocr_with(&img, ivred::ocr::Passes::One).expect("OCR language installed");
    let registry = ivred::detect::Registry::with_default_rules();
    let frame = ivred::live::redact_frame(&img, &page, &registry, &|_| true);
    println!("{name}: {}x{}, {} ms", img.width, img.height, t0.elapsed().as_millis());
    let text = ivred::ocr::OcrText::new(&page.lines);
    println!("{}", text.text.as_str());
    for m in registry.scan(&text.text, ivred::detect::Source::Ocr, |_| true) {
        println!("found {} {:?}", m.rule_id, &text.text[m.range]);
    }
    println!("unread: {:?}", page.unread);
    image::RgbaImage::from_raw(img.width, img.height, frame.image.pixels.to_vec())
        .expect("size")
        .save(out)
        .expect("saved");
}
