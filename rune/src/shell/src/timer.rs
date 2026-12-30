//! The one timer owner. A [`TimerService`] thread holds the profile's [`Engine`], ticks it once a
//! second, and is the only place any surface (main window, tray, mini window, sleep/wake) changes
//! it. Every change runs through one funnel: run the command, take its snapshot, hand the
//! claimed alerts to the notification adapter and record what it did, then publish the snapshot to
//! the windows and the tray. Blocking SQLite work never runs on the UI thread.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use work_time_core::commands::{self, Outcome};
use work_time_core::engine::Engine;
use work_time_core::mini::{PrimaryAction, run_primary};
use work_time_core::model::{Alert, CmdResult, CommandError, Phase, Snapshot};

use crate::desktop::Desktop;

/// Milliseconds since the Unix epoch, the engine's clock.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// The wall clock.
pub fn system_clock() -> Clock {
    Arc::new(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    })
}

/// Where claimed alerts go: the notification adapter. It returns the result to record for each
/// alert key (`sent`, `failed` or `off`, as `work_time_core::notify::dispatch` does). An
/// alert it returns nothing for stays unrecorded; it is never marked sent here.
pub trait AlertSink: Send {
    fn deliver(&mut self, alerts: &[Alert]) -> Vec<(String, &'static str)>;
}

/// What the timer tells the windows and the tray after each change.
#[derive(Debug, Clone, PartialEq)]
pub enum Published {
    Snapshot(Box<Snapshot>),
    /// A command a person asked for failed; the words to show them.
    Failed(String),
}

/// A command's result for a caller that waited on it: the snapshot it published, and how many
/// snapshots the timer had published by then (this one included).
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub published: u64,
    pub snapshot: Snapshot,
}

/// Receives every publication, on the timer thread. Keep it short: hand the value to the UI.
pub type Publish = Box<dyn Fn(Published) + Send>;

/// A command over the engine, run on the timer thread.
pub type EngineCommand = Box<dyn FnOnce(&mut Engine, i64) -> CmdResult<Outcome> + Send>;

/// A read of the engine, run on the timer thread; it publishes nothing.
pub type EngineRead = Box<dyn FnOnce(&mut Engine, i64) + Send>;

/// The two tray items that act on the timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Primary,
    Secondary,
}

/// The engine plus everything one change has to reach. Single-threaded; [`TimerService`] runs it.
pub struct Timer {
    engine: Engine,
    clock: Clock,
    sink: Box<dyn AlertSink>,
    publish: Publish,
    desktop: Arc<dyn Desktop>,
    /// Snapshots published so far, so a window can tell an answer from an older publication.
    published: u64,
}

impl Timer {
    pub fn new(
        engine: Engine,
        clock: Clock,
        sink: Box<dyn AlertSink>,
        publish: Publish,
        desktop: Arc<dyn Desktop>,
    ) -> Self {
        Self {
            engine,
            clock,
            sink,
            publish,
            desktop,
            published: 0,
        }
    }

    pub fn now(&self) -> i64 {
        (self.clock)()
    }

    /// Runs one command, then delivers its alerts and publishes the snapshot. A failed command
    /// changes nothing and publishes nothing.
    pub fn apply(
        &mut self,
        f: impl FnOnce(&mut Engine, i64) -> CmdResult<Vec<Alert>>,
    ) -> CmdResult<Snapshot> {
        self.apply_outcome(|e, now| commands::apply(e, now, f), Snapshot::clone)
    }

    fn apply_outcome<T>(
        &mut self,
        f: impl FnOnce(&mut Engine, i64) -> CmdResult<Outcome>,
        answer: impl FnOnce(&Snapshot) -> T,
    ) -> CmdResult<T> {
        let now = self.now();
        let Outcome { alerts, snapshot } = f(&mut self.engine, now)?;
        self.deliver(&alerts);
        self.published += 1;
        let result = answer(&snapshot);
        (self.publish)(Published::Snapshot(Box::new(snapshot)));
        Ok(result)
    }

    /// How many snapshots this timer has published.
    pub fn published(&self) -> u64 {
        self.published
    }

    /// Hands alerts the engine has already claimed to the adapter, once, and records its results.
    pub fn deliver(&mut self, alerts: &[Alert]) {
        if alerts.is_empty() {
            return;
        }
        for (key, result) in self.sink.deliver(alerts) {
            let _ = self.engine.record_alert_result(&key, result);
        }
    }

    /// The 1 Hz input, and the reconcile after a wake or a clock change: the engine compares
    /// now with the last time it was alive, so a sleep longer than the gap threshold during a
    /// running focus becomes the keep/discard question, and due ends fire once.
    pub fn tick(&mut self) -> CmdResult<Snapshot> {
        self.apply_outcome(commands::tick, Snapshot::clone)
    }

