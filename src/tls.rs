//! Şifreli bağlantı, Windows'un kendi katmanıyla (Schannel). Posta sunucularıyla
//! kullanılır. Okuma ve yazma ayrı iş parçacıklarına bölünebilir.
// Sertifikalı taraf ve sunucu yalnızca sınamalardaki sahte posta sunucusu için.
#![cfg_attr(not(test), allow(dead_code))]

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::Arc;

use windows::Win32::Foundation::*;
use windows::Win32::Security::Authentication::Identity::*;
use windows::Win32::Security::Credentials::SecHandle;
use windows::Win32::Security::Cryptography::*;
use windows::core::{HRESULT, HSTRING, w};

/// Bir kaydın en büyük hali; bundan uzunu bozuktur.
const LONGEST: usize = 1 << 16;

fn wrong(what: impl std::fmt::Display) -> io::Error {
    io::Error::other(what.to_string())
}

fn failed(code: HRESULT) -> io::Error {
    let error = windows::core::Error::from_hresult(code);
    wrong(format!("{} ({:#x})", error.message(), code.0))
}

/// Sınama sunucusunun kendini tanıttığı sertifika. Özel anahtarı Windows'un
/// anahtar deposunda durur ve dışarı verilmez.
pub struct Identity(*mut CERT_CONTEXT);

// Oluşturulduktan sonra yalnızca okunur.
unsafe impl Send for Identity {}
unsafe impl Sync for Identity {}

impl Drop for Identity {
    fn drop(&mut self) {
        let _ = unsafe { CertFreeCertificateContext(Some(self.0)) };
    }
}

const PROVIDER: windows::core::PCWSTR = w!("Microsoft Software Key Storage Provider");

impl Identity {
    /// Sertifika verilmişse onu, verilmemişse yenisini `key` adlı anahtarla hazırlar.
    pub fn new(name: &str, key: &str, saved: Option<&[u8]>) -> windows::core::Result<Self> {
        unsafe {
            let (mut provider, mut handle) = (NCRYPT_PROV_HANDLE::default(), NCRYPT_KEY_HANDLE::default());
            let key = HSTRING::from(key);
            NCryptOpenStorageProvider(&mut provider, PROVIDER, 0)?;
            let opened = NCryptOpenKey(provider, &mut handle, &key, CERT_KEY_SPEC(0), NCRYPT_SILENT_FLAG);
            let fresh = opened.is_err();
            let ready = opened.or_else(|_| {
                NCryptCreatePersistedKey(provider, &mut handle, w!("ECDSA_P256"), &key, CERT_KEY_SPEC(0), NCRYPT_FLAGS(0))?;
                NCryptFinalizeKey(handle, NCRYPT_SILENT_FLAG)
            });
            let result = ready.and_then(|()| {
                let context = match saved.filter(|_| !fresh) {
                    Some(der) => CertCreateCertificateContext(X509_ASN_ENCODING, der),
                    None => sign(name, handle)?,
                };
                if context.is_null() {
                    return Err(windows::core::Error::from_thread());
                }
                let identity = Self(context);
                let info = CRYPT_KEY_PROV_INFO {
                    pwszContainerName: windows::core::PWSTR(key.as_ptr().cast_mut()),
                    pwszProvName: windows::core::PWSTR(PROVIDER.0.cast_mut()),
                    ..Default::default()
                };
                CertSetCertificateContextProperty(context, CERT_KEY_PROV_INFO_PROP_ID, 0, Some((&raw const info).cast()))?;
                Ok(identity)
            });
            if !handle.is_invalid() {
                let _ = NCryptFreeObject(NCRYPT_HANDLE(handle.0));
            }
            let _ = NCryptFreeObject(NCRYPT_HANDLE(provider.0));
            result
        }
    }

    pub fn der(&self) -> Vec<u8> {
        unsafe { der(self.0) }
    }
}

unsafe fn der(context: *const CERT_CONTEXT) -> Vec<u8> {
    unsafe { std::slice::from_raw_parts((*context).pbCertEncoded, (*context).cbCertEncoded as usize).to_vec() }
}

