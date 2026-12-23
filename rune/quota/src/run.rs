//! Runs one of the tools with no window, bounded time and bounded output, and ends whatever it
//! started. Output stays in memory just long enough to be parsed.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Why;

const OUTPUT_MAX: u64 = 1024 * 1024;
const CLOSE: Duration = Duration::from_secs(2);

pub struct Program<'a> {
    pub path: &'a Path,
    /// The `PATH` the tool runs with; npm's `codex` needs `node` from it.
    pub search: &'a std::ffi::OsStr,
    /// Where it runs: Work Time's own folder, so no project's settings apply.
    pub dir: &'a Path,
}

pub struct Output {
    pub ok: bool,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

/// Ends the tool and everything it started when dropped.
struct Running(Child);

impl Running {
    fn ended(&mut self, by: Instant) -> Option<bool> {
        loop {
            match self.0.try_wait() {
                Ok(Some(status)) => return Some(status.success()),
                Ok(None) if Instant::now() < by => std::thread::sleep(Duration::from_millis(20)),
                _ => return None,
            }
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(Some(_))) {
            return;
        }
        let id = self.0.id();
        let mut end = if cfg!(windows) {
            let mut c = Command::new("taskkill");
            c.args(["/T", "/F", "/PID", &id.to_string()]);
            c
        } else {
            let mut c = Command::new("kill");
            c.args(["-KILL", "--", &format!("-{id}")]);
            c
        };
        quiet(&mut end);
        let _ = end
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(windows)]
fn quiet(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    c.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn quiet(_: &mut Command) {}

fn command(p: &Program, args: &[&str]) -> Command {
    let mut c = Command::new(p.path);
    c.args(args)
        .env("PATH", p.search)
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .current_dir(p.dir);
    quiet(&mut c);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    c
}

fn collect(from: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut all = Vec::new();
        let _ = from.take(OUTPUT_MAX + 1).read_to_end(&mut all);
        let _ = tx.send(all);
    });
    rx
}

/// Runs a command that answers and exits.
pub fn once(p: &Program, args: &[&str], limit: Duration) -> Result<Output, Why> {
    let by = Instant::now() + limit;
    let mut child = command(p, args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| Why::Unreadable)?;
    let out = child.stdout.take().map(collect);
    let err = child.stderr.take().map(collect);
    let mut child = Running(child);
    let ok = child.ended(by).ok_or(Why::TimedOut)?;
    let read = |rx: Option<Receiver<Vec<u8>>>| {
        rx.and_then(|rx| rx.recv_timeout(CLOSE).ok())
            .filter(|b| b.len() as u64 <= OUTPUT_MAX)
            .ok_or(Why::Unreadable)
    };
    Ok(Output {
        ok,
        stdout: read(out)?,
        stderr: String::from_utf8_lossy(&read(err)?).into_owned(),
    })
}

/// Asks `codex app-server` one question over its JSON lines and closes it. `Ok(Err)` is the
/// server's own error message, for classifying only.
pub fn ask_codex(p: &Program, method: &str, limit: Duration) -> Result<Result<Value, String>, Why> {
    let by = Instant::now() + limit;
    let mut child = command(p, &["app-server"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Why::Unreadable)?;
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    let mut child = Running(child);
    let (Some(mut stdin), Some(stdout)) = (stdin, stdout) else {
        return Err(Why::Unreadable);
    };
    let (tx, answers) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout.take(OUTPUT_MAX)).lines() {
            let Ok(line) = line else { return };
            if let Ok(v) = serde_json::from_str::<Value>(&line)
                && v.get("method").is_none()
                && tx.send(v).is_err()
            {
                return;
            }
        }
    });
    let answer = |id: u64| loop {
        let left = by.saturating_duration_since(Instant::now());
        match answers.recv_timeout(left) {
            Ok(mut v) if v["id"] == id => {
                return Ok(match v.get("error") {
                    Some(e) => Err(e["message"].as_str().unwrap_or_default().to_string()),
                    None => Ok(v["result"].take()),
                });
            }
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => return Err(Why::TimedOut),
            Err(RecvTimeoutError::Disconnected) => return Err(Why::Unreadable),
        }
    };
    let mut say = |v: Value| {
        writeln!(stdin, "{v}")
            .and_then(|()| stdin.flush())
            .map_err(|_| Why::Unreadable)
    };
    say(
        json!({"method": "initialize", "id": 0, "params": {"clientInfo": {
            "name": "work_time", "title": "Work Time", "version": env!("CARGO_PKG_VERSION"),
        }}}),
    )?;
    if answer(0)?.is_err() {
        return Err(Why::Unreadable);
    }
    say(json!({"method": "initialized"}))?;
    say(json!({"method": method, "id": 1}))?;
    let result = answer(1)?;
    drop(stdin);
    child.ended(Instant::now() + CLOSE);
    Ok(result)
}
