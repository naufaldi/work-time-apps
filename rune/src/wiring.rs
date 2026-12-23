//! The state and event contract every Work Time screen plugs into.
//!
//! The root owns one [`AppState`]. Screens read it in their view and change it only by
//! sending an [`Event`] through [`dispatch`] (or their own `Host` methods, which the root
//! implements here), so navigation and timer commands keep a single owner. Surface names and
//! shortcuts follow the root key map.
//!
//! The timer has one owner, the shell's `TimerService`. The window keeps one copy of its
//! snapshot, in [`wt_shell::Shell`]; every publication reaches it through
//! [`wt_shell::Host::published`], which also brings the screens along.

use rune::{Color, El, Key, KeyEvent, TextEdit, Tx};
use work_time_core::commands::{ExtraFocusArgs, ResolveGapArgs};
use work_time_core::engine::Engine;
use work_time_core::model::{Alert, CmdResult, CommandError, GapAnswer, GapEdit, Phase, Snapshot};
use work_time_update::apply::Job;
use wt_shell::{Published, Shell, TimerHandle};
use wt_ui::Ui;

use crate::account::{self, AccountUi, Accounts, Request};
use crate::calendar::{self, Calendar, CalendarState};
use crate::engine::{self, Command, CommandKind, EngineStatus, Inbox, Update, redraws};
use crate::history::{self, HistoryReply, HistoryRequest, HistoryState};
use crate::limits::{self, Limits, LimitsState};
use crate::notifications::{self, Notifications, NotifyState};
use crate::scene::{self, Scene};
use crate::today::{self, TodayCommand, TodayState};
use crate::updates::{self, Updates, UpdatesState};
use crate::water::{self, WaterRequest, WaterState};

/// The five main surfaces of the Work Time window, in switch order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Surface {
    #[default]
    Today,
    Scene,
    History,
    Activity,
    Water,
}

impl Surface {
    pub const ALL: [Surface; 5] = [
        Surface::Today,
        Surface::Scene,
        Surface::History,
        Surface::Activity,
        Surface::Water,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Surface::Today => "Today",
            Surface::Scene => "Scene",
            Surface::History => "History",
            Surface::Activity => "Activity",
            Surface::Water => "Water",
        }
    }

    /// Stable id of this surface's switch segment.
    pub fn nav_key(self) -> &'static str {
        match self {
            Surface::Today => "nav/today",
            Surface::Scene => "nav/scene",
            Surface::History => "nav/history",
            Surface::Activity => "nav/activity",
            Surface::Water => "nav/water",
        }
    }
}

/// The services a window works with besides the timer: each is the one instance for this data
/// folder, made once at launch.
pub struct Services {
    pub notifications: Notifications,
    pub calendar: Calendar,
    pub limits: Limits,
    pub updates: Updates,
    /// `None` in a headless render, which shows no account.
    pub accounts: Option<Accounts>,
}

/// The extra-focus sheet, opened once per Outside-cycle gap right after Start break. The break
/// is already running.
#[derive(Default)]
pub struct ExtraSheet {
    pub open_for: Option<GapEdit>,
    /// Gaps the sheet already opened for, so it opens once per gap.
    seen: Vec<String>,
    pub value: TextEdit,
    pub error: Option<String>,
}

/// Everything the window shows. Feature modules keep what a person is in the middle of here;
/// none keeps a second copy of the timer, to-dos or water totals.
pub struct AppState {
    pub surface: Surface,
    /// The shell's part: the one snapshot, the mini window and the quit question.
    pub shell: Shell,
    pub today: TodayState,
    pub scene: Scene,
    pub history: HistoryState,
    pub(crate) activity: Option<crate::activity::Pane>,
    pub water: WaterState,
    pub calendar: CalendarState,
    pub notifications: NotifyState,
    pub limits: LimitsState,
    pub updates: UpdatesState,
    pub account: AccountUi,
    pub extra: ExtraSheet,
    /// A refused or failed command, shown until dismissed.
    pub notice: Option<String>,
    accounts: Option<Accounts>,
    inbox: Inbox,
    /// The snapshot clock when Calendar last checked for a meeting starting or ending.
    calendar_checked: i64,
    /// Window clock (seconds) until which Scene's scenery crossfade is still running.
    scenery_fading_until: f64,
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState")
            .field("surface", &self.surface)
            .field("notice", &self.notice)
            .finish_non_exhaustive()
    }
}

