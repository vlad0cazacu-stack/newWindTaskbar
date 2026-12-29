//! Yapay zekâ programlarının kullanım limitleri. Her sayı programın kendisine
//! sorulur: Claude Code, Codex ve Antigravity kendi girişleriyle cevap verir.
//! mWT onların anahtarlarını okumaz, ayarlarına dokunmaz; sormak limitten yemez.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::{CREATE_NEW_CONSOLE, CREATE_NO_WINDOW};
use windows::core::{Owned, PCWSTR};

use crate::games::minute;
use crate::lang::tr;

/// Programlar internete kendileri çıkar; cevap en çok bu kadar beklenir.
const PATIENCE: Duration = Duration::from_secs(25);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Claude,
    Codex,
    Antigravity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    Hours(i64),
    Week,
    Days(i64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub span: Span,
    /// Dolan kısmı, 0 ile 1 arası.
    pub used: f32,
    /// Sıfırlanacağı an, 1970'ten beri dakika; bilinmiyorsa boş.
    pub resets: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Girişi yok ya da hesabın limiti olmayan bir türden.
    SignedOut,
    Silent,
}

/// Bu bilgisayarda kurulu bir program ve söyledikleri.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub tool: Tool,
    pub limits: Result<Vec<Limit>, Problem>,
}

impl Tool {
    const ALL: [Self; 3] = [Self::Claude, Self::Codex, Self::Antigravity];

    pub fn name(self) -> &'static str {
        ["Claude Code", "Codex", "Antigravity"][self as usize]
    }

    /// Bardaki dar yer için.
    pub fn short(self) -> &'static str {
        ["Claude", "Codex", "Antigravity"][self as usize]
    }

    fn exe(self) -> Option<PathBuf> {
        let folder = |variable: &str, rest: &str| Some(PathBuf::from(std::env::var_os(variable)?).join(rest));
        match self {
            Self::Claude => folder("USERPROFILE", ".local\\bin\\claude.exe").filter(|exe| exe.is_file()).or_else(|| on_path("claude")),
            // Masaüstü uygulaması her sürümü ayrı bir klasöre koyar.
            Self::Codex => folder("LOCALAPPDATA", "OpenAI\\Codex\\bin").and_then(|bin| newest(&bin, "codex.exe")).or_else(|| on_path("codex")),
            Self::Antigravity => folder("LOCALAPPDATA", "Microsoft\\WinGet\\Links\\agy.exe").filter(|exe| exe.is_file()).or_else(|| on_path("agy")),
        }
    }

    fn ask(self, exe: &Path) -> Result<Vec<Limit>, Problem> {
        match self {
            Self::Claude => {
                // Kullanıcının kancaları ve sunucuları bu soru için çalışmasın, geçmişe de yazılmasın.
                let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--setting-sources", "", "--strict-mcp-config", "--no-session-persistence"];
                let question = json!({"type": "control_request", "request_id": "1", "request": {"subtype": "get_usage", "skip_behaviors": true}});
                let answer = talk(exe, &args, &[question], |line| line["type"] == "control_response")?;
                let signed_in = answer["response"]["response"]["subscription_type"].is_string();
                claude(&answer).ok_or(if signed_in { Problem::Silent } else { Problem::SignedOut })
            }
            Self::Codex => {
                let hello = json!({"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "mwt", "version": env!("CARGO_PKG_VERSION")}}});
                let questions = [hello, json!({"method": "initialized"}), json!({"id": 2, "method": "account/rateLimits/read"})];
                let answer = talk(exe, &["app-server"], &questions, |line| line["id"] == 2)?;
                codex(&answer).ok_or_else(|| reason(&answer["error"]["message"]))
            }
            Self::Antigravity => {
                let answer = talk(exe, &["usage", "--json"], &[], |line| line["status"].is_string())?;
                antigravity(&answer).ok_or_else(|| reason(&answer))
            }
        }
    }

    /// Giriş için programın kendi komutu; parola yalnızca ona yazılır.
    pub fn sign_in(self) -> std::io::Result<()> {
        let exe = self.exe().ok_or(std::io::ErrorKind::NotFound)?;
        let words = ["auth login", "login", "login"][self as usize];
        let line = format!("/d /s /k \"\"{}\" {words}\"", exe.display());
        let home = std::env::var_os("USERPROFILE").unwrap_or_else(|| std::env::temp_dir().into());
        Command::new("cmd.exe").raw_arg(line).current_dir(home).creation_flags(CREATE_NEW_CONSOLE.0).spawn().map(drop)
    }
}

impl Report {
    /// Dolmaya en yakın olanı.
    pub fn fullest(&self) -> Option<&Limit> {
        self.limits.as_ref().ok()?.iter().max_by(|a, b| a.used.total_cmp(&b.used))
    }

    /// Süresi dolan limit sıfırlanmıştır, eski oranı gösterilmez.
    pub fn at(mut self, now: i64) -> Self {
        for limit in self.limits.iter_mut().flatten() {
            if limit.resets.is_some_and(|at| at <= now) {
                *limit = Limit { used: 0.0, resets: None, ..*limit };
            }
        }
        self
    }
}

impl Limit {
    pub fn percent(&self) -> i32 {
        (self.used * 100.0).round() as i32
    }

    pub fn is_low(&self) -> bool {
        self.used >= 0.9
    }
}

impl Span {
    pub fn text(self) -> String {
        match self {
            Self::Hours(n) => trf!("{} saatlik limit", n),
            Self::Week => tr("Haftalık limit").into(),
            Self::Days(n) => trf!("{} günlük limit", n),
        }
    }

    fn of_minutes(minutes: i64) -> Self {
        match minutes {
            10_080 => Self::Week,
            m if m < 1440 => Self::Hours((m as f64 / 60.0).round().max(1.0) as i64),
            m => Self::Days((m as f64 / 1440.0).round() as i64),
        }
    }
}

/// Kurulu olanların hepsine aynı anda sorar. Bekletir, ayrı iş parçacığından çağrılmalı.
pub fn ask() -> Vec<Report> {
    std::thread::scope(|scope| {
        let found = Tool::ALL.into_iter().filter_map(|tool| Some((tool, tool.exe()?)));
        let asked: Vec<_> = found.map(|(tool, exe)| (tool, scope.spawn(move || tool.ask(&exe)))).collect();
        asked.into_iter().map(|(tool, answer)| Report { tool, limits: answer.join().unwrap_or(Err(Problem::Silent)) }).collect()
    })
}

fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    // npm ile kurulanlar bir komut dosyasıdır.
    std::env::split_paths(&path).filter(|dir| dir.is_absolute()).flat_map(|dir| ["exe", "cmd"].map(|kind| dir.join(name).with_extension(kind))).find(|exe| exe.is_file())
}

