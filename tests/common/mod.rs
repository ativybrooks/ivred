//! Helpers shared by integration tests.

use ivred::export::{self, Format};
use ivred::raster::{self, PixelRect, Rgba};
use zeroize::Zeroizing;

/// Redacts a made-up 40x20 white image end to end (burn, PNG encode,
/// decode) and checks the box is black: proves image redaction works.
pub fn image_redaction_still_works() {
    let img = Rgba { width: 40, height: 20, pixels: Zeroizing::new(vec![255; 40 * 20 * 4]) };
    let burned = export::burn_boxes(&img, &[PixelRect::new(5.0, 5.0, 10.0, 5.0)], 0.0);
    let png = export::encode_image(&burned, Format::Png).expect("encode");
    let back = raster::decode_image(&png).expect("decode");
    let px = |x: u32, y: u32| back.pixels[((y * 40 + x) * 4) as usize];
    assert_eq!(px(7, 7), 0, "box burned in");
    assert_eq!(px(30, 15), 255, "rest untouched");
}
