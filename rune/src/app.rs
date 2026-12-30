//! Root composition: the Work Time window, its bar, the surface switch, the screens and the
//! window-wide questions (away, extra focus, quit).
//!
//! Each surface body is a [`ScreenView`] in [`SCREENS`]. The bar holds the brand, the switch
//! (with the running clock beside Scene off Today), day count, Mini window, notifications, Water
//! and the account.

use rune::{AppSpec, Color, Cx, El, Key, KeyEvent, Tx, Waker, col, el, icon, row, text};
use rune_headless::{self as hl, Acts};
use work_time_core::model::{GapAnswer, Snapshot};
use wt_ui::tokens::{radius, shadow};
use wt_ui::{Button, Mood, Segment, Sky, TextField, Ui, ViewSwitch, typography as ty, with_layer};

use crate::engine::EngineStatus;
use crate::wiring::{AppState, Event, Surface, dispatch, key_event, poll};
use crate::{account, calendar, history, limits, notifications, scene, today, updates, water};

pub const TITLE: &str = "Work Time";
pub const SIZE: (f32, f32) = (1100.0, 720.0);
pub const MIN_SIZE: (f32, f32) = (720.0, 520.0);
pub const BAR_HEIGHT: f32 = 56.0;
/// At this width and below the bar takes two rows, the switch across the top, so every control
/// stays on screen at the minimum window size.
pub const NARROW: f32 = 720.0;

/// Below this width the bar drops the name and the long day count while it holds the update chip.
const WIDE_WITH_UPDATE: f32 = 1420.0;
const TIGHT_WITH_UPDATE: f32 = 820.0;

/// The bar's height at this window width. On macOS the window's own buttons sit over the bar's
/// leading edge, and `buttons` ([`Cx::titlebar_inset`]) is how far they reach; it is 0 in full
/// screen and on other platforms.
fn bar_height(s: &AppState, ui: &Ui, buttons: f32) -> f32 {
    let width = ui.width - buttons;
    if width <= NARROW || (width <= TIGHT_WITH_UPDATE && updates::shown(&s.updates)) {
        2.0 * BAR_HEIGHT
    } else {
        BAR_HEIGHT
    }
}

/// A screen body. It reads the root state and changes it only through [`dispatch`] or its
/// module's `Host` methods.
pub type ScreenView = fn(&AppState, &mut Cx<AppState>) -> El;

/// The body for each surface, in [`Surface::ALL`] order.
pub const SCREENS: [(Surface, ScreenView); 5] = [
    (Surface::Today, today::view),
    (Surface::Scene, scene_body),
    (Surface::History, history_body),
    (Surface::Activity, activity_body),
    (Surface::Water, water::view),
];

fn history_body(s: &AppState, cx: &mut Cx<AppState>) -> El {
    history::view(s, cx)
}

fn activity_body(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let ui = Ui::install(cx);
    match &s.activity {
        Some(pane) => crate::activity::view(pane, &ui),
        None => crate::activity::loading(&ui),
    }
}

/// Scene lays out for the height it gets: the window less the narrow bar's second row.
fn scene_body(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let mut ui = Ui::install(cx);
    let below = bar_height(s, &ui, cx.titlebar_inset()) - BAR_HEIGHT;
    ui.height = (ui.height - below).max(0.0);
    scene::view(s, &ui)
}

/// Scene and Water fill the whole window and the bar floats over them; Today and History sit
/// below it.
fn under_bar(s: &AppState) -> bool {
    s.snapshot().is_some() && matches!(s.surface, Surface::Scene | Surface::Water)
}

fn mood(s: Option<&Snapshot>) -> Mood {
    match s.map(|s| s.phase) {
        Some("focus" | "gapPending") => Mood::Focus,
        Some("break") => Mood::Break,
        _ => Mood::Idle,
    }
}

pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    if s.surface == Surface::Scene {
        cx.no_focus_rescue();
    }
    let ui = Ui::install(cx);
    let mut layer = Vec::new();
    let on_scene = s.surface == Surface::Scene && s.snapshot().is_some();
    let full = under_bar(s);
    let height = bar_height(s, &ui, cx.titlebar_inset());
    let bar = header(s, cx, &ui, on_scene, &mut layer);
    let body = body(s, cx);
    let mut app = col().key("app").w_full().h_full().fill(ui.c.paper);
    if full {
        let below = height - BAR_HEIGHT;
        app = app
            .child(
                body.absolute(0.0, below)
                    .w_full()
                    .h((ui.height - below).max(0.0)),
            )
            .child(bar);
    } else {
        app = app.child(bar);
        if let Some(notice) = &s.notice {
            app = app.child(notice_bar(notice, &ui));
        }
        app = app.child(body);
    }
    if full && let Some(notice) = &s.notice {
        layer.push(
            col()
                .key("notice-layer")
                .absolute(0.0, height)
                .w_full()
                .child(notice_bar(notice, &ui)),
        );
    }
    if let Some(snap) = s.snapshot() {
        if s.surface != Surface::Water {
            water::overlay(s, &ui, height, &mut layer);
        }
        if snap.phase == "gapPending" {
            layer.push(gap_prompt(snap, &ui));
        }
        if let Some(sheet) = extra_sheet(s, &ui) {
            layer.push(sheet);
        }
    }
    if let Some(prompt) = wt_shell::quit::prompt(s, cx) {
        layer.push(prompt);
    }
    with_layer(app, layer).on_window_focus(|s: &mut AppState, focused, _| {
        calendar::on_window_focus(s, focused);
        notifications::on_window_focus(s, focused);
        limits::on_window_focus(s, focused);
    })
}