    /// Runs a read on the engine without publishing (History's week, an export, the phase).
    pub fn read(&mut self, f: impl FnOnce(&mut Engine, i64)) {
        let now = self.now();
        f(&mut self.engine, now);
    }

    pub fn phase(&self) -> CmdResult<Phase> {
        self.engine.phase()
    }

    /// The mini window's button. Applies only while `shown` is still the phase's primary action.
    pub fn mini_primary(&mut self, shown: PrimaryAction) -> CmdResult<Snapshot> {
        let mut show_main = false;
        let snap = self.apply(|e, now| {
            let out = run_primary(e, now, shown)?;
            show_main = out.show_main;
            Ok(out.alerts)
        })?;
        if show_main {
            self.desktop.show_main();
        }
        Ok(snap)
    }

    /// A tray item, decided on the phase the timer is in when the pick arrives (after a
    /// reconcile), so a menu opened a moment before a phase change can't act on the old phase.
    pub fn tray(&mut self, action: TrayAction) -> CmdResult<Option<Snapshot>> {
        let now = self.now();
        let alerts = self.engine.tick(now)?;
        self.deliver(&alerts);
        let phase = self.engine.phase()?;
        let snap = match (action, phase) {
            (TrayAction::Primary, Phase::Idle | Phase::BreakOver { .. }) => {
                self.apply(|e, n| e.start_focus(n, None))?
            }
            (
                TrayAction::Primary,
                Phase::Focus {
                    paused_since: None, ..
                },
            ) => self.apply(|e, n| e.pause(n))?,
            (TrayAction::Primary, Phase::Focus { .. }) => self.apply(|e, n| e.resume(n))?,
            (TrayAction::Primary, Phase::FocusOver { .. }) => {
                self.desktop.show_main();
                self.apply(|e, n| e.start_break(n))?
            }
            (TrayAction::Primary, Phase::GapPending { .. }) => {
                self.desktop.show_main();
                return Ok(None);
            }
            (TrayAction::Secondary, Phase::Focus { .. }) => self.apply(|e, n| e.finish(n))?,
            (TrayAction::Secondary, Phase::FocusOver { .. }) => {
                self.apply(|e, n| e.start_focus(n, None))?
            }
            _ => return Ok(None),
        };
        Ok(Some(snap))
    }

    /// A quit someone asked for (tray, menu, Cmd-Q), decided on the phase the timer is in now:
    /// during a focus, or if the phase can't be read, the main window asks first (P7);
    /// otherwise the app quits.
    pub fn quit_request(&mut self) {
        let now = self.now();
        if let Ok(alerts) = self.engine.tick(now) {
            self.deliver(&alerts);
        }
        match self.engine.phase() {
            Ok(Phase::Focus { .. }) | Err(_) => self.desktop.ask_quit(),
            Ok(_) => self.desktop.quit_now(),
        }
    }

    /// Quits for an update if no focus, break or question is under way, and says whether it did.
    pub fn close_if_resting(&mut self) -> bool {
        let now = self.now();
        if let Ok(alerts) = self.engine.tick(now) {
            self.deliver(&alerts);
        }
        let resting = matches!(self.phase(), Ok(Phase::Idle | Phase::BreakOver { .. }));
        if resting {
            self.desktop.quit_now();
        }
        resting
    }

    /// The last step before the process ends: closes an Outside-cycle gap (P7).
    pub fn confirm_quit(&mut self) -> CmdResult<Snapshot> {
        self.apply(|e, now| e.confirm_quit(now))
    }

    fn fail(&self, e: &CommandError) {
        (self.publish)(Published::Failed(e.to_string()));
    }
}

enum Cmd {
    Apply(EngineCommand, Option<Sender<CmdResult<Answer>>>),
    Read(EngineRead),
    Mini(PrimaryAction),
    Tray(TrayAction),
    Reconcile,
    QuitRequest,
    CloseIfResting(Sender<bool>),
    Quit(Sender<()>),
}

/// The timer thread. Dropping every [`TimerHandle`] stops it.
pub struct TimerService {
    thread: Option<JoinHandle<()>>,
}

pub const TICK: Duration = Duration::from_secs(1);
const ANSWER_WAIT: Duration = Duration::from_secs(3);

impl TimerService {
    /// Starts the thread over an engine already open. `launch_alerts` are the alerts
    /// `open_profile` claimed: they are delivered first, exactly once, then the first snapshot
    /// is published.
    pub fn start(timer: Timer, launch_alerts: Vec<Alert>) -> (TimerService, TimerHandle) {
        Self::spawn(move || Ok((timer, launch_alerts)))
    }

