//! Windows DPAPI (CryptProtectData) for the My info file: the data is
//! encrypted with a key Windows derives from the current user's logon, so
//! another Windows user, or anyone with only a copy of the file, can't read
//! it. Malware running as the same user can (see the README threat model).

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use zeroize::Zeroizing;

/// Mixed into the key, so other programs calling DPAPI for this user can't
/// decrypt the file without also knowing this value.
const ENTROPY: &[u8] = b"ivred My info v1";

fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() }
}

/// Copies DPAPI's output and frees it, wiping it first when it is plaintext.
///
/// SAFETY: `out` must be a blob DPAPI allocated with LocalAlloc.
unsafe fn take(out: CRYPT_INTEGER_BLOB, wipe: bool) -> Zeroizing<Vec<u8>> {
    let bytes = unsafe { std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize) };
    let copy = Zeroizing::new(bytes.to_vec());
    if wipe {
        bytes.fill(0);
    }
    unsafe {
        LocalFree(Some(HLOCAL(out.pbData.cast())));
    }
    copy
}

pub fn protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    let (input, entropy) = (blob(plain), blob(ENTROPY));
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: the input blobs point at live slices; DPAPI allocates `out`.
    unsafe {
        CryptProtectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            .map_err(|e| format!("Windows couldn't encrypt My info: {}", e.message()))?;
        Ok(take(out, false).to_vec())
    }
}

pub fn unprotect(sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    let (input, entropy) = (blob(sealed), blob(ENTROPY));
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as in `protect`.
    unsafe {
        CryptUnprotectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).map_err(
            |_| {
                "My info couldn't be decrypted. It can only be read by the Windows user who saved it, on the \
                 same PC."
                    .to_string()
            },
        )?;
        Ok(take(out, true))
    }
}