fn newest(dir: &Path, name: &str) -> Option<PathBuf> {
    let made = |exe: &PathBuf| exe.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    std::fs::read_dir(dir).ok()?.flatten().map(|entry| entry.path().join(name)).filter(|exe| exe.is_file()).max_by_key(made)
}

/// Cevap gelince ya da vazgeçilince program ve onun açtıkları açık kalmaz.
struct Running(Child, Option<Owned<HANDLE>>);

impl Running {
    fn new(child: Child) -> Self {
        let job = fenced(&child).inspect_err(|e| crate::log(&format!("alt programlar izlenemiyor: {e}"))).ok();
        Self(child, job)
    }
}

/// Kapanınca içindeki her programı kapatan bir iş nesnesi.
fn fenced(child: &Child) -> windows::core::Result<Owned<HANDLE>> {
    unsafe {
        let job = Owned::new(CreateJobObjectW(None, PCWSTR::null())?);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(*job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32)?;
        AssignProcessToJobObject(*job, HANDLE(child.as_raw_handle()))?;
        Ok(job)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.1.take();
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Programa satır satır JSON gönderir, beklenen satırı döner.
fn talk(exe: &Path, args: &[&str], questions: &[Value], wanted: impl Fn(&Value) -> bool + Send + 'static) -> Result<Value, Problem> {
    let mut command = Command::new(exe);
    command.args(args).current_dir(std::env::temp_dir()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0);
    let failed = |e: std::io::Error| {
        crate::log(&format!("limit sorulamadı ({}): {e}", exe.file_name().unwrap_or_default().display()));
        Problem::Silent
    };
    let mut running = Running::new(command.spawn().map_err(failed)?);
    // Girişi kapanan program cevap vermeden çıkabiliyor; soru varken açık tutulur.
    let mut input = running.0.stdin.take().filter(|_| !questions.is_empty());
    if let Some(input) = &mut input {
        let text: String = questions.iter().map(|q| format!("{q}\n")).collect();
        input.write_all(text.as_bytes()).map_err(failed)?;
    }
    let output = running.0.stdout.take().ok_or(Problem::Silent)?;
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let lines = BufReader::new(output.take(4 << 20)).lines().map_while(Result::ok);
        let answer = lines.filter_map(|line| serde_json::from_str::<Value>(&line).ok()).find(|line| wanted(line));
        let _ = send.send(answer);
    });
    receive.recv_timeout(PATIENCE).ok().flatten().ok_or(Problem::Silent)
}

/// Girişi olmayan da hata döner, internete çıkamayan da.
fn reason(error: &Value) -> Problem {
    let text = error.to_string().to_lowercase();
    if ["auth", "sign in", "log in", "login"].iter().any(|word| text.contains(word)) { Problem::SignedOut } else { Problem::Silent }
}

fn claude(answer: &Value) -> Option<Vec<Limit>> {
    let limits = &answer["response"]["response"]["rate_limits"];
    let read = |key: &str, span| {
        let used = limits[key]["utilization"].as_f64()?.clamp(0.0, 100.0) as f32 / 100.0;
        Some(Limit { span, used, resets: minute(&limits[key]["resets_at"]) })
    };
    some([read("five_hour", Span::Hours(5)), read("seven_day", Span::Week)])
}

