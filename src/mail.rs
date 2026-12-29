//! Posta: gelen kutusunun son mektupları, okuma ve cevap yazma. Kullanıcının
//! kendi posta sunucusuna doğrudan bağlanılır (IMAP ve SMTP, şifreli), araya
//! başka bir sunucu girmez. Uygulama şifresi Windows'un kimlik kasasında durur;
//! mektuplar yalnızca bellekte tutulur.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::cards::line;
use crate::lang::tr;
use crate::notice::News;
use crate::store::Store;
use crate::tls::{Reader, Side, Tls, Writer};
use crate::widgets::{Card, Kind};
use crate::{App, Flash, CardState, MailLetter, Line, catalog, mime, on_app, vault};

/// Listede duran mektup sayısı.
const SHOWN: u32 = 30;
/// Bir mektubun okunan en uzun hali, bayt. Büyük ekler indirilmez.
const LONGEST: u32 = 600_000;
/// Sunucular yarım saat sonra bağlantıyı keser; ondan önce tazelenir.
const IDLE: Duration = Duration::from_secs(25 * 60);
const WAIT: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub address: String,
    pub imap: String,
    pub smtp: String,
    /// Bildirimler listesinden silinen, kutuda okunmamış duran mektuplar.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cleared: Vec<u32>,
}

/// Bilinen posta hizmetleri: adresin sonu, sunucular, uygulama şifresinin
/// alındığı sayfa ve kutunun kendisi.
struct Service {
    ends: &'static [&'static str],
    imap: &'static str,
    smtp: &'static str,
    keys: &'static str,
    page: &'static str,
}

const SERVICES: [Service; 6] = [
    Service { ends: &["gmail.com", "googlemail.com"], imap: "imap.gmail.com", smtp: "smtp.gmail.com", keys: "https://myaccount.google.com/apppasswords", page: "https://mail.google.com/" },
    Service { ends: &["icloud.com", "me.com", "mac.com"], imap: "imap.mail.me.com", smtp: "smtp.mail.me.com:587", keys: "https://account.apple.com/", page: "https://www.icloud.com/mail" },
    Service { ends: &["yahoo.com", "yahoo.co.uk", "ymail.com"], imap: "imap.mail.yahoo.com", smtp: "smtp.mail.yahoo.com", keys: "https://login.yahoo.com/account/security", page: "https://mail.yahoo.com/" },
    Service { ends: &["yandex.com", "yandex.com.tr", "yandex.ru", "ya.ru"], imap: "imap.yandex.com", smtp: "smtp.yandex.com", keys: "https://id.yandex.com/security/app-passwords", page: "https://mail.yandex.com/" },
    Service { ends: &["aol.com"], imap: "imap.aol.com", smtp: "smtp.aol.com", keys: "https://login.aol.com/account/security", page: "https://mail.aol.com/" },
    Service { ends: &["gmx.com", "gmx.net", "gmx.de"], imap: "imap.gmx.com", smtp: "mail.gmx.com:587", keys: "https://www.gmx.com/", page: "https://www.gmx.com/" },
];
/// Uygulama şifresini kapatan hizmet.
const REFUSED: [&str; 5] = ["outlook.com", "hotmail.com", "live.com", "msn.com", "outlook.com.tr"];

fn domain(address: &str) -> String {
    address.rsplit('@').next().unwrap_or_default().trim().to_ascii_lowercase()
}

fn service(address: &str) -> Option<&'static Service> {
    let domain = domain(address);
    SERVICES.iter().find(|s| s.ends.contains(&domain.as_str()))
}

/// Tanınmayan adreste sunucu adı, en yaygın düzene göre tahmin edilir.
fn account(address: &str) -> Account {
    let (imap, smtp) = service(address).map_or_else(|| (format!("imap.{}", domain(address)), format!("smtp.{}", domain(address))), |s| (s.imap.into(), s.smtp.into()));
    Account { address: address.trim().into(), imap, smtp, ..Default::default() }
}

