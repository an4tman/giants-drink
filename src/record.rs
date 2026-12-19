//! Run recording: one folder per run with a header, the shell output as an asciicast
//! and a timestamped event log.
//!
//! Writing happens on a separate thread fed by a channel, so recording never blocks the UI.

use std::{
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, RecvTimeoutError, Sender},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use serde_json::{Value, json};

/// The build's git commit, from build.rs.
pub const GIT_COMMIT: &str = env!("GIANTS_DRINK_GIT_COMMIT");

#[derive(Serialize)]
pub struct Meta {
    pub start_time: String,
    pub start_unix: u64,
    pub model: String,
    pub prompt_variant: String,
    pub system_prompt: String,
    pub git_commit: String,
    pub terminal: Size,
    pub image: String,
    pub jane_enabled: bool,
    pub version: String,
}

#[derive(Serialize)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

enum Msg {
    Event(f64, String, Value),
    Output(f64, Vec<u8>),
    Resize(f64, u16, u16),
    Finish(Sender<()>),
}

/// A handle to the run's recording. Cheap to clone; does nothing when recording is off.
#[derive(Clone)]
pub struct Recorder {
    start: Instant,
    tx: Option<Sender<Msg>>,
}

/// Seconds since the start, rounded to the millisecond.
fn seconds(d: Duration) -> f64 {
    (d.as_secs_f64() * 1000.0).round() / 1000.0
}

impl Recorder {
    pub fn disabled() -> Self {
        Self { start: Instant::now(), tx: None }
    }

    /// Opens a new run folder and starts the writer thread. Returns the folder, or `None` when
    /// recording is turned off.
    pub fn start(meta: &Meta) -> std::io::Result<(Self, Option<PathBuf>)> {
        if std::env::var_os("GIANTS_DRINK_NO_RECORD").is_some_and(|v| v != "0" && !v.is_empty()) {
            return Ok((Self::disabled(), None));
        }
        let start = Instant::now();
        let dir = new_run_dir(&runs_dir(), &run_dir_name())?;
        std::fs::write(dir.join("meta.json"), serde_json::to_string_pretty(meta)? + "\n")?;
        let mut cast = BufWriter::new(File::create(dir.join("screen.cast"))?);
        writeln!(cast, "{}", cast_header(meta.terminal.cols, meta.terminal.rows, meta.start_unix))?;
        let events = BufWriter::new(File::create(dir.join("events.jsonl"))?);

        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("recorder".into())
            .spawn(move || writer(rx, cast, events))?;
        Ok((Self { start, tx: Some(tx) }, Some(dir)))
    }

    pub fn now(&self) -> f64 {
        seconds(self.start.elapsed())
    }

    /// One line of events.jsonl: `{"t":..,"type":kind, ..fields}`. `fields` must be an object.
    pub fn event(&self, kind: &str, fields: Value) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Event(self.now(), kind.to_string(), fields));
        }
    }

    /// Raw shell output, for the asciicast.
    pub fn output(&self, bytes: &[u8]) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Output(self.now(), bytes.to_vec()));
        }
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        if let Some(tx) = &self.tx {
            let t = self.now();
            let _ = tx.send(Msg::Resize(t, cols, rows));
            let _ = tx.send(Msg::Event(t, "resize".into(), json!({ "cols": cols, "rows": rows })));
        }
    }

    /// Records the end of the session and waits (briefly) until everything is on disk.
    pub fn finish(&self, reason: &str) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Event(self.now(), "session_end".into(), json!({ "reason": reason })));
            let (done_tx, done_rx) = mpsc::channel();
            if tx.send(Msg::Finish(done_tx)).is_ok() {
                let _ = done_rx.recv_timeout(Duration::from_secs(3));
            }
        }
    }
}