fn codex(answer: &Value) -> Option<Vec<Limit>> {
    let limits = &answer["result"]["rateLimits"];
    some(["primary", "secondary"].map(|key| {
        let window = &limits[key];
        let used = window["usedPercent"].as_f64()?.clamp(0.0, 100.0) as f32 / 100.0;
        Some(Limit { span: Span::of_minutes(window["windowDurationMins"].as_i64()?), used, resets: window["resetsAt"].as_i64().map(|s| s / 60) })
    }))
}

fn antigravity(answer: &Value) -> Option<Vec<Limit>> {
    let groups = answer["command"]["data"]["groups"].as_array()?;
    let mut found: Vec<Limit> = Vec::new();
    for bucket in groups.iter().flat_map(|g| g["buckets"].as_array().into_iter().flatten()) {
        let span = match bucket["window"].as_str() {
            Some("5h") => Span::Hours(5),
            Some("weekly") => Span::Week,
            _ => continue,
        };
        let Some(left) = bucket["remaining_fraction"].as_f64() else { continue };
        let limit = Limit { span, used: 1.0 - left.clamp(0.0, 1.0) as f32, resets: minute(&bucket["reset_time"]) };
        // Model gruplarının limiti ayrı olabilir; dolmaya en yakını yazılır.
        match found.iter_mut().find(|l| l.span == span) {
            Some(known) if known.used < limit.used => *known = limit,
            Some(_) => {}
            None => found.push(limit),
        }
    }
    found.sort_by_key(|l| l.span == Span::Week);
    (!found.is_empty()).then_some(found)
}

fn some<const N: usize>(limits: [Option<Limit>; N]) -> Option<Vec<Limit>> {
    let found: Vec<Limit> = limits.into_iter().flatten().collect();
    (!found.is_empty()).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_program_is_understood() {
        let window = |used, at| json!({"utilization": used, "resets_at": at});
        let body = |limits: Value| json!({"type": "control_response", "response": {"response": {"rate_limits": limits}}});
        let all = claude(&body(json!({"five_hour": window(9.0, "1970-01-02T00:30:00.000Z"), "seven_day": window(90.0, "1970-01-03T00:00:00Z")}))).unwrap();
        assert_eq!((all[0].span, all[0].percent(), all[0].resets, all[1].is_low()), (Span::Hours(5), 9, Some(1470), true));
        assert_eq!(claude(&body(Value::Null)), None);

        let body = json!({"id": 2, "result": {"rateLimits": {"primary": {"usedPercent": 12, "windowDurationMins": 300, "resetsAt": 6000}, "secondary": {"usedPercent": 40, "windowDurationMins": 10080, "resetsAt": null}}}});
        let all = codex(&body).unwrap();
        assert_eq!((all[0].span, all[0].percent(), all[0].resets), (Span::Hours(5), 12, Some(100)));
        assert_eq!((all[1].span, all[1].resets), (Span::Week, None));
        assert_eq!(codex(&json!({"id": 2, "error": {}})), None);
        assert_eq!(reason(&json!("codex account authentication required to read rate limits")), Problem::SignedOut);
        assert_eq!(reason(&json!("error sending request")), Problem::Silent);
        assert_eq!(Span::of_minutes(43_200), Span::Days(30));

        let bucket = |window, left| json!({"window": window, "remaining_fraction": left, "reset_time": "1970-01-01T05:00:00Z"});
        let body = json!({"status": "SUCCESS", "command": {"data": {"groups": [{"buckets": [bucket("weekly", 0.75), bucket("5h", 1.0)]}, {"buckets": [bucket("5h", 0.5), bucket("daily", 0.0)]}]}}});
        let all = antigravity(&body).unwrap();
        assert_eq!(all.iter().map(|l| (l.span, l.percent())).collect::<Vec<_>>(), [(Span::Hours(5), 50), (Span::Week, 25)]);
        assert_eq!(antigravity(&json!({"status": "ERROR"})), None);
    }

    #[test]
    fn a_limit_whose_time_is_up_is_empty_again() {
        let limits = Ok(vec![Limit { span: Span::Hours(5), used: 0.8, resets: Some(100) }, Limit { span: Span::Week, used: 0.3, resets: Some(900) }]);
        let report = Report { tool: Tool::Claude, limits }.at(100);
        assert_eq!(report.fullest().map(|l| (l.span, l.percent())), Some((Span::Week, 30)));
        assert_eq!(report.limits.unwrap()[0].percent(), 0);
    }

    #[test]
    #[ignore = "kurulu programlara sorar"]
    fn the_installed_programs_answer() {
        let started = std::time::Instant::now();
        for report in ask() {
            println!("{:?}", report);
        }
        println!("{:?}", started.elapsed());
    }
}