    /// Starts the thread and opens the profile on it, so opening, migrating and the launch
    /// reconcile never run on the UI thread. If it can't open, the failure is published and
    /// the timer stops; every command then does nothing.
    pub fn open(
        open: impl FnOnce() -> CmdResult<(Engine, Vec<Alert>)> + Send + 'static,
        clock: Clock,
        sink: Box<dyn AlertSink>,
        publish: Publish,
        desktop: Arc<dyn Desktop>,
    ) -> (TimerService, TimerHandle) {
        let fallback = desktop.clone();
        Self::spawn(move || match open() {
            Ok((engine, launch)) => Ok((Timer::new(engine, clock, sink, publish, desktop), launch)),
            Err(e) => {
                publish(Published::Failed(format!(
                    "Work Time couldn't open its data: {e}"
                )));
                Err(fallback)
            }
        })
    }

    fn spawn(
        open: impl FnOnce() -> Result<(Timer, Vec<Alert>), Arc<dyn Desktop>> + Send + 'static,
    ) -> (TimerService, TimerHandle) {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("work-time-timer".into())
            .spawn(move || {
                let (mut timer, launch_alerts) = match open() {
                    Ok(opened) => opened,
                    Err(desktop) => return without_engine(desktop.as_ref(), rx),
                };
                timer.deliver(&launch_alerts);
                if let Err(e) = timer.apply(|_, _| Ok(Vec::new())) {
                    timer.fail(&e);
                }
                run(timer, rx);
            })
            .expect("couldn't start the timer thread");
        (
            TimerService {
                thread: Some(thread),
            },
            TimerHandle { tx },
        )
    }

    /// Waits for the thread to end (after the last handle is dropped).
    pub fn join(mut self) {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// After the profile failed to open: no engine, so nothing to ask about. Quit requests (also
/// ones sent while it was opening) quit, waiting callers get an error, and the rest is dropped.
fn without_engine(desktop: &dyn Desktop, rx: Receiver<Cmd>) {
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::QuitRequest => desktop.quit_now(),
            Cmd::Quit(reply) => {
                let _ = reply.send(());
                return;
            }
            Cmd::Apply(_, Some(reply)) => {
                let _ = reply.send(Err(stopped()));
            }
            _ => {}
        }
    }
}

/// After the timer agreed to close for an update: nothing may start or change a session any more,
/// so the quit that is on its way can't end one.
fn closing(mut timer: Timer, rx: Receiver<Cmd>) {
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::Read(f) => timer.read(f),
            Cmd::QuitRequest => timer.desktop.quit_now(),
            Cmd::CloseIfResting(reply) => {
                let _ = reply.send(true);
            }
            Cmd::Quit(reply) => {
                let _ = timer.confirm_quit();
                let _ = reply.send(());
                return;
            }
            Cmd::Apply(_, Some(reply)) => {
                let _ = reply.send(Err(CommandError::NotAllowed(
                    "Work Time is closing to update.".into(),
                )));
            }
            _ => {}
        }
    }
}