impl AppState {
    pub fn new(services: Services) -> Self {
        AppState {
            surface: Surface::Today,
            shell: Shell::default(),
            today: TodayState::default(),
            scene: Scene::default(),
            history: HistoryState::default(),
            activity: None,
            water: WaterState::default(),
            calendar: CalendarState::new(services.calendar),
            notifications: NotifyState::new(services.notifications),
            limits: LimitsState::new(services.limits),
            updates: UpdatesState::new(services.updates),
            account: AccountUi::default(),
            extra: ExtraSheet::default(),
            notice: None,
            accounts: services.accounts,
            inbox: Inbox::default(),
            calendar_checked: 0,
            scenery_fading_until: 0.0,
        }
    }

    /// The latest snapshot, once the profile is open.
    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.shell.snapshot.as_ref()
    }

    /// Where the timer stands, as the window sees it.
    pub fn engine(&self) -> EngineStatus<'_> {
        match (&self.shell.snapshot, &self.shell.failure) {
            (Some(snapshot), _) => EngineStatus::Ready(snapshot),
            (None, Some(failure)) => EngineStatus::Failed(failure),
            (None, None) if self.shell.timer().is_some() => EngineStatus::Opening,
            (None, None) => EngineStatus::Detached,
        }
    }

    /// Where typed answers from the timer thread land; [`crate::app::spec`] gives it Rune's
    /// waker.
    pub fn inbox(&self) -> &Inbox {
        &self.inbox
    }

    pub fn accounts(&self) -> Option<&Accounts> {
        self.accounts.as_ref()
    }

    fn timer(&self) -> Option<TimerHandle> {
        self.shell.timer().cloned()
    }

    /// Runs `f` in the timer's funnel and shows its answer at once, for a control that must
    /// know how it went (Today's commands, the extra-focus sheet). The engine work stays on
    /// the timer thread; the window waits for the typed answer.
    /// The profile on screen: a write carries it so the timer refuses it if another opened.
    fn shown_profile(&self) -> Option<String> {
        self.shell.snapshot.as_ref().map(|s| s.profile.clone())
    }

    fn run_now(
        &mut self,
        f: impl FnOnce(&mut Engine, i64) -> CmdResult<Vec<Alert>> + Send + 'static,
    ) -> Result<(), CommandError> {
        let timer = self
            .timer()
            .ok_or_else(|| CommandError::NotAllowed(NOT_CONNECTED.into()))?;
        let asked_in = self.shown_profile();
        let answer = timer.apply_answer(move |e, now| {
            engine::still_open(e, asked_in.as_deref())?;
            f(e, now)
        })?;
        let prev = self.shell.snapshot.clone();
        self.shell.answered(answer);
        self.follow(prev.as_ref());
        Ok(())
    }

    /// Brings the screens along after the snapshot changed from `prev`. Returns true when
    /// something besides the snapshot itself needs drawing.
    fn follow(&mut self, prev: Option<&Snapshot>) -> bool {
        let Some(snap) = self.shell.snapshot.clone() else {
            return false;
        };
        let mut changed = false;
        if prev.is_none_or(|p| p.profile != snap.profile) {
            if prev.is_some() {
                self.activity = None;
                self.scene = Scene::default();
                self.today = TodayState::default();
                self.extra = ExtraSheet::default();
            }
            self.follow_account();
            changed = true;
        }
        today::sync(&mut self.today, &snap, snap.now_ms);
        changed |= self.scene.observe(&snap, false);
        changed |= self.today.has_toast();
        if snap.phase == "break"
            && let Some(edit) = &snap.gap_edit
            && edit.max_minutes > 0
            && !self.extra.seen.contains(&edit.gap_id)
        {
            self.extra.seen.push(edit.gap_id.clone());
            self.extra.value = TextEdit::new(edit.extra_min.to_string());
            self.extra.error = None;
            self.extra.open_for = Some(edit.clone());
            changed = true;
        }
        if snap.phase != "break" && self.extra.open_for.take().is_some() {
            changed = true;
        }
        changed
    }

    /// Points Calendar at the held account's profile (none while signed out), so it never
    /// draws another account's meetings. True when that changed.
    pub fn follow_account(&mut self) -> bool {
        let dir = self.accounts.as_ref().and_then(|a| {
            let session = a.session();
            session.view().account.map(|_| session.active_profile_dir())
        });
        if dir == self.calendar.live().profile() {
            return false;
        }
        self.calendar.set_profile(dir);
        true
    }

    /// Saves the extra-focus sheet: closes it when the engine took the minutes, otherwise
    /// says why beside the field.
    pub fn save_extra(&mut self) {
        let Some(open) = self.extra.open_for.clone() else {
            return;
        };
        if let Some(error) = history::extra_minutes_error(&self.extra.value.text, open.max_minutes)
        {
            self.extra.error = Some(error);
            return;
        }
        let minutes = history::whole_minutes(&self.extra.value.text).unwrap_or_default();
        let gap_id = open.gap_id.clone();
        let ran = self.run_now(move |e, now| {
            work_time_core::commands::set_extra_focus(e, now, ExtraFocusArgs { gap_id, minutes })
                .map(|o| o.alerts)
        });
        match ran {
            Ok(()) => self.extra.open_for = None,
            Err(e) => self.extra.error = Some(e.to_string()),
        }
    }

    /// Answers the away question (keep the time as focus, or discard it).
    pub fn answer_gap(&mut self, answer: GapAnswer) {
        dispatch(
            self,
            Event::Engine(Command::ResolveGap(ResolveGapArgs { answer })),
        );
    }

    fn leave(&mut self, from: Surface) {
        match from {
            Surface::Scene => self.scene.leave(),
            Surface::History => history::hide(&mut self.history),
            Surface::Activity => self.activity = None,
            _ => {}
        }
    }
}

