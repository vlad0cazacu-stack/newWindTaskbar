//! Kullanıcının kendi anahtarları ve parolaları: Windows Kimlik Bilgisi
//! Yöneticisi'nde durur, mWT'nin dosyalarına hiç yazılmaz.

use windows::Win32::Security::Credentials::*;
use windows::core::{HSTRING, PWSTR, Result};

use crate::autostart;

fn target(name: &str) -> HSTRING {
    // Deneme kopyası gerçek anahtarlara dokunmasın.
    HSTRING::from(format!("{}/{name}", if autostart::testing() { "mWT deneme" } else { "mWT" }))
}

pub fn read(name: &str) -> Option<String> {
    unsafe {
        let mut found = std::ptr::null_mut();
        CredReadW(&target(name), CRED_TYPE_GENERIC, None, &mut found).ok()?;
        let credential = &*found;
        let bytes = if credential.CredentialBlobSize == 0 { &[] } else { std::slice::from_raw_parts(credential.CredentialBlob, credential.CredentialBlobSize as usize) };
        let secret = String::from_utf8(bytes.to_vec()).ok();
        CredFree(found.cast());
        secret.filter(|s| !s.is_empty())
    }
}

pub fn write(name: &str, user: &str, secret: &str) -> Result<()> {
    let (target, user) = (target(name), HSTRING::from(user));
    let mut bytes = secret.as_bytes().to_vec();
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_ptr().cast_mut()),
        UserName: PWSTR(user.as_ptr().cast_mut()),
        CredentialBlobSize: bytes.len() as u32,
        CredentialBlob: bytes.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    unsafe { CredWriteW(&credential, 0) }
}

pub fn remove(name: &str) {
    let _ = unsafe { CredDeleteW(&target(name), CRED_TYPE_GENERIC, None) };
}