/// On yıl geçerli, kendi imzaladığı sertifika.
unsafe fn sign(name: &str, key: NCRYPT_KEY_HANDLE) -> windows::core::Result<*mut CERT_CONTEXT> {
    unsafe {
        let subject = HSTRING::from(format!("CN={name}, OU=mWT, O=mWT"));
        let mut size = 0;
        CertStrToNameW(X509_ASN_ENCODING, &subject, CERT_X500_NAME_STR, None, None, &mut size, None)?;
        let mut encoded = vec![0u8; size as usize];
        CertStrToNameW(X509_ASN_ENCODING, &subject, CERT_X500_NAME_STR, None, Some(encoded.as_mut_ptr()), &mut size, None)?;
        let subject = CRYPT_INTEGER_BLOB { cbData: size, pbData: encoded.as_mut_ptr() };
        let algorithm = CRYPT_ALGORITHM_IDENTIFIER { pszObjId: windows::core::PSTR(c"1.2.840.10045.4.3.2".as_ptr().cast_mut().cast()), ..Default::default() };
        let mut from = windows::Win32::System::SystemInformation::GetSystemTime();
        let mut to = from;
        (from.wYear, from.wDay) = (from.wYear - 1, 1);
        (to.wYear, to.wDay) = (to.wYear + 10, 1);
        Ok(CertCreateSelfSignCertificate(Some(HCRYPTPROV_OR_NCRYPT_KEY_HANDLE(key.0)), &subject, CERT_CREATE_SELFSIGN_FLAGS(0), None, Some(&algorithm), Some(&from), Some(&to), None))
    }
}