impl wt_shell::Host for AppState {
    fn shell(&self) -> &Shell {
        &self.shell
    }
    fn shell_mut(&mut self) -> &mut Shell {
        &mut self.shell
    }
    fn published(&mut self, published: Published, tx: &mut Tx) -> bool {
        let prev = self.shell.snapshot.clone();
        let failure = matches!(published, Published::Failed(_));
        if !self.shell.receive(published) {
            return false;
        }
        if failure {
            return true;
        }
        let Some(next) = self.shell.snapshot.as_ref() else {
            return false;
        };
        let scenery = prev.as_ref().is_some_and(|p| p.scenery != next.scenery);
        let draws = prev.as_ref().is_none_or(|p| redraws(p, next));
        let follows = self.follow(prev.as_ref());
        let now = calendar::Host::now_ms(self);
        let limits = limits::sync(&mut self.limits, now);
        let resting = updates::Host::resting(self);
        let updates = updates::sync(&mut self.updates, now, resting);
        // A tick landing mid-crossfade must not snap the scenery, so it stays animated until
        // the fade is over; otherwise a snapshot lands at once.
        if scenery {
            self.scenery_fading_until = tx.clock() + SCENERY_FADE_S;
        }
        if tx.clock() < self.scenery_fading_until {
            tx.animated();
        } else {
            tx.instant();
        }
        draws || follows || limits || updates
    }
}