fn writer(rx: mpsc::Receiver<Msg>, mut cast: BufWriter<File>, mut events: BufWriter<File>) {
    let mut pending = Vec::new(); // a UTF-8 character split across reads
    loop {
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(Msg::Event(t, kind, fields)) => {
                let _ = writeln!(events, "{}", event_line(t, &kind, fields));
            }
            Ok(Msg::Output(t, bytes)) => {
                pending.extend_from_slice(&bytes);
                let text = take_utf8(&mut pending);
                if !text.is_empty() {
                    let _ = writeln!(cast, "{}", json!([t, "o", text]));
                }
            }
            Ok(Msg::Resize(t, cols, rows)) => {
                let _ = writeln!(cast, "{}", json!([t, "r", format!("{cols}x{rows}")]));
            }
            Ok(Msg::Finish(done)) => {
                let _ = cast.flush();
                let _ = events.flush();
                let _ = done.send(());
            }
            Err(RecvTimeoutError::Timeout) => {
                let _ = cast.flush();
                let _ = events.flush();
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = cast.flush();
    let _ = events.flush();
}

/// `{"t":1.234,"type":"key", ...fields}` with `t` and `type` first, for readability.
pub fn event_line(t: f64, kind: &str, fields: Value) -> String {
    let head = format!("{{\"t\":{},\"type\":{}", json!(t), json!(kind));
    match fields {
        Value::Object(map) if !map.is_empty() => {
            let body = Value::Object(map).to_string();
            format!("{head},{}", &body[1..])
        }
        Value::Object(_) | Value::Null => format!("{head}}}"),
        other => format!("{head},\"value\":{other}}}"),
    }
}

pub fn cast_header(cols: u16, rows: u16, timestamp: u64) -> String {
    json!({
        "version": 2,
        "width": cols,
        "height": rows,
        "timestamp": timestamp,
        "title": "Giant's Drink",
        "env": { "TERM": "xterm-256color", "SHELL": "/bin/bash" },
    })
    .to_string()
}

/// Takes the complete UTF-8 text from the front of `pending`, leaving an incomplete trailing
/// character for the next read. Invalid bytes become U+FFFD.
pub fn take_utf8(pending: &mut Vec<u8>) -> String {
    let mut out = String::new();
    let mut rest: &[u8] = pending;
    loop {
        match std::str::from_utf8(rest) {
            Ok(text) => {
                out.push_str(text);
                rest = &[];
                break;
            }
            Err(error) => {
                let (good, after) = rest.split_at(error.valid_up_to());
                out.push_str(std::str::from_utf8(good).expect("valid prefix"));
                match error.error_len() {
                    None => {
                        rest = after; // incomplete: keep for later
                        break;
                    }
                    Some(bad) => {
                        out.push('\u{FFFD}');
                        rest = &after[bad..];
                    }
                }
            }
        }
    }
    let keep = rest.to_vec();
    *pending = keep;
    out
}

/// `$GIANTS_DRINK_RUNS`, else `<data dir>/giants-drink/runs`.
pub fn runs_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("GIANTS_DRINK_RUNS").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share")
        });
    data.join("giants-drink").join("runs")
}

/// Creates `<runs>/<name>`, adding `-2`, `-3`... if two runs start in the same second.
fn new_run_dir(runs: &Path, name: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(runs)?;
    for n in 1..100 {
        let dir = if n == 1 { runs.join(name) } else { runs.join(format!("{name}-{n}")) };
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::other("too many runs started this second"))
}

/// Local wall-clock time, broken down.
pub struct LocalTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// Seconds east of UTC.
    pub offset: i64,
}

pub fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn local_time(unix: u64) -> LocalTime {
    let time = unix as libc::time_t;
    // SAFETY: localtime_r writes only into the `tm` we pass and is thread-safe.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&time, &mut tm);
        tm
    };
    LocalTime {
        year: tm.tm_year + 1900,
        month: (tm.tm_mon + 1) as u32,
        day: tm.tm_mday as u32,
        hour: tm.tm_hour as u32,
        minute: tm.tm_min as u32,
        second: tm.tm_sec as u32,
        offset: tm.tm_gmtoff as i64,
    }
}

impl LocalTime {
    /// `YYYYMMDD-HHMMSS`
    pub fn folder_name(&self) -> String {
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }

    /// ISO 8601 with offset, e.g. `2026-12-19T16:33:05+01:00`.
    pub fn iso(&self) -> String {
        let sign = if self.offset < 0 { '-' } else { '+' };
        let off = self.offset.abs();
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{sign}{:02}:{:02}",
            self.year,
            self.month,
            self.day,
            self.hour,
            self.minute,
            self.second,
            off / 3600,
            off % 3600 / 60
        )
    }
}

