//! Windows build steps:
//!
//! - Embeds assets/icon.ico in the exe (Explorer, taskbar, Alt+Tab). Writes a
//!   compiled resource (.res) file by hand and hands it to the MSVC linker, so
//!   no resource compiler is needed.
//! - Puts the pinned `pdfium.dll` next to the exe (target/<profile>/), so a
//!   plain `cargo build` gives a build that opens PDFs. The DLL comes from
//!   vendor/pdfium, fetched once by tools/fetch_pdfium.ps1 (archive SHA-256
//!   checked there) if it is missing; its SHA-256 is checked here against the
//!   pin in src/pdfium_pin.rs before copying, and a mismatch fails the build.
//!   The app checks it again before every load. Set IVRED_NO_PDFIUM_FETCH=1
//!   to never download (the build then works without PDF support).
//! - Embeds the pinned PaddleOCR models (second OCR engine) when present;
//!   see `ocr_models`.

use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

#[allow(dead_code)]
mod pin {
    include!("src/pdfium_pin.rs");
}

const ICON: &str = "assets/icon.ico";
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn main() {
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-changed=build.rs");
    ocr_models();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    pdfium_next_to_exe();
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let ico = fs::read(ICON).expect("read assets/icon.ico");
    let res = PathBuf::from(env::var("OUT_DIR").unwrap()).join("ivred.res");
    fs::write(&res, icon_res(&ico)).expect("write ivred.res");
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// One entry of a .res file: header with numeric type and name, then data,
/// each padded to 4 bytes.
fn resource(out: &mut Vec<u8>, kind: u16, name: u16, flags: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes()); // DataSize
    out.extend(32u32.to_le_bytes()); // HeaderSize
    out.extend([0xFF, 0xFF]);
    out.extend(kind.to_le_bytes());
    out.extend([0xFF, 0xFF]);
    out.extend(name.to_le_bytes());
    out.extend(0u32.to_le_bytes()); // DataVersion
    out.extend(flags.to_le_bytes()); // MemoryFlags
    out.extend(0u16.to_le_bytes()); // LanguageId: neutral
    out.extend(0u32.to_le_bytes()); // Version
    out.extend(0u32.to_le_bytes()); // Characteristics
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

/// Converts an .ico file into RT_ICON images plus one RT_GROUP_ICON (id 1).
fn icon_res(ico: &[u8]) -> Vec<u8> {
    assert!(ico.len() >= 6 && u16_at(ico, 2) == 1, "not an .ico file");
    let count = u16_at(ico, 4);
    // A .res file starts with an empty entry.
    let mut out = vec![0, 0, 0, 0, 32, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0];
    out.resize(32, 0);
    let mut group = Vec::new();
    group.extend(0u16.to_le_bytes());
    group.extend(1u16.to_le_bytes());
    group.extend(count.to_le_bytes());
    for i in 0..count {
        let e = 6 + 16 * i as usize;
        let (size, offset) = (u32_at(ico, e + 8) as usize, u32_at(ico, e + 12) as usize);
        let id = i + 1;
        resource(&mut out, RT_ICON, id, 0x1010, &ico[offset..offset + size]);
        group.extend(&ico[e..e + 12]); // width, height, colors, reserved, planes, bit count, size
        group.extend(id.to_le_bytes());
    }
    resource(&mut out, RT_GROUP_ICON, 1, 0x1030, &group);
    out
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Copies the hash-checked vendor/pdfium/bin/pdfium.dll into the profile
/// directory (target/release, target/debug), fetching it first if missing.
/// PaddleOCR models (second OCR engine, see src/paddle.rs), fetched by
/// tools/fetch_ocr_models.ps1. Same SHA-256 pins as there.
const OCR_MODELS: [(&str, &str); 2] = [
    ("ch_PP-OCRv4_det_infer.onnx", "d2a7720d45a54257208b1e13e36a8479894cb74155a5efe29462512d42f49da9"),
    ("ch_PP-OCRv4_rec_infer.onnx", "48fc40f24f6d2a207a2b1091d3437eb3cc3eb6b676dc3ef9c37384005483683b"),
];

/// Embeds the pinned PaddleOCR models (cfg `ivred_ocr_models`) when they
/// are present and match their SHA-256; fetches them once if missing.
/// Without them the app runs Windows OCR only. IVRED_NO_OCR_MODELS_FETCH=1
/// never downloads; IVRED_REQUIRE_OCR_MODELS=1 (release builds) fails the
/// build instead of building without them.
fn ocr_models() {
    println!("cargo::rustc-check-cfg=cfg(ivred_ocr_models)");
    println!("cargo:rerun-if-changed=tools/fetch_ocr_models.ps1");
    println!("cargo:rerun-if-env-changed=IVRED_NO_OCR_MODELS_FETCH");
    println!("cargo:rerun-if-env-changed=IVRED_REQUIRE_OCR_MODELS");
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let dir = root.join("vendor").join("paddleocr");
    let required = env::var_os("IVRED_REQUIRE_OCR_MODELS").is_some();
    let missing = || OCR_MODELS.iter().any(|(name, _)| !dir.join(name).exists());
    for (name, _) in OCR_MODELS {
        println!("cargo:rerun-if-changed={}", dir.join(name).display());
    }
    if missing() && env::var_os("IVRED_NO_OCR_MODELS_FETCH").is_none() {
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(root.join("tools").join("fetch_ocr_models.ps1"))
            .status();
    }
    if missing() {
        assert!(!required, "PaddleOCR models missing: run tools/fetch_ocr_models.ps1");
        println!("cargo:warning=PaddleOCR models not found: this build uses Windows OCR only");
        return;
    }
    for (name, pin) in OCR_MODELS {
        let actual = sha256_hex(&fs::read(dir.join(name)).expect("read OCR model"));
        assert!(
            actual == pin,
            "vendor/paddleocr/{name} is not the pinned model:\n  expected SHA-256 {pin}\n  got             {actual}\n\
             Delete vendor/paddleocr and build again to fetch it."
        );
    }
    println!("cargo:rustc-cfg=ivred_ocr_models");
}

fn pdfium_next_to_exe() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let vendored = root.join("vendor").join("pdfium").join("bin").join(pin::PDFIUM_DLL);
    let fetch = root.join("tools").join("fetch_pdfium.ps1");
    println!("cargo:rerun-if-changed=src/pdfium_pin.rs");
    println!("cargo:rerun-if-changed=tools/fetch_pdfium.ps1");
    println!("cargo:rerun-if-changed={}", vendored.display());
    println!("cargo:rerun-if-env-changed=IVRED_NO_PDFIUM_FETCH");

    if !vendored.exists() {
        if env::var_os("IVRED_NO_PDFIUM_FETCH").is_some() {
            println!("cargo:warning=pdfium.dll not fetched (IVRED_NO_PDFIUM_FETCH): this build cannot open PDFs");
            return;
        }
        let ok = Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&fetch)
            .status()
            .is_ok_and(|s| s.success());
        if !ok || !vendored.exists() {
            println!(
                "cargo:warning=could not fetch pdfium.dll ({}): this build cannot open PDFs. \
                 Run tools/fetch_pdfium.ps1, then build again",
                pin::PDFIUM_VERSION
            );
            return;
        }
    }

    let bytes = fs::read(&vendored).expect("read vendor/pdfium/bin/pdfium.dll");
    let actual = sha256_hex(&bytes);
    assert!(
        actual == pin::PDFIUM_SHA256,
        "{} is not the pinned PDFium build {}:\n  expected SHA-256 {}\n  got             {}\n\
         Delete vendor/pdfium and build again to fetch it, or run tools/fetch_pdfium.ps1.",
        vendored.display(),
        pin::PDFIUM_VERSION,
        pin::PDFIUM_SHA256,
        actual
    );

    // OUT_DIR is <target>/<profile>/build/<pkg>-<hash>/out, or
    // .../build/<pkg>/<hash>/out in newer Cargo: the exe's folder is the
    // parent of "build".
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let Some(profile_dir) =
        out.ancestors().find(|p| p.file_name().is_some_and(|n| n == "build")).and_then(Path::parent)
    else {
        println!("cargo:warning=pdfium.dll not copied: unexpected OUT_DIR {}", out.display());
        return;
    };
    let dest = profile_dir.join(pin::PDFIUM_DLL);
    if fs::read(&dest).is_ok_and(|b| b == bytes) {
        return;
    }
    if let Err(e) = copy(&vendored, &dest) {
        println!("cargo:warning=could not copy pdfium.dll to {}: {e}", dest.display());
    }
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::copy(from, to).map(|_| ())
}
