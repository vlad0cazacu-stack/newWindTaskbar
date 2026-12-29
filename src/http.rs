//! HTTPS istekleri, Windows'un kendi ağ katmanıyla (WinHTTP). Her istek doğrudan
//! servisin kendisine gider, arada bize ait bir sunucu yoktur.
//!
//! WinRT'nin HttpClient'ı bazı sunucularda geçerli sertifikayı 0x80072F8F ile
//! reddediyor, WinHTTP aynı sunucuyla sorunsuz.

use crate::lang::tr;
use std::ffi::c_void;
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Networking::WinHttp::*;
use windows::core::{Error, HSTRING, PCWSTR, Result, w};

/// Beklenmedik büyüklükte bir cevap belleği doldurmasın.
const LIMIT: usize = 4 << 20;

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self> {
        if raw.is_null() { Err(Error::from_thread()) } else { Ok(Self(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Bekletir, ayrı iş parçacığından çağrılmalı.
pub fn get(host: &str, path: &str) -> std::result::Result<String, String> {
    // Uykudan uyanınca ağın gelmesi birkaç saniye sürebiliyor.
    try_get(host, path).or_else(|_| {
        thread::sleep(Duration::from_secs(2));
        try_get(host, path)
    })
}

fn try_get(host: &str, path: &str) -> std::result::Result<String, String> {
    let (status, body) = Call { host, path, ..Default::default() }.send()?;
    if status != 200 {
        return Err(trf!("{} {} döndürdü", host, status));
    }
    Ok(body)
}

#[derive(Default)]
pub struct Call<'a> {
    pub host: &'a str,
    pub path: &'a str,
    /// Yapıştırılacak GIF gibi uzun cevaplar.
    pub large: bool,
}

impl Call<'_> {
    /// Durum kodu ve cevap. Bekletir, ayrı iş parçacığından çağrılmalı.
    pub fn send(&self) -> std::result::Result<(u32, String), String> {
        let (status, body) = self.bytes()?;
        Ok((status, String::from_utf8_lossy(&body).into_owned()))
    }

    pub fn bytes(&self) -> std::result::Result<(u32, Vec<u8>), String> {
        request(self).map_err(|e| format!("{} ({:#x})", e.message(), e.code().0))
    }
}

fn request(call: &Call) -> Result<(u32, Vec<u8>)> {
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("mWT"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 5000, 5000, 8000, 8000)?;
        let connection = Handle::new(WinHttpConnect(session.0, &HSTRING::from(call.host), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            &HSTRING::from(call.path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;

        let (mut status, mut size) = (0u32, 4u32);
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut size,
            std::ptr::null_mut(),
        )?;
        let mut body = Vec::new();
        let mut chunk = [0u8; 16 * 1024];
        let limit = if call.large { LIMIT * 32 } else { LIMIT };
        loop {
            let mut read = 0;
            WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read)?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
            // Yarım cevap tammış gibi gösterilmesin.
            if body.len() > limit {
                return Err(Error::new(E_FAIL, tr("Cevap çok büyük")));
            }
        }
        Ok((status, body))
    }
}

/// Adresin içine konacak yazı.
pub fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}