fn run_dir_name() -> String {
    local_time(unix_now()).folder_name()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_lines_put_time_and_type_first() {
        let line = event_line(1.5, "key", json!({ "name": "Ctrl+C", "bytes": "\u{3}" }));
        assert!(line.starts_with(r#"{"t":1.5,"type":"key","#), "{line}");
        let parsed: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(parsed["name"], "Ctrl+C");
        assert_eq!(parsed["bytes"], "\u{3}");
        assert_eq!(parsed["type"], "key");

        assert_eq!(event_line(0.0, "x", json!({})), r#"{"t":0.0,"type":"x"}"#);
        assert_eq!(event_line(2.0, "x", Value::Null), r#"{"t":2.0,"type":"x"}"#);
        let odd: Value = serde_json::from_str(&event_line(2.0, "x", json!(7))).unwrap();
        assert_eq!(odd["value"], 7);
        assert!(!event_line(3.0, "say", json!({ "text": "a\nb" })).contains('\n'));
    }

    #[test]
    fn asciicast_header_and_events() {
        let header: Value = serde_json::from_str(&cast_header(100, 30, 1_700_000_000)).unwrap();
        assert_eq!(header["version"], 2);
        assert_eq!(header["width"], 100);
        assert_eq!(header["height"], 30);
        assert_eq!(header["timestamp"], 1_700_000_000u64);
        assert_eq!(json!([0.25, "o", "\u{1b}[1mhi"]).to_string(), r#"[0.25,"o","\u001b[1mhi"]"#);
    }

    #[test]
    fn utf8_split_across_reads_is_rejoined() {
        let bytes = "é→x".as_bytes();
        let mut pending = bytes[..1].to_vec();
        assert_eq!(take_utf8(&mut pending), "");
        assert_eq!(pending, &bytes[..1]);
        pending.extend_from_slice(&bytes[1..3]);
        assert_eq!(take_utf8(&mut pending), "é");
        pending.extend_from_slice(&bytes[3..]);
        assert_eq!(take_utf8(&mut pending), "→x");
        assert!(pending.is_empty());

        let mut bad = vec![b'a', 0xff, b'b'];
        assert_eq!(take_utf8(&mut bad), "a\u{FFFD}b");
    }

    #[test]
    fn times_and_folder_names() {
        let t = LocalTime { year: 2026, month: 12, day: 9, hour: 7, minute: 5, second: 3, offset: -5 * 3600 - 1800 };
        assert_eq!(t.folder_name(), "20261209-070503");
        assert_eq!(t.iso(), "2026-12-09T07:05:03-05:30");
        assert_eq!(seconds(Duration::from_micros(1_234_567)), 1.235);
    }

    #[test]
    fn writes_a_run_folder() {
        let runs = std::env::temp_dir().join(format!("gd-record-test-{}", std::process::id()));
        let a = new_run_dir(&runs, "20260101-000000").unwrap();
        let b = new_run_dir(&runs, "20260101-000000").unwrap();
        assert!(a.ends_with("20260101-000000"));
        assert!(b.ends_with("20260101-000000-2"));

        let cast = BufWriter::new(File::create(a.join("screen.cast")).unwrap());
        let events = BufWriter::new(File::create(a.join("events.jsonl")).unwrap());
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::spawn(move || writer(rx, cast, events));
        tx.send(Msg::Output(0.1, vec![b'h', 0xc3])).unwrap();
        tx.send(Msg::Output(0.2, vec![0xa9])).unwrap();
        tx.send(Msg::Resize(0.3, 80, 24)).unwrap();
        tx.send(Msg::Event(0.4, "say".into(), json!({ "text": "hi" }))).unwrap();
        drop(tx);
        thread.join().unwrap();

        let cast = std::fs::read_to_string(a.join("screen.cast")).unwrap();
        assert_eq!(cast, "[0.1,\"o\",\"h\"]\n[0.2,\"o\",\"é\"]\n[0.3,\"r\",\"80x24\"]\n");
        let events = std::fs::read_to_string(a.join("events.jsonl")).unwrap();
        assert_eq!(events, "{\"t\":0.4,\"type\":\"say\",\"text\":\"hi\"}\n");
        let _ = std::fs::remove_dir_all(&runs);
    }
}
