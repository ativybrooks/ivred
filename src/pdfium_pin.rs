// The PDFium build IVRed is tested with, shared by src/pdf.rs (checked before
// every load) and build.rs (checked before copying the DLL next to the exe).
// Plain constants only: build.rs includes this file with `include!`.

/// The PDFium build IVRed is tested with (bblanchon/pdfium-binaries).
pub const PDFIUM_VERSION: &str = "chromium/8125";
/// SHA-256 of that build's `bin/pdfium.dll`.
pub const PDFIUM_SHA256: &str = "4b0dec92555d69437bef0df37be630181ab3e83a6823ca264ede355a4f2ef994";
pub const PDFIUM_DLL: &str = "pdfium.dll";