impl today::Host for AppState {
    fn snapshot(&self) -> &Snapshot {
        self.shell
            .snapshot
            .as_ref()
            .expect("Today is drawn only once the snapshot is ready")
    }
    fn now_ms(&self) -> i64 {
        self.shell.snapshot.as_ref().map_or(0, |s| s.now_ms)
    }
    fn today(&self) -> &TodayState {
        &self.today
    }
    fn today_mut(&mut self) -> &mut TodayState {
        &mut self.today
    }
    fn run(&mut self, command: TodayCommand) -> Result<(), CommandError> {
        self.run_now(move |e, now| today::execute(e, now, &command).map(|o| o.alerts))
    }
    fn open_scene(&mut self) {
        dispatch(self, Event::Navigate(Surface::Scene));
    }
    fn up_next(&self, ui: &Ui, layer: &mut Vec<El>) -> Option<today::Beside> {
        calendar::up_next(self, ui, layer).map(|u| match u {
            calendar::UpNext::Quiet(el) => today::Beside::Trigger(el),
            calendar::UpNext::Strip(el) => today::Beside::Strip(el),
        })
    }
    fn ai_limits(&self, ui: &Ui, layer: &mut Vec<El>) -> Option<today::Beside> {
        limits::beside(self, ui, layer)
    }
}

impl scene::Host for AppState {
    fn scene(&self) -> &Scene {
        &self.scene
    }
    fn scene_mut(&mut self) -> &mut Scene {
        &mut self.scene
    }
    fn snapshot(&self) -> Option<&Snapshot> {
        self.shell.snapshot.as_ref()
    }
    fn dispatch(&mut self, event: Event) {
        dispatch(self, event);
    }
    fn local_time(ms: i64) -> String {
        use chrono::TimeZone;
        match chrono::Local.timestamp_millis_opt(ms) {
            chrono::LocalResult::Single(t) | chrono::LocalResult::Ambiguous(t, _) => {
                t.format("%H:%M").to_string()
            }
            chrono::LocalResult::None => String::new(),
        }
    }
    fn meeting_hint(&self, ink: Color) -> Option<El> {
        calendar::meeting_hint(self, ink)
    }
}

impl history::Host for AppState {
    fn snapshot(&self) -> &Snapshot {
        self.shell
            .snapshot
            .as_ref()
            .expect("History is drawn only once the snapshot is ready")
    }
    fn now_ms(&self) -> i64 {
        self.shell.snapshot.as_ref().map_or(0, |s| s.now_ms)
    }
    fn history(&self) -> &HistoryState {
        &self.history
    }
    fn history_mut(&mut self) -> &mut HistoryState {
        &mut self.history
    }
    fn synced_at(&self) -> Option<i64> {
        self.synced()
    }
    fn send(&mut self, request: HistoryRequest) {
        let Some(timer) = self.timer() else {
            return;
        };
        let inbox = self.inbox.clone();
        match request {
            HistoryRequest::Load { .. } => {
                timer.read(move |e, now| {
                    inbox.push(Update::History(history::execute(e, now, request).reply));
                });
            }
            HistoryRequest::Edit { seq, .. } => {
                let asked_in = self.shown_profile();
                timer.apply(move |e, now| {
                    if let Err(refused) = engine::still_open(e, asked_in.as_deref()) {
                        inbox.push(Update::History(HistoryReply::Edited {
                            seq,
                            result: Err(refused.to_string()),
                        }));
                        return Ok(Vec::new());
                    }
                    let answer = history::execute(e, now, request);
                    inbox.push(Update::History(answer.reply));
                    Ok(answer.outcome.map(|o| o.alerts).unwrap_or_default())
                })
            }
        }
    }
}

impl AppState {
    fn synced(&self) -> Option<i64> {
        self.account
            .view
            .as_ref()
            .and_then(|v| v.sync.last_synced_at)
    }
}

