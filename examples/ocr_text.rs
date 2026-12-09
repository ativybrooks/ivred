//! Prints the OCR text of an image as detection sees it: the merged reading,
//! then each pass's own, separated by "-----". For checking rules by hand.
//!
//!   cargo run --release --example ocr_text -- receipt.jpg

fn main() {
    let path = std::env::args().nth(1).expect("usage: ocr_text <image>");
    let img = ivred::raster::decode_image(&std::fs::read(path).expect("readable")).expect("image");
    let page = ivred::platform::ocr_with(&img, ivred::ocr::Passes::Full).expect("OCR language installed");
    for (i, lines) in std::iter::once(&page.lines).chain(&page.passes).enumerate() {
        if i > 0 {
            println!("-----");
        }
        println!("{}", ivred::ocr::OcrText::new(lines).text.as_str());
    }
}