fn dial(server: &str, port: u16) -> Result<(TcpStream, String, u16), String> {
    let (host, port) = server.split_once(':').map_or((server, port), |(host, given)| (host, given.parse().unwrap_or(port)));
    let mut last = tr("Sunucu bulunamadı").to_owned();
    for address in (host, port).to_socket_addrs().map_err(|_| last.clone())? {
        match TcpStream::connect_timeout(&address, WAIT / 2) {
            Ok(stream) => {
                let ready = stream.set_read_timeout(Some(WAIT)).and_then(|()| stream.set_write_timeout(Some(WAIT)));
                return ready.map(|()| (stream, host.to_owned(), port)).map_err(|e| e.to_string());
            }
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

/// Sunucunun cevabı: düz yazı ve araya giren ham parçalar.
#[derive(Debug, Default)]
struct Answer {
    text: String,
    pieces: Vec<Vec<u8>>,
}

struct Imap {
    reader: BufReader<Reader>,
    writer: Writer,
    turn: u32,
}

/// Girişin reddedilmesi yeniden denenmez; ağ kesintisi denenir.
enum Trouble {
    Refused(String),
    Broken(String),
}

impl From<io::Error> for Trouble {
    fn from(e: io::Error) -> Self {
        Self::Broken(e.to_string())
    }
}

impl Trouble {
    fn text(self) -> String {
        match self {
            Self::Refused(text) | Self::Broken(text) => text,
        }
    }
}

fn read_answer(from: &mut impl BufRead) -> io::Result<Answer> {
    let mut answer = Answer::default();
    loop {
        let mut line = Vec::new();
        if from.take(1 << 16).read_until(b'\n', &mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        // Yarım kalan satırın devamı sıradaki cevap sanılmasın.
        if line.last() != Some(&b'\n') {
            return Err(io::Error::other("çok uzun cevap"));
        }
        let line = String::from_utf8_lossy(&line).into_owned();
        let line = line.trim_end_matches(['\r', '\n']);
        answer.text.push_str(line);
        // `{1234}` ile biten satırın ardından o kadar ham bayt gelir.
        let size = line.strip_suffix('}').and_then(|l| l.rsplit_once('{')).and_then(|(_, n)| n.parse::<u32>().ok());
        let Some(size) = size else { return Ok(answer) };
        if size > LONGEST * 2 {
            return Err(io::Error::other("çok uzun cevap"));
        }
        let mut piece = vec![0; size as usize];
        from.read_exact(&mut piece)?;
        answer.pieces.push(piece);
    }
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

impl Imap {
    fn open(account: &Account, password: &str) -> Result<Self, Trouble> {
        let (stream, host, _) = dial(&account.imap, 993).map_err(Trouble::Broken)?;
        Self::greet(Tls::new(stream, Side::Public(&host))?, account, password)
    }

    fn greet(tls: Tls, account: &Account, password: &str) -> Result<Self, Trouble> {
        let mut imap = Self { reader: BufReader::new(tls.reader), writer: tls.writer, turn: 0 };
        read_answer(&mut imap.reader)?;
        if password.chars().any(char::is_control) || !password.is_ascii() || !account.address.is_ascii() || !mime::is_address(&account.address) {
            return Err(Trouble::Refused(tr("Adres ya da uygulama şifresi kabul edilmedi").into()));
        }
        imap.ask(&format!("LOGIN {} {}", quote(&account.address), quote(password))).map_err(|trouble| match trouble {
            Trouble::Refused(_) => Trouble::Refused(tr("Adres ya da uygulama şifresi kabul edilmedi").into()),
            broken => broken,
        })?;
        Ok(imap)
    }

    fn ask(&mut self, command: &str) -> Result<Vec<Answer>, Trouble> {
        self.turn += 1;
        let tag = format!("s{}", self.turn);
        self.writer.write_all(format!("{tag} {command}\r\n").as_bytes())?;
        let mut answers = Vec::new();
        loop {
            let answer = read_answer(&mut self.reader)?;
            if let Some(rest) = answer.text.strip_prefix(&tag) {
                let rest = rest.trim_start();
                return if rest.starts_with("OK") { Ok(answers) } else { Err(Trouble::Refused(rest.split_once(' ').map_or(rest, |(_, why)| why).into())) };
            }
            answers.push(answer);
        }
    }

    /// Gelen kutusunu açar, mektup sayısını verir.
    fn select(&mut self) -> Result<u32, Trouble> {
        Ok(self.ask("SELECT INBOX")?.iter().filter_map(|a| count(&a.text)).next_back().unwrap_or(0))
    }

    fn list(&mut self, count: u32) -> Result<Vec<Mail>, Trouble> {
        if count == 0 {
            return Ok(Vec::new());
        }
        let first = count.saturating_sub(SHOWN - 1).max(1);
        let ask = format!("FETCH {first}:* (UID FLAGS BODY.PEEK[HEADER.FIELDS (FROM REPLY-TO SUBJECT DATE MESSAGE-ID REFERENCES)])");
        let mut mails: Vec<Mail> = self.ask(&ask)?.iter().filter_map(mail).collect();
        mails.sort_by_key(|m| std::cmp::Reverse(m.uid));
        mails.truncate(SHOWN as usize);
        Ok(mails)
    }

    /// Yeni mektup gelene kadar bekler; sunucu haber verir, sorulmaz.
    fn wait(&mut self) -> Result<(), Trouble> {
        self.turn += 1;
        let tag = format!("s{}", self.turn);
        self.writer.write_all(format!("{tag} IDLE\r\n").as_bytes())?;
        self.reader.get_ref().stream().set_read_timeout(Some(IDLE))?;
        loop {
            match read_answer(&mut self.reader) {
                // Okundu işaretleri de haber verilir, liste onlarla da tazelenir.
                Ok(answer) if count(&answer.text).is_some() || answer.text.contains(" FETCH ") || answer.text.contains(" EXPUNGE") => break,
                Ok(answer) if answer.text.starts_with(&tag) => return Err(Trouble::Refused("IDLE".into())),
                Ok(_) => {}
                Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => break,
                Err(e) => return Err(e.into()),
            }
        }
        self.reader.get_ref().stream().set_read_timeout(Some(WAIT))?;
        self.writer.write_all(b"DONE\r\n")?;
        while !read_answer(&mut self.reader)?.text.starts_with(&tag) {}
        Ok(())
    }
}

/// `* 23 EXISTS`
fn count(text: &str) -> Option<u32> {
    text.strip_prefix("* ")?.strip_suffix(" EXISTS")?.parse().ok()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mail {
    pub uid: u32,
    pub name: String,
    pub address: String,
    pub subject: String,
    /// 1970'ten beri saniye.
    pub time: i64,
    pub seen: bool,
    /// Kullanıcı bildirimini sildi.
    pub cleared: bool,
    id: String,
    references: String,
}

fn mail(answer: &Answer) -> Option<Mail> {
    let uid = answer.text.split_once("UID ")?.1.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()?;
    let (headers, _) = mime::split(answer.pieces.first()?);
    let (name, from) = mime::person(&headers.text("from"));
    let reply = mime::person(&headers.text("reply-to")).1;
    Some(Mail {
        uid,
        name,
        address: if mime::is_address(&reply) { reply } else { from },
        subject: headers.text("subject"),
        time: mime::date(&headers.text("date")).unwrap_or_default(),
        seen: answer.text.contains("\\Seen"),
        cleared: false,
        id: headers.text("message-id"),
        references: headers.text("references"),
    })
}

struct Outgoing {
    to: String,
    subject: String,
    text: String,
    /// Cevaplanan mektubun kimliği ve ondan öncekiler.
    answers: Option<(String, String)>,
}

/// Gönderilecek mektubun tamamı.
fn compose(from: &str, out: &Outgoing, now: SystemTime) -> String {
    let stamp = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    let id = |text: &str| text.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').collect::<String>();
    let mut head = format!(
        "From: <{from}>\r\nTo: <{}>\r\nSubject: {}\r\nDate: {}\r\nMessage-ID: <{:x}.mwt@{}>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n",
        out.to,
        mime::header(&out.subject),
        crate::calendar::mail_date(stamp.as_secs() as i64),
        stamp.as_nanos(),
        domain(from),
    );
    if let Some((answered, before)) = &out.answers {
        head += &format!("In-Reply-To: {}\r\nReferences: {}\r\n", id(answered), id(format!("{before} {answered}").trim()));
    }
    let body = mime::base64(out.text.replace("\r\n", "\n").replace('\n', "\r\n").as_bytes());
    let lines: Vec<&str> = body.as_bytes().chunks(76).filter_map(|l| std::str::from_utf8(l).ok()).collect();
    format!("{head}\r\n{}\r\n", lines.join("\r\n"))
}

/// SMTP'nin cevabı: üç rakam, son satırda ardından boşluk.
fn reply(from: &mut impl BufRead, expected: char) -> Result<(), String> {
    loop {
        let mut line = String::new();
        if from.take(4096).read_line(&mut line).map_err(|e| e.to_string())? == 0 || !line.ends_with('\n') {
            return Err(tr("Sunucu bağlantıyı kesti").into());
        }
        if line.as_bytes().get(3) != Some(&b'-') {
            return if line.starts_with(expected) { Ok(()) } else { Err(line.trim().to_owned()) };
        }
    }
}

fn send(account: &Account, password: &str, out: &Outgoing) -> Result<(), String> {
    if !mime::is_address(&account.address) {
        return Err(tr("Adres ya da uygulama şifresi kabul edilmedi").into());
    }
    if !mime::is_address(&out.to) {
        return Err(tr("Alıcının adresi doğru görünmüyor").into());
    }
    let (mut stream, host, port) = dial(&account.smtp, 465)?;
    let text = |e: io::Error| e.to_string();
    if port != 465 {
        // Bu kapıda konuşma düz başlar, şifreye ilk iş geçilir.
        let mut plain = BufReader::new(stream.try_clone().map_err(text)?);
        reply(&mut plain, '2')?;
        for command in ["EHLO mwt\r\n", "STARTTLS\r\n"] {
            stream.write_all(command.as_bytes()).map_err(text)?;
            reply(&mut plain, '2')?;
        }
        // Şifreden önce araya sokulmuş bir şey varsa güvenilmez.
        if !plain.buffer().is_empty() {
            return Err(tr("Sunucu bağlantıyı kesti").into());
        }
    }
    let tls = Tls::new(stream, Side::Public(&host)).map_err(text)?;
    deliver(tls, port == 465, account, password, out)
}

/// Şifreli konuşmanın tamamı; `greets`: sunucu önce kendini tanıtır.
fn deliver(tls: Tls, greets: bool, account: &Account, password: &str, out: &Outgoing) -> Result<(), String> {
    let text = |e: io::Error| e.to_string();
    let (mut reader, mut writer) = (BufReader::new(tls.reader), tls.writer);
    if greets {
        reply(&mut reader, '2')?;
    }
    let mut say = |command: String, expected: char| {
        writer.write_all(command.as_bytes()).map_err(text)?;
        reply(&mut reader, expected)
    };
    say("EHLO mwt\r\n".into(), '2')?;
    let key = mime::base64(format!("\0{}\0{password}", account.address).as_bytes());
    say(format!("AUTH PLAIN {key}\r\n"), '2').map_err(|_| tr("Adres ya da uygulama şifresi kabul edilmedi").to_owned())?;
    say(format!("MAIL FROM:<{}>\r\n", account.address), '2')?;
    say(format!("RCPT TO:<{}>\r\n", out.to), '2')?;
    say("DATA\r\n".into(), '3')?;
    say(format!("{}.\r\n", compose(&account.address, out, SystemTime::now())), '2')?;
    let _ = say("QUIT\r\n".into(), '2');
    Ok(())
}

/// Dinleyen bağlantı; çıkılınca dışarıdan kesilir.
#[derive(Default)]
struct Watch {
    stream: Mutex<Option<TcpStream>>,
    over: std::sync::atomic::AtomicBool,
}

impl Watch {
    fn cut(&self) {
        self.over.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(stream) = self.stream.lock().ok().and_then(|mut s| s.take()) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn is_over(&self) -> bool {
        self.over.load(std::sync::atomic::Ordering::SeqCst)
    }
}

fn listen(account: Account, password: String, line: Arc<Watch>) {
    let mut pause = 15;
    while !line.is_over() {
        let mut visit = || -> Result<(), Trouble> {
            let mut imap = Imap::open(&account, &password)?;
            if let Ok(mut slot) = line.stream.lock() {
                *slot = imap.reader.get_ref().stream().try_clone().ok();
            }
            let can_wait = imap.ask("CAPABILITY")?.iter().any(|a| a.text.to_ascii_uppercase().contains(" IDLE"));
            loop {
                let count = imap.select()?;
                let mails = imap.list(count)?;
                let from = line.clone();
                on_app(move |app| {
                    if !from.is_over() {
                        app.mail.arrived(app, mails);
                    }
                });
                pause = 15;
                if !can_wait {
                    return Ok(());
                }
                imap.wait()?;
            }
        };
        let result = visit();
        if line.is_over() {
            return;
        }
        match result {
            Err(Trouble::Refused(why)) => {
                let from = line.clone();
                return on_app(move |app| {
                    if !from.is_over() {
                        app.mail.refused(app, why);
                    }
                });
            }
            // Haber vermeyen sunucuya on dakikada bir uğranır.
            Ok(()) => pause = 600,
            Err(Trouble::Broken(_)) => {}
        }
        // Ağ gelmediyse aralık açılarak denenir.
        for _ in 0..pause {
            std::thread::sleep(Duration::from_secs(1));
            if line.is_over() {
                return;
            }
        }
        pause = (pause * 2).min(600);
    }
}

/// Çok uzun mektup kartı yavaşlatmasın.
fn shorten(text: String) -> String {
    const MOST: usize = 20_000;
    match text.char_indices().nth(MOST) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text,
    }
}

/// Kartın açık sayfası.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Page {
    #[default]
    None,
    Reading(u32),
    /// Yeni mektup ya da bu mektuba cevap.
    Writing(Option<u32>),
}

pub struct Post {
    store: Store<Account>,
    mails: RefCell<Vec<Mail>>,
    bodies: RefCell<HashMap<u32, String>>,
    page: Cell<Page>,
    status: RefCell<String>,
    busy: Cell<bool>,
    line: RefCell<Option<Arc<Watch>>>,
    /// Son görülen en yeni mektup; ondan yenisi haber verilir.
    newest: Cell<Option<u32>>,
}

const KEY: &str = "posta";

impl Post {
    pub fn new(dir: &Path) -> Self {
        Self {
            store: Store::new(dir, "mail.toml", "posta hesabı"),
            mails: RefCell::default(),
            bodies: RefCell::default(),
            page: Cell::default(),
            status: RefCell::default(),
            busy: Cell::default(),
            line: RefCell::default(),
            newest: Cell::default(),
        }
    }

    pub fn is_signed(&self) -> bool {
        !self.store.get().address.is_empty()
    }

    pub fn unread(&self) -> usize {
        self.mails.borrow().iter().filter(|m| !m.seen).count()
    }

    pub fn mails(&self) -> Vec<Mail> {
        self.mails.borrow().clone()
    }

    /// Kayıtlı hesap varsa dinlemeye başlar.
    pub fn start(&self) {
        let account = self.store.get().clone();
        if account.address.is_empty() || self.line.borrow().is_some() {
            return;
        }
        let Some(password) = vault::read(KEY) else {
            self.status.replace(tr("Uygulama şifresini yeniden yaz").into());
            return;
        };
        let line = Arc::new(Watch::default());
        self.line.replace(Some(line.clone()));
        std::thread::spawn(move || listen(account, password, line));
    }

    fn sign_in(&self, app: &App, address: &str, password: &str, imap: &str, smtp: &str) {
        let address = address.trim();
        let password: String = password.split_whitespace().collect();
        if self.busy.get() {
            return;
        }
        if !mime::is_address(address) || password.is_empty() {
            return self.say(app, tr("Adresini ve uygulama şifreni yaz"));
        }
        if REFUSED.contains(&domain(address).as_str()) {
            return self.say(app, tr("Outlook ve Hotmail uygulama şifresini kapattı, bu hesaplar bağlanamıyor"));
        }
        let mut account = account(address);
        for (server, given) in [(&mut account.imap, imap), (&mut account.smtp, smtp)] {
            if !given.trim().is_empty() {
                *server = given.trim().into();
            }
        }
        self.busy.set(true);
        self.say(app, tr("Bağlanıyor"));
        catalog::worker(move || {
            let result = Imap::open(&account, &password).map(|_| ()).map_err(Trouble::text);
            on_app(move |app| {
                let mail = &app.mail;
                mail.busy.set(false);
                match result.and_then(|()| vault::write(KEY, &account.address, &password).map_err(|e| e.message())) {
                    Ok(()) => {
                        mail.store.change(|saved| *saved = account);
                        mail.newest.set(None);
                        mail.start();
                        mail.say(app, "");
                    }
                    Err(why) => mail.say(app, &why),
                }
            });
        });
    }

    fn sign_out(&self, app: &App) {
        if let Some(line) = self.line.take() {
            line.cut();
        }
        vault::remove(KEY);
        self.store.change(|account| *account = Account::default());
        self.mails.take();
        self.bodies.take();
        self.page.set(Page::None);
        self.say(app, "");
        app.inbox.show(app);
    }

    fn say(&self, app: &App, what: &str) {
        self.status.replace(what.into());
        self.draw(app);
    }

    fn arrived(&self, app: &App, mut mails: Vec<Mail>) {
        // Listeden düşen mektubun işareti de unutulur.
        self.store.change(|saved| saved.cleared.retain(|uid| mails.iter().any(|m| m.uid == *uid && !m.seen)));
        for mail in &mut mails {
            mail.cleared = self.store.get().cleared.contains(&mail.uid);
        }
        let before = self.newest.replace(Some(mails.iter().map(|m| m.uid).max().unwrap_or(0)));
        // İlk bağlanışta eskiler haber verilmez.
        if let Some(before) = before {
            let fresh: Vec<&Mail> = mails.iter().filter(|m| m.uid > before && !m.seen).collect();
            if let Some(first) = fresh.first() {
                let name = if fresh.len() > 1 { trf!("{} yeni posta", fresh.len()) } else { first.name.clone() };
                let flash = Flash { glyph: "\u{E715}".into(), title: name.as_str().into(), text: first.subject.as_str().into(), hue: 215.0, ..Default::default() };
                if !app.live.news(app, flash, None, Some(Box::new(open_newest))) {
                    app.notice.show(app, News { glyph: "\u{E715}", name, detail: first.subject.clone(), hue: 215.0, action: Some((tr("Oku"), open_newest)), ..Default::default() });
                }
            }
        }
        self.bodies.borrow_mut().retain(|uid, _| mails.iter().any(|m| m.uid == *uid));
        self.mails.replace(mails);
        self.say(app, "");
        app.inbox.show(app);
    }

    fn refused(&self, app: &App, why: String) {
        self.line.take();
        self.say(app, &why);
    }

    pub fn read(&self, app: &App, uid: u32) {
        self.page.set(Page::Reading(uid));
        let was_new = self.mails.borrow_mut().iter_mut().find(|m| m.uid == uid).is_some_and(|m| !std::mem::replace(&mut m.seen, true));
        let known = self.bodies.borrow().contains_key(&uid);
        self.say(app, if known { "" } else { tr("Açılıyor") });
        if was_new {
            app.inbox.show(app);
        }
        if known && !was_new {
            return;
        }
        self.visit(move |imap| {
            if was_new {
                imap.ask(&format!("UID STORE {uid} +FLAGS.SILENT (\\Seen)"))?;
            }
            if known {
                return Ok(None);
            }
            let answers = imap.ask(&format!("UID FETCH {uid} BODY.PEEK[]<0.{LONGEST}>"))?;
            let raw = answers.iter().find_map(|a| a.pieces.first()).map_or(&[][..], |p| p);
            let (mut text, files) = mime::body(raw);
            if !files.is_empty() {
                text += &format!("\n\n{}", trf!("Ekler: {}", files.join(", ")));
            }
            Ok(Some(text))
        }, move |app, result| {
            let mail = &app.mail;
            match result {
                Ok(Some(text)) => {
                    mail.bodies.borrow_mut().insert(uid, if text.is_empty() { tr("Bu postada yazı yok").into() } else { shorten(text) });
                    mail.say(app, "");
                }
                Ok(None) => {}
                Err(why) if mail.page.get() == Page::Reading(uid) => mail.say(app, &why),
                Err(_) => {}
            }
        });
    }

    /// Bildirimler listesinden siler; mektup kutuda okunmamış kalır.
    pub fn clear(&self, app: &App, uids: &[u32]) {
        let mut mails = self.mails.borrow_mut();
        let gone: Vec<&mut Mail> = mails.iter_mut().filter(|m| uids.contains(&m.uid) && !m.cleared).collect();
        if gone.is_empty() {
            return;
        }
        self.store.change(|saved| saved.cleared.extend(gone.iter().map(|m| m.uid)));
        gone.into_iter().for_each(|m| m.cleared = true);
        drop(mails);
        self.draw(app);
    }

    /// Dinleyen bağlantıyı meşgul etmeyen kısa bir uğrayış.
    fn visit<T: Send + 'static>(&self, work: impl FnOnce(&mut Imap) -> Result<T, Trouble> + Send + 'static, done: impl FnOnce(&App, Result<T, String>) + Send + 'static) {
        let account = self.store.get().clone();
        let Some(password) = vault::read(KEY) else { return };
        catalog::worker(move || {
            let result = Imap::open(&account, &password).and_then(|mut imap| {
                imap.select()?;
                let result = work(&mut imap);
                let _ = imap.ask("LOGOUT");
                result
            });
            on_app(move |app| done(app, result.map_err(Trouble::text)));
        });
    }

    fn send(&self, app: &App, to: &str, subject: &str, text: &str) {
        if self.busy.get() || text.trim().is_empty() {
            return;
        }
        let answered = match self.page.get() {
            Page::Writing(Some(uid)) | Page::Reading(uid) => self.mails.borrow().iter().find(|m| m.uid == uid).cloned(),
            _ => None,
        };
        let out = match &answered {
            Some(mail) => {
                let quoted: Vec<String> = self.bodies.borrow().get(&mail.uid).map(|b| b.lines().map(|l| format!("> {l}")).collect()).unwrap_or_default();
                let subject = if mail.subject.to_lowercase().starts_with("re:") { mail.subject.clone() } else { format!("Re: {}", mail.subject) };
                Outgoing {
                    to: mail.address.clone(),
                    subject,
                    text: format!("{}\n\n{}:\n{}\n", text.trim_end(), mail.name, quoted.join("\n")),
                    answers: (!mail.id.is_empty()).then(|| (mail.id.clone(), mail.references.clone())),
                }
            }
            None => Outgoing { to: to.trim().into(), subject: subject.trim().into(), text: text.trim_end().into(), answers: None },
        };
        let account = self.store.get().clone();
        let Some(password) = vault::read(KEY) else { return self.say(app, tr("Uygulama şifresini yeniden yaz")) };
        self.busy.set(true);
        self.say(app, tr("Gönderiliyor"));
        catalog::worker(move || {
            let result = send(&account, &password, &out);
            on_app(move |app| {
                let mail = &app.mail;
                mail.busy.set(false);
                match result {
                    Ok(()) => {
                        mail.page.set(answered.map_or(Page::None, |m| Page::Reading(m.uid)));
                        mail.say(app, tr("Gönderildi"));
                    }
                    // Yazılan yerinde kalır, yeniden denenebilir.
                    Err(why) => mail.say(app, &why),
                }
            });
        });
    }

    pub fn connect(data: &crate::PanelData) {
        data.on_mail_login(|address, password, imap, smtp| {
            crate::with_app(|app| app.mail.sign_in(app, &address, &password, &imap, &smtp));
        });
        data.on_mail_send(|to, subject, text| {
            crate::with_app(|app| app.mail.send(app, &to, &subject, &text));
        });
        data.on_mail_help(|address| {
            crate::search::open(service(&address).map_or(SERVICES[0].keys, |s| s.keys), false);
        });
    }

    pub fn act(&self, app: &App, which: usize) {
        match which {
            0 => self.page.set(Page::Writing(None)),
            1 => self.page.set(match self.page.get() {
                Page::Writing(Some(uid)) => Page::Reading(uid),
                _ => Page::None,
            }),
            2 => {
                if let Page::Reading(uid) = self.page.get() {
                    self.page.set(Page::Writing(Some(uid)));
                }
            }
            3 => return self.sign_out(app),
            _ => {
                let address = self.store.get().address.clone();
                let page = service(&address).map_or_else(|| format!("https://{}/", domain(&address)), |s| s.page.into());
                return crate::search::open(&page, false);
            }
        }
        self.say(app, "");
    }

    pub fn choose(&self, app: &App, row: usize) {
        let uid = self.mails.borrow().get(row).map(|m| m.uid);
        if let Some(uid) = uid {
            self.read(app, uid);
        }
    }

    fn draw(&self, app: &App) {
        app.cards.refresh_only(app, &[Card::Mail]);
        app.tiles.show_mail(app);
    }

    /// Kart kapanınca okunan mektup kapanır, yazılan kalır.
    pub fn leave(&self) {
        if matches!(self.page.get(), Page::Reading(_)) {
            self.page.set(Page::None);
        }
    }

    pub fn card(&self, app: &App) -> (CardState, Vec<Line>) {
        let (page, mails) = (self.page.get(), self.mails.borrow());
        let open = match page {
            Page::Reading(uid) | Page::Writing(Some(uid)) => mails.iter().find(|m| m.uid == uid),
            _ => None,
        };
        let letter = open.map(|m| MailLetter {
            name: m.name.as_str().into(),
            address: m.address.as_str().into(),
            subject: if m.subject.is_empty() { tr("Konu yok").into() } else { m.subject.as_str().into() },
            time: crate::calendar::when(m.time).into(),
            text: self.bodies.borrow().get(&m.uid).cloned().unwrap_or_default().into(),
        });
        let stage = match page {
            _ if !self.is_signed() => 0,
            Page::None => 1,
            Page::Reading(_) => 2,
            Page::Writing(_) => 3,
        };
        app.island.show_mail(stage, letter.unwrap_or_default(), self.busy.get());
        let lines = mails
            .iter()
            .map(|m| Line { detail: m.subject.as_str().into(), value: crate::calendar::when(m.time).into(), on: open.is_some_and(|o| o.uid == m.uid), warn: !m.seen, ..line("", m.name.as_str()) })
            .collect();
        let state = CardState { sub: self.store.get().address.as_str().into(), note: self.status.borrow().as_str().into(), value: -1.0, ..Default::default() };
        (state, lines)
    }
}

fn open_newest(app: &App) {
    let newest = app.mail.mails.borrow().first().map(|m| m.uid);
    app.island.open_card(app, Card::Mail, Kind::Mail);
    if let Some(uid) = newest {
        app.mail.read(app, uid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_carry_raw_pieces() {
        let raw = b"* 7 FETCH (UID 42 FLAGS (\\Seen) BODY[HEADER.FIELDS (FROM)] {70}\r\nFrom: \"Ali\" <a@b.co>\r\nSubject: =?utf-8?Q?S=C4=B1nav?=\r\nReply-To: r@b.co\r\n)\r\n* 9 EXISTS\r\n";
        let size = raw.windows(3).position(|w| w == b"\n)\r").unwrap() + 1 - raw.windows(5).position(|w| w == b"From:").unwrap();
        let raw = String::from_utf8_lossy(raw).replace("{70}", &format!("{{{size}}}"));
        let mut from = raw.as_bytes();
        let found = mail(&read_answer(&mut from).unwrap()).unwrap();
        assert_eq!((found.uid, found.name.as_str(), found.subject.as_str(), found.address.as_str(), found.seen), (42, "Ali", "Sınav", "r@b.co", true));
        assert_eq!(count(&read_answer(&mut from).unwrap().text), Some(9));
        assert!(read_answer(&mut from).is_err());
        // Uydurma bir boy belleği doldurmaz.
        assert!(read_answer(&mut &b"* 1 FETCH {4000000000}\r\n"[..]).is_err());
    }

    #[test]
    fn letters_cannot_smuggle_headers() {
        let out = Outgoing { to: "a@b.co".into(), subject: "Selam\r\nBcc: x@y.z".into(), text: "satır\n.\nson".into(), answers: Some(("<1@b>\r\nX: y".into(), "<0@b>".into())) };
        let raw = compose("ben@ornek.com", &out, UNIX_EPOCH + Duration::from_secs(1_798_196_580));
        let (headers, _) = mime::split(raw.as_bytes());
        assert!(headers.raw("bcc").is_empty() && headers.raw("x").is_empty());
        assert_eq!(headers.text("references"), "<0@b> <1@b>X: y");
        assert_eq!(headers.text("date"), "Fri, 25 Dec 2026 11:03:00 +0000");
        assert_eq!(mime::body(raw.as_bytes()).0, "satır\n.\nson");
        assert!(!raw.contains("\r\n."));
    }

    /// Beklenen her komuta hazır cevabını veren sunucu.
    fn server(script: &'static [(&'static str, &'static str)]) -> (Tls, std::thread::JoinHandle<Vec<String>>) {
        use crate::tls::Identity;
        static KEYS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let key = format!("mWT deneme posta {} {}", std::process::id(), KEYS.fetch_add(1, std::sync::atomic::Ordering::SeqCst));
        let identity = Arc::new(Identity::new("deneme", &key, None).unwrap());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let own = identity.clone();
        let talk = std::thread::spawn(move || {
            let mut tls = Tls::new(listener.accept().unwrap().0, Side::Server(&own)).unwrap();
            let mut reader = BufReader::new(tls.reader);
            let mut heard = Vec::new();
            for (expected, answer) in script {
                let mut line = String::new();
                while !expected.is_empty() {
                    line.clear();
                    assert!(reader.read_line(&mut line).unwrap() > 0, "{expected} gelmedi");
                    heard.push(line.trim_end().to_owned());
                    if line.contains(expected) {
                        break;
                    }
                }
                let tag = line.split(' ').next().unwrap_or_default();
                tls.writer.write_all(answer.replace("TAG", tag).as_bytes()).unwrap();
            }
            heard
        });
        let stream = TcpStream::connect(address).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        let tls = Tls::new(stream, Side::Client(&identity)).unwrap();
        crate::tls::forget_key(&key);
        (tls, talk)
    }

    #[test]
    fn the_inbox_is_read_and_waited_on() {
        let (tls, talk) = server(&[
            ("", "* OK hazır\r\n"),
            ("LOGIN \"a@b.co\" \"gizli\\\"li\"", "TAG OK\r\n"),
            ("SELECT INBOX", "* 2 EXISTS\r\n* FLAGS (\\Seen)\r\nTAG OK\r\n"),
            ("FETCH 1:*", "* 1 FETCH (UID 5 FLAGS () BODY[HEADER.FIELDS (FROM)] {25}\r\nFrom: A <a@x.co>\r\n\r\n\r\n\r\n)\r\n* 2 FETCH (UID 9 FLAGS (\\Seen) BODY[HEADER.FIELDS (FROM)] {25}\r\nFrom: B <b@x.co>\r\n\r\n\r\n\r\n)\r\nTAG OK\r\n"),
            ("IDLE", "+ bekle\r\n* 3 EXISTS\r\n"),
            ("DONE", "s4 OK\r\n"),
            ("LOGOUT", "TAG NO olmaz\r\n"),
        ]);
        let mut imap = Imap::greet(tls, &account("a@b.co"), "gizli\"li").map_err(Trouble::text).unwrap();
        assert_eq!(imap.select().map_err(Trouble::text), Ok(2));
        let mails = imap.list(2).map_err(Trouble::text).unwrap();
        assert_eq!(mails.iter().map(|m| (m.uid, m.name.as_str(), m.seen)).collect::<Vec<_>>(), [(9, "B", true), (5, "A", false)]);
        imap.wait().map_err(Trouble::text).unwrap();
        assert!(matches!(imap.ask("LOGOUT"), Err(Trouble::Refused(why)) if why == "olmaz"));
        talk.join().unwrap();
    }

    #[test]
    fn a_letter_is_delivered() {
        let (tls, talk) = server(&[
            ("", "220 hazır\r\n"),
            ("EHLO", "250-x\r\n250 AUTH PLAIN\r\n"),
            ("AUTH PLAIN AGFAYi5jbwBnaXpsaQ==", "235 tamam\r\n"),
            ("MAIL FROM:<a@b.co>", "250 ok\r\n"),
            ("RCPT TO:<c@d.co>", "250 ok\r\n"),
            ("DATA", "354 yaz\r\n"),
            ("c2VsYW0=", ""),
            (".", "250 ok\r\n"),
            ("QUIT", "221 hoşça kal\r\n"),
        ]);
        let out = Outgoing { to: "c@d.co".into(), subject: "Konu".into(), text: "selam".into(), answers: None };
        assert_eq!(deliver(tls, true, &account("a@b.co"), "gizli", &out), Ok(()));
        assert!(talk.join().unwrap().contains(&"Subject: Konu".into()));
    }

    #[test]
    fn servers_are_known_or_guessed() {
        assert_eq!(account("a@gmail.com").imap, "imap.gmail.com");
        assert_eq!(account("a@Ornek.com.tr").smtp, "smtp.ornek.com.tr");
        assert_eq!(quote("a\"b\\c"), "\"a\\\"b\\\\c\"");
    }

    #[test]
    fn servers_speak_in_several_lines() {
        assert!(reply(&mut &b"250-a\r\n250-b\r\n250 c\r\n"[..], '2').is_ok());
        assert_eq!(reply(&mut &b"535 5.7.8 no\r\n"[..], '2'), Err("535 5.7.8 no".into()));
        assert!(reply(&mut &b""[..], '2').is_err());
    }
}