/// Bağlantıdaki tarafımız ve karşıdakini nasıl tanıdığımız.
#[derive(Clone, Copy)]
pub enum Side<'a> {
    /// Sertifikayı ve sunucunun adını Windows doğrular.
    Public(&'a str),
    /// Karşıdakinin sertifikasını çağıran kendi karşılaştırır.
    Client(&'a Identity),
    Server(&'a Identity),
}

struct Credentials(SecHandle);

impl Drop for Credentials {
    fn drop(&mut self) {
        let _ = unsafe { FreeCredentialsHandle(&self.0) };
    }
}

impl Credentials {
    fn new(side: Side) -> io::Result<Self> {
        let mut own = match side {
            Side::Public(_) => std::ptr::null_mut(),
            Side::Client(identity) | Side::Server(identity) => identity.0,
        };
        let serves = matches!(side, Side::Server(_));
        let settings = SCHANNEL_CRED {
            dwVersion: SCHANNEL_CRED_VERSION,
            cCreds: !own.is_null() as u32,
            paCred: if own.is_null() { std::ptr::null_mut() } else { &mut own },
            grbitEnabledProtocols: if serves { SP_PROT_TLS1_2_SERVER } else { SP_PROT_TLS1_2_CLIENT },
            dwFlags: SCH_USE_STRONG_CRYPTO
                | match side {
                    Side::Public(_) => SCH_CRED_AUTO_CRED_VALIDATION | SCH_CRED_NO_DEFAULT_CREDS,
                    Side::Client(_) => SCH_CRED_MANUAL_CRED_VALIDATION | SCH_CRED_NO_DEFAULT_CREDS,
                    Side::Server(_) => SCH_CRED_MANUAL_CRED_VALIDATION | SCH_CRED_NO_SYSTEM_MAPPER,
                },
            ..Default::default()
        };
        let mut handle = SecHandle::default();
        let direction = if serves { SECPKG_CRED_INBOUND } else { SECPKG_CRED_OUTBOUND };
        unsafe { AcquireCredentialsHandleW(None, w!("Microsoft Unified Security Protocol Provider"), direction, None, Some((&raw const settings).cast()), None, None, &mut handle, None) }.map_err(wrong)?;
        Ok(Self(handle))
    }
}

struct Context {
    handle: SecHandle,
    _credentials: Credentials,
    sizes: SecPkgContext_StreamSizes,
}

// Schannel aynı bağlantıda bir iş parçacığının şifrelemesine, ötekinin çözmesine izin verir.
unsafe impl Send for Context {}
unsafe impl Sync for Context {}

impl Drop for Context {
    fn drop(&mut self) {
        let _ = unsafe { DeleteSecurityContext(&self.handle) };
    }
}

fn buffer(kind: u32, data: &mut [u8]) -> SecBuffer {
    SecBuffer { cbBuffer: data.len() as u32, BufferType: kind, pvBuffer: if data.is_empty() { std::ptr::null_mut() } else { data.as_mut_ptr().cast() } }
}

fn describe(buffers: &mut [SecBuffer]) -> SecBufferDesc {
    SecBufferDesc { ulVersion: SECBUFFER_VERSION, cBuffers: buffers.len() as u32, pBuffers: buffers.as_mut_ptr() }
}

/// El sıkışma. Artan baytlar ilk şifreli kayda aittir.
fn shake(stream: &mut TcpStream, side: Side) -> io::Result<(Context, Vec<u8>)> {
    let credentials = Credentials::new(side)?;
    let host = HSTRING::from(if let Side::Public(host) = side { host } else { "" });
    let mut context: Option<SecHandle> = None;
    let serves = matches!(side, Side::Server(_));
    let (mut incoming, mut chunk, mut needs) = (Vec::<u8>::new(), [0u8; 8192], serves);
    let mut asked = false;
    let result = loop {
        if needs {
            let count = stream.read(&mut chunk)?;
            if count == 0 || incoming.len() > LONGEST * 2 {
                break Err(io::ErrorKind::UnexpectedEof.into());
            }
            incoming.extend_from_slice(&chunk[..count]);
        }
        let mut input = [buffer(SECBUFFER_TOKEN, &mut incoming), buffer(SECBUFFER_EMPTY, &mut [])];
        let given = describe(&mut input);
        let mut output = [buffer(SECBUFFER_TOKEN, &mut []), buffer(SECBUFFER_ALERT, &mut [])];
        let mut taken = describe(&mut output);
        let mut next = SecHandle::default();
        let (mut attributes, old) = (0, context.as_ref().map(|c| &raw const *c));
        let fresh = old.is_none().then_some(&raw mut next);
        let status = unsafe {
            if serves {
                let ask = ASC_REQ_ALLOCATE_MEMORY | ASC_REQ_CONFIDENTIALITY | ASC_REQ_SEQUENCE_DETECT | ASC_REQ_REPLAY_DETECT | ASC_REQ_STREAM | ASC_REQ_MUTUAL_AUTH;
                AcceptSecurityContext(Some(&credentials.0), old, Some(&given), ask, 0, fresh, Some(&mut taken), &mut attributes, None)
            } else {
                let mut ask = ISC_REQ_ALLOCATE_MEMORY | ISC_REQ_CONFIDENTIALITY | ISC_REQ_SEQUENCE_DETECT | ISC_REQ_REPLAY_DETECT | ISC_REQ_STREAM;
                if matches!(side, Side::Client(_)) {
                    ask |= ISC_REQ_MANUAL_CRED_VALIDATION | ISC_REQ_USE_SUPPLIED_CREDS;
                }
                let name = matches!(side, Side::Public(_)).then_some(host.as_ptr());
                InitializeSecurityContextW(Some(&credentials.0), old, name, ask, 0, 0, old.is_some().then_some(&raw const given), 0, fresh, Some(&mut taken), &mut attributes, None)
            }
        };
        if context.is_none() && (next.dwLower != 0 || next.dwUpper != 0) {
            context = Some(next);
        }
        let mut sent = Ok(());
        for token in &output {
            if !token.pvBuffer.is_null() {
                if token.BufferType == SECBUFFER_TOKEN && token.cbBuffer > 0 && sent.is_ok() {
                    sent = stream.write_all(unsafe { std::slice::from_raw_parts(token.pvBuffer.cast(), token.cbBuffer as usize) });
                }
                let _ = unsafe { FreeContextBuffer(token.pvBuffer) };
            }
        }
        if let Err(e) = sent {
            break Err(e);
        }
        if status == SEC_E_INCOMPLETE_MESSAGE {
            needs = true;
            continue;
        }
        if status != SEC_E_OK && status != SEC_I_CONTINUE_NEEDED && status != SEC_I_INCOMPLETE_CREDENTIALS {
            break Err(failed(status));
        }
        // Sunucu isteğe bağlı kimlik sordu: aynı baytlarla bir kez daha denenir.
        if status == SEC_I_INCOMPLETE_CREDENTIALS {
            if std::mem::replace(&mut asked, true) {
                break Err(failed(status));
            }
        } else {
            let extra = if input[1].BufferType == SECBUFFER_EXTRA { input[1].cbBuffer as usize } else { 0 };
            let used = incoming.len() - extra;
            incoming.drain(..used);
            needs = incoming.is_empty();
        }
        if status == SEC_E_OK {
            break Ok(());
        }
    };
    let handle = context.unwrap_or_default();
    let mut context = Context { handle, _credentials: credentials, sizes: Default::default() };
    result?;
    unsafe { QueryContextAttributesW(&context.handle, SECPKG_ATTR_STREAM_SIZES, (&raw mut context.sizes).cast()) }.map_err(wrong)?;
    Ok((context, incoming))
}

pub struct Tls {
    pub reader: Reader,
    pub writer: Writer,
}

pub struct Reader {
    stream: TcpStream,
    context: Arc<Context>,
    incoming: Vec<u8>,
    plain: Vec<u8>,
    ended: bool,
}

pub struct Writer {
    stream: TcpStream,
    context: Arc<Context>,
}

impl Tls {
    pub fn new(mut stream: TcpStream, side: Side) -> io::Result<Self> {
        let (context, incoming) = shake(&mut stream, side)?;
        let context = Arc::new(context);
        let writer = Writer { stream: stream.try_clone()?, context: context.clone() };
        Ok(Self { reader: Reader { stream, context, incoming, plain: Vec::new(), ended: false }, writer })
    }

    /// Karşıdakinin sertifikası, DER.
    pub fn peer(&self) -> Option<Vec<u8>> {
        unsafe {
            let mut context: *mut CERT_CONTEXT = std::ptr::null_mut();
            QueryContextAttributesW(&self.reader.context.handle, SECPKG_ATTR_REMOTE_CERT_CONTEXT, (&raw mut context).cast()).ok()?;
            if context.is_null() {
                return None;
            }
            let bytes = der(context);
            let _ = CertFreeCertificateContext(Some(context));
            Some(bytes)
        }
    }
}

impl Reader {
    pub fn stream(&self) -> &TcpStream {
        &self.stream
    }

    fn decrypt(&mut self) -> io::Result<()> {
        let mut chunk = [0u8; 16 * 1024];
        while self.plain.is_empty() && !self.ended {
            if !self.incoming.is_empty() {
                let mut buffers = [buffer(SECBUFFER_DATA, &mut self.incoming), buffer(SECBUFFER_EMPTY, &mut []), buffer(SECBUFFER_EMPTY, &mut []), buffer(SECBUFFER_EMPTY, &mut [])];
                let message = describe(&mut buffers);
                let status = unsafe { DecryptMessage(&self.context.handle, &message, 0, None) };
                if status == SEC_E_OK {
                    for part in &buffers {
                        if part.BufferType == SECBUFFER_DATA && part.cbBuffer > 0 {
                            self.plain.extend_from_slice(unsafe { std::slice::from_raw_parts(part.pvBuffer.cast(), part.cbBuffer as usize) });
                        }
                    }
                    let extra = buffers.iter().find(|b| b.BufferType == SECBUFFER_EXTRA).map_or(0, |b| b.cbBuffer as usize);
                    let used = self.incoming.len() - extra;
                    self.incoming.drain(..used);
                    continue;
                }
                if status == SEC_I_CONTEXT_EXPIRED {
                    self.ended = true;
                    break;
                }
                // Yeniden el sıkışma istenmez; 1.2'de buna gerek yok.
                if status != SEC_E_INCOMPLETE_MESSAGE || self.incoming.len() > LONGEST {
                    return Err(failed(status));
                }
            }
            let count = self.stream.read(&mut chunk)?;
            if count == 0 {
                // Kapanış bildirilmeden kesilen bağlantı yarım kalmış olabilir.
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.incoming.extend_from_slice(&chunk[..count]);
        }
        Ok(())
    }
}

impl Read for Reader {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        self.decrypt()?;
        let count = to.len().min(self.plain.len());
        to[..count].copy_from_slice(&self.plain[..count]);
        self.plain.drain(..count);
        Ok(count)
    }
}

impl Write for Writer {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        let sizes = &self.context.sizes;
        let (head, tail) = (sizes.cbHeader as usize, sizes.cbTrailer as usize);
        let count = data.len().min(sizes.cbMaximumMessage as usize);
        let mut record = vec![0u8; head + count + tail];
        record[head..head + count].copy_from_slice(&data[..count]);
        let (header, rest) = record.split_at_mut(head);
        let (body, trailer) = rest.split_at_mut(count);
        let mut buffers = [buffer(SECBUFFER_STREAM_HEADER, header), buffer(SECBUFFER_DATA, body), buffer(SECBUFFER_STREAM_TRAILER, trailer), buffer(SECBUFFER_EMPTY, &mut [])];
        let message = describe(&mut buffers);
        let status = unsafe { EncryptMessage(&self.context.handle, 0, &message, 0) };
        if status != SEC_E_OK {
            return Err(failed(status));
        }
        let size = buffers[..3].iter().map(|b| b.cbBuffer as usize).sum();
        self.stream.write_all(&record[..size])?;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

impl Writer {
    /// Karşı tarafa bittiğini söyler ve bağlantıyı kapatır.
    pub fn close(&mut self) {
        let mut kind = SCHANNEL_SHUTDOWN.to_le_bytes();
        let mut token = [buffer(SECBUFFER_TOKEN, &mut kind)];
        let given = describe(&mut token);
        unsafe {
            if ApplyControlToken(&self.context.handle, &given).is_ok() {
                let mut output = [buffer(SECBUFFER_TOKEN, &mut [])];
                let mut taken = describe(&mut output);
                let mut attributes = 0;
                let ask = ISC_REQ_ALLOCATE_MEMORY | ISC_REQ_CONFIDENTIALITY | ISC_REQ_SEQUENCE_DETECT | ISC_REQ_REPLAY_DETECT | ISC_REQ_STREAM;
                let _ = InitializeSecurityContextW(Some(&self.context._credentials.0), Some(&self.context.handle), None, ask, 0, 0, None, 0, None, Some(&mut taken), &mut attributes, None);
                if !output[0].pvBuffer.is_null() {
                    let _ = self.stream.write_all(std::slice::from_raw_parts(output[0].pvBuffer.cast(), output[0].cbBuffer as usize));
                    let _ = FreeContextBuffer(output[0].pvBuffer);
                }
            }
        }
        let _ = self.stream.shutdown(Shutdown::Write);
    }
}

/// Sınama anahtarını depodan siler.
#[cfg(test)]
pub fn forget_key(name: &str) {
    unsafe {
        let (mut provider, mut key) = (NCRYPT_PROV_HANDLE::default(), NCRYPT_KEY_HANDLE::default());
        NCryptOpenStorageProvider(&mut provider, PROVIDER, 0).unwrap();
        NCryptOpenKey(provider, &mut key, &HSTRING::from(name), CERT_KEY_SPEC(0), NCRYPT_SILENT_FLAG).unwrap();
        NCryptDeleteKey(key, 0).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::time::Duration;

    #[test]
    fn two_sides_talk_and_know_each_other() {
        // Sınama anahtarı işi bitince depodan silinir.
        let name = format!("mWT deneme {}", std::process::id());
        let identity = Arc::new(Identity::new("deneme", &name, None).unwrap());
        let again = Identity::new("deneme", &name, Some(&identity.der())).unwrap();
        assert_eq!(again.der(), identity.der());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let other = identity.clone();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let mut tls = Tls::new(stream, Side::Server(&other)).unwrap();
            assert_eq!(tls.peer().unwrap(), other.der());
            let mut got = vec![0u8; 100_000];
            tls.reader.read_exact(&mut got).unwrap();
            assert!(got.iter().enumerate().all(|(i, b)| *b == i as u8));
            tls.writer.write_all(b"tamam").unwrap();
            tls.writer.close();
        });
        let stream = TcpStream::connect(address).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut tls = Tls::new(stream, Side::Client(&again)).unwrap();
        assert_eq!(tls.peer().unwrap(), identity.der());
        let data: Vec<u8> = (0..100_000).map(|i| i as u8).collect();
        tls.writer.write_all(&data).unwrap();
        let mut answer = String::new();
        tls.reader.read_to_string(&mut answer).unwrap();
        assert_eq!(answer, "tamam");
        server.join().unwrap();
        forget_key(&name);
    }

    /// Ağ ister: `cargo test -- --ignored mail_servers`.
    #[test]
    #[ignore]
    fn mail_servers_are_checked() {
        let connect = |host: &str, name: &str| {
            let stream = TcpStream::connect((host, 993)).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let mut tls = Tls::new(stream, Side::Public(name)).map_err(|e| e.to_string())?;
            let mut hello = [0u8; 64];
            let count = tls.reader.read(&mut hello).unwrap();
            Ok::<_, String>(String::from_utf8_lossy(&hello[..count]).into_owned())
        };
        assert!(connect("imap.gmail.com", "imap.gmail.com").unwrap().starts_with("* OK"));
        // Adı tutmayan sunucuya bağlanılmaz.
        assert!(connect("imap.gmail.com", "imap.example.com").is_err());
    }
}
