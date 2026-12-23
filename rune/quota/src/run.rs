//! Runs one of the tools with no window, bounded time and bounded output, and ends whatever it
//! started. Output stays in memory just long enough to be parsed.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Why;
use crate::group::Group;

const OUTPUT_MAX: u64 = 1024 * 1024;
const CLOSE: Duration = Duration::from_secs(2);

pub struct Program<'a> {
    pub path: &'a Path,
    /// The `PATH` the tool runs with; npm's `codex` needs `node` from it.
    pub search: &'a std::ffi::OsStr,
    /// Where it runs: Work Time's own folder, so no project's settings apply.
    pub dir: &'a Path,
    /// Whether the person still has the tool switched on.
    pub wanted: &'a dyn Fn() -> bool,
}

impl Program<'_> {
    fn go_on(&self, by: Instant) -> Result<(), Why> {
        if !(self.wanted)() {
            Err(Why::NotChecked)
        } else if Instant::now() >= by {
            Err(Why::TimedOut)
        } else {
            Ok(())
        }
    }
}

pub struct Output {
    pub ok: bool,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

/// Ends the tool and everything it started when dropped, whichever of them is still there.
struct Running {
    child: Child,
    group: Group,
    over: bool,
}

impl Running {
    /// Waits for the tool to exit, then ends anything it left behind.
    fn ended(&mut self, p: &Program, by: Instant) -> Result<bool, Why> {
        while !self.group.exited(&mut self.child) {
            p.go_on(by)?;
            std::thread::sleep(Duration::from_millis(20));
        }
        self.group.end();
        self.over = true;
        self.child
            .wait()
            .map(|s| s.success())
            .map_err(|_| Why::Unreadable)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // Once it is reaped, the tool's number may be someone else's.
        if self.over {
            return;
        }
        self.group.end();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start(p: &Program, args: &[&str], stdin: Stdio, stderr: Stdio) -> Result<Running, Why> {
    if !(p.wanted)() {
        return Err(Why::NotChecked);
    }
    let mut c = Command::new(p.path);
    c.args(args)
        .env("PATH", p.search)
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .current_dir(p.dir)
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(stderr);
    let (child, group) = Group::start(&mut c).map_err(|_| Why::Unreadable)?;
    Ok(Running {
        child,
        group,
        over: false,
    })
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
    let mut tool = start(p, args, Stdio::null(), Stdio::piped())?;
    let out = tool.child.stdout.take().map(collect);
    let err = tool.child.stderr.take().map(collect);
    let ok = tool.ended(p, by)?;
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
    let mut tool = start(p, &["app-server"], Stdio::piped(), Stdio::null())?;
    let (stdin, stdout) = (tool.child.stdin.take(), tool.child.stdout.take());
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
        p.go_on(by)?;
        match answers.recv_timeout(Duration::from_millis(50)) {
            Ok(mut v) if v["id"] == id => {
                return Ok(match v.get("error") {
                    Some(e) => Err(e["message"].as_str().unwrap_or_default().to_string()),
                    None => Ok(v["result"].take()),
                });
            }
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(Why::Unreadable),
        }
    };
    let mut say = |v: Value| {
        p.go_on(by)?;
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
    let _ = tool.ended(p, Instant::now() + CLOSE);
    Ok(result)
}