fn run(mut timer: Timer, rx: Receiver<Cmd>) {
    let mut due = Instant::now() + TICK;
    loop {
        let wait = due.saturating_duration_since(Instant::now());
        match rx.recv_timeout(wait) {
            Ok(Cmd::Apply(f, reply)) => {
                let out = timer
                    .apply_outcome(f, Snapshot::clone)
                    .map(|snapshot| Answer {
                        published: timer.published(),
                        snapshot,
                    });
                if let (Err(e), None) = (&out, &reply) {
                    timer.fail(e);
                }
                if let Some(reply) = reply {
                    let _ = reply.send(out);
                }
            }
            Ok(Cmd::Read(f)) => timer.read(f),
            Ok(Cmd::Mini(shown)) => {
                if let Err(e) = timer.mini_primary(shown) {
                    timer.fail(&e);
                }
            }
            Ok(Cmd::Tray(action)) => {
                if let Err(e) = timer.tray(action) {
                    timer.fail(&e);
                }
            }
            Ok(Cmd::Reconcile) | Err(RecvTimeoutError::Timeout) => {
                let _ = timer.apply_outcome(commands::tick, |_| ());
                due = Instant::now() + TICK;
            }
            Ok(Cmd::QuitRequest) => timer.quit_request(),
            Ok(Cmd::CloseIfResting(reply)) => {
                let agreed = timer.close_if_resting();
                let _ = reply.send(agreed);
                if agreed {
                    return closing(timer, rx);
                }
            }
            Ok(Cmd::Quit(reply)) => {
                let _ = timer.confirm_quit();
                let _ = reply.send(());
                return;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// How every surface reaches the timer. Cheap to clone; never blocks the caller except the
/// two answers a quit needs.
#[derive(Clone)]
pub struct TimerHandle {
    tx: Sender<Cmd>,
}

impl std::fmt::Debug for TimerHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TimerHandle")
    }
}

impl TimerHandle {
    /// Runs a command on the timer thread; a failure is published as [`Published::Failed`].
    pub fn apply(
        &self,
        f: impl FnOnce(&mut Engine, i64) -> CmdResult<Vec<Alert>> + Send + 'static,
    ) {
        let command = move |e: &mut Engine, now| commands::apply(e, now, f);
        let _ = self.tx.send(Cmd::Apply(Box::new(command), None));
    }

    /// Publish the command's immediate outcome, or refresh after a refusal already reported
    /// to the window. Do not return an outcome after further changes to the engine.
    pub fn apply_outcome(
        &self,
        f: impl FnOnce(&mut Engine, i64) -> Option<Outcome> + Send + 'static,
    ) {
        let command =
            move |e: &mut Engine, now| f(e, now).map_or_else(|| commands::get_snapshot(e, now), Ok);
        let _ = self.tx.send(Cmd::Apply(Box::new(command), None));
    }

    /// Runs a command and waits for its result (for a caller that must show the outcome).
    pub fn apply_wait(
        &self,
        f: impl FnOnce(&mut Engine, i64) -> CmdResult<Vec<Alert>> + Send + 'static,
    ) -> CmdResult<Snapshot> {
        self.apply_answer(f).map(|a| a.snapshot)
    }

    /// Runs a command and waits for its [`Answer`]: the snapshot it published and that
    /// publication's place in order, for [`crate::Shell::answered`].
    pub fn apply_answer(
        &self,
        f: impl FnOnce(&mut Engine, i64) -> CmdResult<Vec<Alert>> + Send + 'static,
    ) -> CmdResult<Answer> {
        self.outcome_answer(move |e, now| commands::apply(e, now, f))
    }

    /// Wait for the publication of a command's immediate outcome, without reading it again.
    pub fn outcome_answer(
        &self,
        f: impl FnOnce(&mut Engine, i64) -> CmdResult<Outcome> + Send + 'static,
    ) -> CmdResult<Answer> {
        let (reply, answer) = mpsc::channel();
        self.tx
            .send(Cmd::Apply(Box::new(f), Some(reply)))
            .map_err(|_| stopped())?;
        answer.recv().map_err(|_| stopped())?
    }

    /// Runs `f` on the timer thread without publishing a snapshot; it sends its own answer.
    /// False when the timer is gone, so `f` never runs.
    pub fn read(&self, f: impl FnOnce(&mut Engine, i64) + Send + 'static) -> bool {
        self.tx.send(Cmd::Read(Box::new(f))).is_ok()
    }

    /// Runs a read on the timer thread and waits for its value.
    pub fn read_wait<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Engine, i64) -> T + Send + 'static,
    ) -> CmdResult<T> {
        let (reply, answer) = mpsc::channel();
        if !self.read(move |e, now| {
            let _ = reply.send(f(e, now));
        }) {
            return Err(stopped());
        }
        answer.recv().map_err(|_| stopped())
    }

    pub fn mini_primary(&self, shown: PrimaryAction) {
        let _ = self.tx.send(Cmd::Mini(shown));
    }

    pub fn tray(&self, action: TrayAction) {
        let _ = self.tx.send(Cmd::Tray(action));
    }

    /// Reconcile now (after a wake or a clock change) instead of at the next tick.
    pub fn reconcile(&self) {
        let _ = self.tx.send(Cmd::Reconcile);
    }

    /// Decide a quit request on the timer thread ([`Timer::quit_request`]); never waits.
    /// False when the timer thread is gone, so the caller quits on its own.
    pub fn request_quit(&self) -> bool {
        self.tx.send(Cmd::QuitRequest).is_ok()
    }

    /// Closes the app for an update unless a session is under way ([`Timer::close_if_resting`]).
    /// Once this says true, no session can start. Waits for the timer's answer.
    pub fn close_if_resting(&self) -> bool {
        let (reply, answer) = mpsc::channel();
        self.tx.send(Cmd::CloseIfResting(reply)).is_ok() && answer.recv().unwrap_or(false)
    }

    /// Runs the quit step (`confirm_quit`) and stops the timer. Waits a few seconds at most.
    pub fn quit(&self) {
        let (reply, answer) = mpsc::channel();
        if self.tx.send(Cmd::Quit(reply)).is_ok() {
            let _ = answer.recv_timeout(ANSWER_WAIT);
        }
    }
}

fn stopped() -> CommandError {
    CommandError::Storage("timer engine is unavailable".into())
}