/// A refused command, in words, until the person dismisses it.
fn notice_bar(notice: &str, ui: &Ui) -> El {
    row()
        .key("notice")
        .role("alert")
        .label(notice)
        .w_full()
        .px(18.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .fill(ui.c.surface)
        .child(
            text(notice)
                .key("notice/text")
                .font(ty::BODY)
                .color(ui.c.ink)
                .grow(1.0),
        )
        .child(
            Button::new("notice/dismiss", "Dismiss")
                .quiet()
                .compact()
                .on_press(|s: &mut AppState| {
                    dispatch(s, Event::DismissNotice);
                })
                .build(ui),
        )
}

/// The running clock beside "Scene" while another surface is shown, and whether it is holding.
fn nav_clock(s: &Snapshot) -> Option<(String, bool)> {
    let live = today::live(s, s.now_ms);
    match s.phase {
        "focus" | "break" => {
            let secs = (live.remaining_ms.max(0) + 999) / 1000;
            Some((
                format!("{:02}:{:02}", secs / 60, secs % 60),
                s.phase == "focus" && s.paused,
            ))
        }
        "focusOver" => Some(("25:00".into(), false)),
        _ => None,
    }
}

fn header(s: &AppState, cx: &mut Cx<AppState>, ui: &Ui, on_scene: bool, layer: &mut Vec<El>) -> El {
    let c = ui.c;
    let sky = Sky::of(mood(s.snapshot()));
    let ink = if on_scene { sky.ink } else { c.ink };
    let update = updates::shown(&s.updates);
    let buttons = cx.titlebar_inset();
    let width = ui.width - buttons;
    let wide = width > if update { WIDE_WITH_UPDATE } else { 1240.0 };
    let narrow = bar_height(s, ui, buttons) > BAR_HEIGHT;
    let pad = if wide { 18.0 } else { 12.0 };
    let mut bar = row()
        .key("bar/row")
        .w_full()
        .h(BAR_HEIGHT)
        .pl(if narrow { 0.0 } else { buttons } + pad)
        .pr(pad)
        .gap(if wide { 14.0 } else { 10.0 })
        .items_center();
    if wide {
        bar = bar.child(
            row()
                .key("brand")
                .items_center()
                .gap(8.0)
                .child(el().size(12.0, 12.0).radius(6.0).fill(c.pip).a11y_hidden())
                .child(text(TITLE).font(ty::BRAND).color(ink)),
        );
    }
    let clock = s
        .snapshot()
        .filter(|_| s.surface != Surface::Today)
        .and_then(nav_clock);
    let selected = Surface::ALL
        .iter()
        .position(|x| *x == s.surface)
        .unwrap_or(0);
    let mut switch = ViewSwitch::new("nav", "Surface").selected(selected);
    for surface in Surface::ALL {
        let mut seg = Segment::new(surface.nav_key(), surface.label());
        if surface == Surface::Today && s.surface == Surface::Scene {
            seg = seg.hint("T");
        }
        if surface == Surface::Scene
            && let Some((clock, paused)) = &clock
        {
            seg = seg.clock(Some(clock.clone())).clock_paused(*paused);
        }
        switch = switch.segment(seg);
    }
    if on_scene {
        switch = switch.on_sky(ink);
    }
    let switch = switch.build(ui, cx, |s: &mut AppState, i| {
        if let Some(surface) = Surface::ALL.get(i) {
            dispatch(s, Event::Navigate(*surface));
        }
    });
    let top = if narrow {
        Some(
            row()
                .key("bar/switch")
                .w_full()
                .h(BAR_HEIGHT)
                .pl(buttons + 12.0)
                .pr(12.0)
                .items_center()
                .child(switch),
        )
    } else {
        bar = bar.child(switch);
        None
    };
    if !narrow {
        bar = bar.child(el().grow(1.0));
    }
    let toolbar = |bar: El| {
        col()
            .key("bar")
            .role("toolbar")
            .label("Work Time")
            .w_full()
            .children(top.clone())
            .child(bar)
    };
    let Some(snap) = s.snapshot() else {
        return toolbar(bar);
    };
    let n = snap.today.pomodoros;
    let noun = if n == 1 { "Pomodoro" } else { "Pomodoros" };
    let daycount = row()
        .key("daycount")
        .role("status")
        .label(format!("{n} {noun} today"))
        .items_center()
        .gap(4.0)
        .child(el().size(9.0, 9.0).radius(4.5).fill(c.pip).a11y_hidden())
        .child(
            text(if wide || (!update && width > 1000.0) {
                format!("{n} {noun} today")
            } else {
                n.to_string()
            })
            .font(ty::SMALL)
            .color(if on_scene { ink } else { c.soft })
            .a11y_hidden(),
        );
    bar = bar.child(daycount);
    if narrow {
        bar = bar.child(el().grow(1.0));
    }
    bar = bar.children(updates::chip(s, ui, layer));
    bar = bar.child(mini_button(ui, width, on_scene));
    bar = bar.child(notifications::bell(s, ui, layer));
    if s.snapshot().is_some() {
        bar = bar.child(water::header(s, ui));
    }
    if let Some(chip) = account::view(s, cx, layer) {
        bar = bar.child(chip);
    }
    toolbar(bar)
}

/// The header button that opens the mini window (US-122).
fn mini_button(ui: &Ui, bar_width: f32, on_scene: bool) -> El {
    let c = ui.c;
    let labelled = bar_width > 1100.0;
    let side = ui.target(34.0);
    let mut face = row()
        .key("mini-open")
        .h(side)
        .gap(6.0)
        .center()
        .radius(radius::ROUND)
        .help("Mini window")
        .child(icon(&wt_ui::icons::MINI, 16.0).color(c.ink).a11y_hidden());
    face = if labelled {
        face.pl(10.0).pr(12.0).child(
            text("Mini window")
                .font(ty::BUTTON_SMALL)
                .color(c.ink)
                .a11y_hidden(),
        )
    } else {
        face.w(side)
    };
    face = if on_scene {
        face.fill(Color::WHITE.alpha(0.55))
            .hover_fill(c.surface)
            .press_fill(c.line2)
    } else {
        ui.paper_button(
            face.fill(c.surface)
                .border(1.5, c.line2)
                .box_shadow(shadow::lip(0.1)),
        )
    };
    let mut acts = Acts::default();
    acts.press(|s: &mut AppState| s.shell.open_mini());
    hl::Button::new(face)
        .label("Mini window")
        .with_acts(acts)
        .build()
}

fn body(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let content = match s.engine() {
        EngineStatus::Failed(message) => open_failed(message, cx),
        EngineStatus::Ready(_) => {
            let screen = SCREENS
                .iter()
                .find(|(surface, _)| *surface == s.surface)
                .map(|(_, view)| *view)
                .unwrap_or(SCREENS[0].1);
            screen(s, cx)
        }
        EngineStatus::Opening | EngineStatus::Detached => el().key("screen").w_full().h_full(),
    };
    col()
        .key("body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(content)
}

/// The profile could not be opened: say so instead of showing empty surfaces that look like a
/// fresh day.
fn open_failed(message: &str, cx: &mut Cx<AppState>) -> El {
    let ui = Ui::install(cx);
    col()
        .key("screen")
        .role("alert")
        .label("Work Time couldn't open its data")
        .w_full()
        .h_full()
        .center()
        .gap(8.0)
        .px(24.0)
        .child(
            text("Work Time couldn't open its data")
                .key("screen/title")
                .font(ty::DIALOG_TITLE)
                .color(ui.c.ink),
        )
        .child(
            text(message)
                .key("screen/error")
                .font(ty::BODY)
                .color(ui.c.soft)
                .wrap()
                .max_w(560.0),
        )
}

fn countdown(ms: i64) -> String {
    let secs = (ms.max(0) + 999) / 1000;
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

fn card(ui: &Ui, key: &str, title: &str) -> El {
    col()
        .key(format!("{key}/card"))
        .role("alertdialog")
        .label(title)
        .w(460.0)
        .max_w(ui.width - 32.0)
        .padding(24.0)
        .gap(10.0)
        .radius(20.0)
        .fill(ui.c.surface)
        .box_shadow(shadow::lip(0.12))
}

fn scrim(key: &str, card: El) -> El {
    col()
        .key(key)
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .fill(Color::BLACK.alpha(0.28))
        .child(card)
}

/// Away past the gap threshold during a focus: keep the time as focus or discard it. The clock
/// waits for the answer, so the question can't be dismissed.
fn gap_prompt(snap: &Snapshot, ui: &Ui) -> El {
    let away = ((snap.away_ms.unwrap_or(0) as f64 / 60_000.0).round() as i64).max(1);
    let title = format!("Away {away} min: keep or discard?");
    let body = format!(
        "Keep counts the time away as focus. Discard picks the countdown back up at {}. The clock waits for your answer.",
        countdown(snap.remaining_ms.unwrap_or(0))
    );
    let card = card(ui, "gap", &title)
        .modal_trap()
        .child(
            text(title.clone())
                .key("gap/title")
                .font(ty::DIALOG_TITLE)
                .color(ui.c.ink)
                .wrap()
                .w_full(),
        )
        .child(
            text(body)
                .key("gap/body")
                .font(ty::BODY)
                .color(ui.c.soft)
                .wrap()
                .w_full(),
        )
        .child(
            row()
                .mt(8.0)
                .gap(8.0)
                .justify_end()
                .w_full()
                .child(
                    Button::new("gap/discard", "Discard the time")
                        .quiet()
                        .autofocus()
                        .on_press(|s: &mut AppState| s.answer_gap(GapAnswer::Discard))
                        .build(ui),
                )
                .child(
                    Button::new("gap/keep", "Keep it as focus")
                        .on_press(|s: &mut AppState| s.answer_gap(GapAnswer::Keep))
                        .build(ui),
                ),
        );
    scrim("gap", card)
}

/// Right after Start break, add some of the Outside-cycle time as focus. Escape or Skip closes
/// it; the break is already running.
fn extra_sheet(s: &AppState, ui: &Ui) -> Option<El> {
    let open = s.extra.open_for.as_ref()?;
    let subject = open.task_title.as_deref().unwrap_or("Untitled");
    let title = format!("Add extra focus to {subject}?");
    let body = format!(
        "You kept going for {} min after 25:00. Add any of it as focus time; it never adds a Pomodoro. Your break is already running.",
        open.max_minutes
    );
    let field = TextField::new(
        "extra/minutes",
        "Extra focus minutes",
        |s: &mut AppState| &mut s.extra.value,
    )
    .on_submit(|s: &mut AppState, _| s.save_extra())
    .trailing(
        text(format!("of {} min", open.max_minutes))
            .key("extra/max")
            .font(ty::SMALL)
            .color(ui.c.soft),
    )
    .error(s.extra.error.clone())
    .build(ui, &s.extra.value);
    let card = card(ui, "extra", &title)
        .modal(false, |s: &mut AppState| s.extra.open_for = None)
        .child(
            text(title.clone())
                .key("extra/title")
                .font(ty::DIALOG_TITLE)
                .color(ui.c.ink)
                .wrap()
                .w_full(),
        )
        .child(
            text(body)
                .key("extra/body")
                .font(ty::BODY)
                .color(ui.c.soft)
                .wrap()
                .w_full(),
        )
        .child(field)
        .child(
            row()
                .mt(8.0)
                .gap(8.0)
                .justify_end()
                .w_full()
                .child(
                    Button::new("extra/skip", "Skip")
                        .quiet()
                        .on_press(|s: &mut AppState| s.extra.open_for = None)
                        .build(ui),
                )
                .child(
                    Button::new("extra/save", "Add minutes")
                        .on_press(|s: &mut AppState| s.save_extra())
                        .build(ui),
                ),
        );
    Some(scrim("extra", card))
}

/// Page and jump keys scroll the Activity report even when keyboard focus is on the switch.
pub fn activity_scroll_key(s: &mut AppState, key: &KeyEvent, tx: &mut Tx) -> bool {
    if s.surface != Surface::Activity
        || key.mods.cmd
        || key.mods.ctrl
        || key.mods.alt
        || !matches!(key.key, Key::PageDown | Key::PageUp | Key::Home | Key::End)
    {
        return false;
    }
    let Some(p) = s.activity.as_ref() else {
        return false;
    };
    let target = crate::activity::scroll_key(p);
    match key.key {
        Key::PageDown => tx.scroll_page(target, 1),
        Key::PageUp => tx.scroll_page(target, -1),
        Key::Home => tx.scroll_to_instant(target, 0.0, 0.0),
        Key::End => tx.scroll_to_bottom_instant(target),
        _ => return false,
    }
    true
}

fn on_key(s: &mut AppState, key: &KeyEvent, tx: &mut Tx) -> bool {
    if wt_shell::quit::on_key(s, key) {
        return true;
    }
    if s.surface == Surface::Today && key.key == Key::Escape && today::escape(s, tx) {
        return true;
    }
    let Some(event) = key_event(s, key) else {
        return false;
    };
    dispatch(s, event);
    true
}

fn setup(s: &mut AppState, waker: Waker) {
    s.inbox().set_waker(waker.clone());
    s.calendar.live().set_waker(waker.clone());
    s.notifications.live().set_waker(waker.clone());
    s.limits.live().set_waker(waker.clone());
    s.updates.live().set_waker(waker);
}

fn on_poll(s: &mut AppState, _: f64, tx: &mut Tx) -> bool {
    poll(s, tx)
}

/// A state for a window without the launch's services (the spec's own init; [`crate::launch`]
/// replaces it with the real one).
fn detached() -> AppState {
    let dir = wt_shell::lifecycle::data_dir();
    AppState::new(crate::wiring::Services {
        notifications: crate::notifications::Notifications::local(&dir),
        calendar: crate::calendar::Calendar::from_env(),
        limits: limits::Limits::local(&dir, wt_shell::timer::system_clock()),
        updates: updates::Updates::local(&dir),
        accounts: None,
    })
}

pub fn spec() -> AppSpec<AppState> {
    AppSpec {
        min_size: Some(MIN_SIZE),
        fonts: ty::FONTS,
        families: ty::FAMILIES,
        setup: Some(setup),
        poll: Some(on_poll),
        on_key: Some(on_key),
        scenes: &[
            ("today", |s| s.surface = Surface::Today),
            ("scene", |s| s.surface = Surface::Scene),
            ("history", |s| s.surface = Surface::History),
            ("water", |s| s.surface = Surface::Water),
        ],
        ..AppSpec::new(TITLE, SIZE, detached, view)
    }
}
