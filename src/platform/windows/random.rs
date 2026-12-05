//! Random bytes from Windows' system generator (BCryptGenRandom), for the
//! My info password's salt and nonces.

use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};

pub fn random(buf: &mut [u8]) -> Result<(), String> {
    // SAFETY: `buf` is a live, writable slice; no algorithm handle is needed
    // with the system-preferred generator.
    unsafe { BCryptGenRandom(None, buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .map_err(|e| format!("Windows couldn't generate random numbers: {}", e.message()))
}
