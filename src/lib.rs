//! IVRed: offline detection and redaction of sensitive data.
//!
//! The library half holds everything that is platform independent and
//! testable (detectors, masking, redaction, file decoding). Platform specific
//! code lives behind `platform`.

pub mod analyse;
#[cfg(feature = "harness")]
pub mod batch;
pub mod detect;
pub mod document;
pub mod export;
pub mod flatten;
pub mod fold;
pub mod hide_length;
pub mod live;
pub mod mask;
pub mod metadata;
pub mod myinfo;
pub mod ocr;
pub mod paddle;
pub mod password;
pub mod pdf;
pub mod platform;
pub mod raster;
pub mod redact;
pub mod store;
pub mod text_io;
pub mod tokens;
pub mod verify;