impl water::Host for AppState {
    fn snapshot(&self) -> &Snapshot {
        self.shell
            .snapshot
            .as_ref()
            .expect("Water is drawn only once the snapshot is ready")
    }
    fn now_ms(&self) -> i64 {
        self.shell.snapshot.as_ref().map_or(0, |s| s.now_ms)
    }
    fn water(&self) -> &WaterState {
        &self.water
    }
    fn water_mut(&mut self) -> &mut WaterState {
        &mut self.water
    }
    /// Runs in the timer's one funnel, so `execute` checks the request against the profile
    /// open right then; the reply reaches the window before the snapshot the funnel publishes.
    fn send(&mut self, request: WaterRequest) {
        let Some(timer) = self.timer() else {
            self.notice = Some(NOT_CONNECTED.into());
            return;
        };
        let inbox = self.inbox.clone();
        timer.apply(move |e, now| {
            let answer = water::execute(e, now, request);
            inbox.push(Update::Water(answer.reply));
            Ok(answer.outcome.map(|o| o.alerts).unwrap_or_default())
        });
    }
    fn water_shown(&self) -> bool {
        self.surface == Surface::Water
    }
    fn open_water(&mut self) {
        dispatch(self, Event::Navigate(Surface::Water));
    }
}

impl calendar::Host for AppState {
    fn calendar(&self) -> &CalendarState {
        &self.calendar
    }
    fn calendar_mut(&mut self) -> &mut CalendarState {
        &mut self.calendar
    }
    fn now_ms(&self) -> i64 {
        self.shell
            .snapshot
            .as_ref()
            .map_or_else(|| self.calendar.live().now(), |s| s.now_ms)
    }
}

impl notifications::Host for AppState {
    fn notifications(&self) -> &NotifyState {
        &self.notifications
    }
    fn notifications_mut(&mut self) -> &mut NotifyState {
        &mut self.notifications
    }
}

impl limits::Host for AppState {
    fn limits(&self) -> &LimitsState {
        &self.limits
    }
    fn limits_mut(&mut self) -> &mut LimitsState {
        &mut self.limits
    }
    fn now_ms(&self) -> i64 {
        calendar::Host::now_ms(self)
    }
}

impl updates::Host for AppState {
    fn updates(&self) -> &UpdatesState {
        &self.updates
    }
    fn updates_mut(&mut self) -> &mut UpdatesState {
        &mut self.updates
    }
    fn now_ms(&self) -> i64 {
        calendar::Host::now_ms(self)
    }
    fn resting(&self) -> bool {
        self.snapshot()
            .is_some_and(|s| matches!(s.phase, "idle" | "breakOver"))
    }
    /// The timer has the last word: a focus the window hasn't heard of yet keeps the app open.
    /// One that starts after this answer turns the quit into the usual question.
    fn restart(&mut self, job: Job) {
        let resting = self.timer().filter(|timer| {
            timer
                .read_wait(|e, _| matches!(e.phase(), Ok(Phase::Idle | Phase::BreakOver { .. })))
                .unwrap_or(false)
        });
        if let Some(timer) = resting {
            self.updates.live().leave_for(job);
            timer.request_quit();
        }
    }
    fn leave_account(&mut self) {
        account::close(self);
    }
}

impl account::Host for AppState {
    fn account(&self) -> &AccountUi {
        &self.account
    }
    fn account_mut(&mut self) -> &mut AccountUi {
        &mut self.account
    }
    fn phase(&self) -> Option<&str> {
        self.shell.snapshot.as_ref().map(|s| s.phase)
    }
    fn chip_width(&self, ui: &Ui) -> f32 {
        if updates::shown(&self.updates) && ui.width > crate::app::NARROW {
            (ui.width - 640.0).clamp(82.0, 260.0)
        } else {
            260.0
        }
    }
    fn about(&self, ui: &Ui) -> Option<El> {
        updates::about(self, ui)
    }
    fn send(&mut self, request: Request) {
        if let Some(accounts) = &self.accounts {
            accounts.run(request);
        }
    }
}

/// Every change a screen can ask the root for.
#[derive(Debug)]
pub enum Event {
    /// Show a surface (switch click, arrow keys).
    Navigate(Surface),
    /// `t` on Scene and `Esc` on Scene, History or Water: back to Today.
    BackToToday,
    /// A timer, to-do or water change, run in the timer's funnel. The new snapshot arrives as
    /// a publication, never synchronously; a refusal arrives as [`Update::Rejected`].
    Engine(Command),
    /// Hide the notice.
    DismissNotice,
}

/// Applies an event. Returns true when the state changed.
pub fn dispatch(state: &mut AppState, event: Event) -> bool {
    let next = match event {
        Event::Navigate(surface) => surface,
        Event::BackToToday => Surface::Today,
        Event::Engine(command) => {
            return match state.timer() {
                Some(timer) => {
                    engine::send(&timer, &state.inbox, command, state.shown_profile());
                    false
                }
                None => {
                    state.notice = Some(NOT_CONNECTED.into());
                    true
                }
            };
        }
        Event::DismissNotice => return state.notice.take().is_some(),
    };
    if state.surface == next {
        return false;
    }
    let from = std::mem::replace(&mut state.surface, next);
    state.leave(from);
    if next == Surface::Activity && state.snapshot().is_some() {
        crate::activity::open(state);
    }
    true
}

/// A little longer than Scene's 0.28 s scenery crossfade.
const SCENERY_FADE_S: f64 = 0.35;

pub const NOT_CONNECTED: &str = "The timer isn't connected in this build yet.";

/// Takes the typed answers that came back since the last frame and brings the services'
/// views up to date. Returns true when the window needs to draw.
pub fn poll(state: &mut AppState, tx: &mut Tx) -> bool {
    let mut changed = false;
    for update in state.inbox.drain() {
        changed |= match update {
            Update::Rejected { command, message } => {
                if command == CommandKind::TaskCreate
                    && let Some(snap) = state.shell.snapshot.clone()
                {
                    state.scene.observe(&snap, true);
                }
                state.notice = Some(message);
                true
            }
            Update::History(reply) => receive_history(state, reply, tx),
            Update::Activity(reply) => crate::activity::receive(state, reply),
            Update::Water(reply) => state.snapshot().is_some() && water::receive(state, reply, tx),
        };
    }
    if state.snapshot().is_some() {
        changed |= water::poll(state, tx);
    }
    if state.surface == Surface::History && state.snapshot().is_some() {
        changed |= history::poll(state, tx);
    }
    if state.surface == Surface::Activity && state.snapshot().is_some() {
        if state.activity.is_none() {
            crate::activity::open(state);
            changed = true;
        }
        crate::activity::poll(state);
    }
    changed |= calendar::sync(&mut state.calendar);
    changed |= notifications::sync(&mut state.notifications);
    let now = calendar::Host::now_ms(state);
    if calendar::next_change(&state.calendar, state.calendar_checked).is_some_and(|at| now >= at) {
        changed = true;
    }
    state.calendar_checked = now;
    changed |= limits::sync(&mut state.limits, now);
    if state.snapshot().is_some() {
        let resting = updates::Host::resting(state);
        changed |= updates::sync(&mut state.updates, now, resting);
    }
    changed |= account::tick(&mut state.account, now);
    changed
}

fn receive_history(state: &mut AppState, reply: HistoryReply, tx: &mut Tx) -> bool {
    if state.snapshot().is_none() {
        return false;
    }
    history::receive(state, reply, tx)
}

/// Maps a window-level key to an event.
///
/// `t` returns to Today only from Scene; `Esc` returns from Scene, History and Water; `Space`
/// on Scene is its primary action (start, pause, resume or start the break).
/// Arrow keys inside the switch are handled by its roving focus group. Keys with a command
/// modifier are left alone so platform shortcuts keep working. A focused field or button
/// takes its own keys before the window sees them.
pub fn key_event(state: &AppState, key: &KeyEvent) -> Option<Event> {
    if key.mods.cmd || key.mods.ctrl || key.mods.alt {
        return None;
    }
    match &key.key {
        Key::Escape if state.surface != Surface::Today => Some(Event::BackToToday),
        Key::Text(t) if t.eq_ignore_ascii_case("t") && state.surface == Surface::Scene => {
            Some(Event::BackToToday)
        }
        Key::Text(t) if t == " " && state.surface == Surface::Scene => {
            state.snapshot().and_then(|snap| state.scene.primary(snap))
        }
        _ => None,
    }
}
