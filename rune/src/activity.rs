use crate::{
    engine::{self, Update},
    history,
    wiring::AppState,
};
use rune::{El, ScrollSpec, col, el, row, text};
use std::ops::Range;
use work_time_core::activity::{Action, CATEGORIES, MINUTE, Review, Row, Status};
use wt_ui::{Button, Ui, tokens::shadow, typography as ty};

pub(crate) struct Pane {
    weeks: u32,
    pending: Option<uuid::Uuid>,
    report: Option<Box<Review>>,
    minute: i64,
    error: bool,
    edit: Option<Edit>,
    limit: usize,
    by_category: bool,
    scroll: ScrollChrome,
}

impl Default for Pane {
    fn default() -> Self {
        Pane {
            weeks: 0,
            pending: None,
            report: None,
            minute: 0,
            error: false,
            edit: None,
            limit: 20,
            by_category: false,
            scroll: ScrollChrome::default(),
        }
    }
}

/// Live geometry for the Activity scroll rail, updated on every scroll frame so the thumb
/// follows without re-running the view.
#[derive(Clone)]
struct ScrollChrome {
    thumb: rune::Live<[f32; 4]>,
    visible: rune::Live<f32>,
    metrics: rune::Live<[f32; 4]>,
}

impl Default for ScrollChrome {
    fn default() -> Self {
        Self {
            thumb: rune::Live::new([5.0, 12.0, 8.0, 0.0]),
            visible: rune::Live::new(0.0),
            metrics: rune::Live::new([0.0; 4]),
        }
    }
}

#[derive(Debug)]
pub struct Reply {
    id: uuid::Uuid,
    report: Option<Box<Review>>,
}

struct Edit {
    row: Row,
    range: Range<i64>,
    all: bool,
    confirm: Option<Confirm>,
}

#[derive(Clone, Copy)]
enum Confirm {
    Ignore,
    Delete,
}

pub fn open(s: &mut AppState) {
    s.activity = Some(Pane::default());
    request(s, Action::Review);
}

fn request(s: &mut AppState, action: Action) {
    let Some(snap) = s.snapshot() else { return };
    let profile = snap.profile.clone();
    let minute = snap.now_ms / MINUTE;
    let inbox = s.inbox().clone();
    let Some(p) = s.activity.as_mut() else { return };
    let id = uuid::Uuid::now_v7();
    let weeks = p.weeks;
    p.pending = Some(id);
    p.minute = minute;
    p.error = false;
    p.edit = None;
    if !s.shell.timer().is_some_and(|timer| {
        timer.read(move |e, now| {
            let report = engine::still_open(e, Some(&profile))
                .and_then(|_| e.activity(now, weeks, action))
                .ok()
                .map(Box::new);
            inbox.push(Update::Activity(Reply { id, report }));
        })
    }) {
        p.error = true;
        p.pending = None;
    }
}

pub fn receive(s: &mut AppState, reply: Reply) -> bool {
    let Some(p) = s.activity.as_mut().filter(|p| p.pending == Some(reply.id)) else {
        return false;
    };
    p.pending = None;
    p.error = reply.report.is_none();
    p.report = reply.report;
    true
}

pub fn poll(s: &mut AppState) {
    if let Some(p) = &s.activity
        && p.pending.is_none()
        && p.edit.is_none()
        && s.snapshot()
            .is_some_and(|snap| snap.now_ms / MINUTE != p.minute)
    {
        request(s, Action::Review);
    }
}

fn enable(s: &mut AppState) {
    #[cfg(not(test))]
    let source = work_time_foreground::sample;
    #[cfg(test)]
    let source = || work_time_core::activity::Sample::App("Minecraft".into(), 0);
    request(s, Action::Enable(Box::new(source)));
}

fn duration(m: i64) -> String {
    if m < 60 {
        format!("{m} min")
    } else {
        format!("{}h {:02}m", m / 60, m % 60)
    }
}

fn note(ui: &Ui, words: impl Into<String>) -> El {
    text(words.into()).font(ty::BODY).color(ui.c.soft).wrap()
}

fn lede(ui: &Ui, words: impl Into<String>) -> El {
    text(words.into()).font(ty::BODY).color(ui.c.ink).wrap()
}

fn heading(ui: &Ui, words: impl Into<String>) -> El {
    text(words.into())
        .font(ty::PILL)
        .color(ui.c.ink)
        .role("heading")
        .wrap()
}

fn line() -> El {
    row().w_full().center_y().gap(10.0)
}

fn card(ui: &Ui) -> El {
    col()
        .w_full()
        .px(20.0)
        .py(16.0)
        .gap(10.0)
        .radius(18.0)
        .fill(ui.c.surface)
        .border(1.5, ui.c.line)
        .box_shadow(shadow::lip(0.08))
}

fn button(label: &str, f: impl Fn(&mut AppState) + 'static) -> Button {
    Button::new(format!("activity/{label}"), label)
        .compact()
        .quiet()
        .on_press(f)
}

fn page(ui: &Ui) -> El {
    col()
        .w_full()
        .max_w(980.0)
        .px(if ui.width < 840.0 { 20.0 } else { 40.0 })
        .py(30.0)
        .gap(16.0)
        .child(
            text("Activity")
                .key("activity/title")
                .font(ty::CLOCK_ROW)
                .color(ui.c.ink)
                .role("heading"),
        )
}

fn scroll_rail(ui: &Ui, p: &ScrollChrome, scroll_key: &str) -> El {
    let thumb = el()
        .key("activity/thumb")
        .absolute(0.0, 0.0)
        .w(8.0)
        .h(24.0)
        .radius(4.0)
        .fill(ui.c.ink.alpha(0.28))
        .live_rect(&p.thumb)
        .live_opacity(&p.visible)
        .a11y_hidden();
    let key = scroll_key.to_owned();
    let metrics = p.metrics.clone();
    col()
        .key("activity/rail")
        .w(18.0)
        .h_full()
        .py(12.0)
        .items_center()
        .wheel_scrolls(scroll_key)
        .on_drag_any(move |drag: &mut rune::Drag, tx: &mut rune::Tx| {
            if !matches!(drag.phase, rune::Phase::Down | rune::Phase::Move) {
                return;
            }
            let [offset, max, viewport, _] = metrics.get();
            if max <= 0.5 || viewport <= 0.0 || drag.h <= 24.0 {
                return;
            }
            let track = drag.h - 24.0;
            let thumb_h = (track * viewport / (viewport + max)).clamp(28.0, track);
            let travel = (track - thumb_h).max(0.0);
            if travel <= 0.0 {
                return;
            }
            let current_top = 12.0 + (offset / max).clamp(0.0, 1.0) * travel;
            if drag.phase == rune::Phase::Down {
                drag.data = if drag.y >= current_top && drag.y <= current_top + thumb_h {
                    drag.y - current_top
                } else {
                    thumb_h * 0.5
                };
            }
            let top = (drag.y - drag.data - 12.0).clamp(0.0, travel);
            let target = f64::from(top / travel * max);
            tx.scroll_to_instant_f64(key.clone(), 0.0, target);
        })
        .child(
            el().key("activity/track")
                .w(6.0)
                .grow(1.0)
                .min_h(0.0)
                .radius(3.0)
                .fill(ui.c.quiet)
                .live_opacity(&p.visible)
                .a11y_hidden(),
        )
        .child(thumb)
}

fn shell(ui: &Ui, scroll_key: &str, page: El, chrome: &ScrollChrome) -> El {
    let view = chrome.clone();
    col()
        .key("activity")
        .role("region")
        .label("Activity")
        .w_full()
        .h_full()
        .fill(ui.c.paper)
        .child(wt_ui::display::ruled_paper(ui, ui.height).absolute(0.0, 0.0))
        .child(
            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(
                    col()
                        .key(scroll_key)
                        .grow(1.0)
                        .min_w(0.0)
                        .h_full()
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .on_scroll_offset(move |pos: rune::ScrollPos| {
                            let viewport = pos.viewport[1].max(0.0);
                            let max = pos.max[1].max(0.0);
                            let overflow = max > 0.5 && viewport > 0.0;
                            view.visible.set(if overflow { 1.0 } else { 0.0 });
                            view.metrics
                                .set([pos.offset[1].max(0.0), max, viewport, 0.0]);
                            if !overflow {
                                view.thumb.set([5.0, 12.0, 8.0, 0.0]);
                                return;
                            }
                            let track = (viewport - 24.0).max(0.0);
                            let content = viewport + max;
                            let height = (track * viewport / content).clamp(28.0, track);
                            let travel = (track - height).max(0.0);
                            let frac = (pos.offset[1] / max).clamp(0.0, 1.0);
                            let y = 12.0 + frac * travel;
                            view.thumb.set([5.0, y, 8.0, height]);
                        })
                        .child(row().w_full().justify_center().child(page)),
                )
                .child(scroll_rail(ui, chrome, scroll_key)),
        )
}

/// The Activity region before its first review arrives.
pub fn scroll_key(p: &Pane) -> &'static str {
    if p.edit.is_some() {
        "activity/editor"
    } else {
        "activity/scroll"
    }
}

pub fn loading(ui: &Ui) -> El {
    let mut page = page(ui);
    page = page.child(note(ui, "Reading this week…").key("activity/loading"));
    shell(ui, "activity/scroll", page, &ScrollChrome::default())
}

fn has_records(r: &Review) -> bool {
    !r.rows.is_empty()
        || !r.excluded.is_empty()
        || r.active > 0
        || r.away > 0
        || r.ignored > 0
        || r.paused > 0
        || r.asleep > 0
        || r.deleted > 0
}

pub fn view(p: &Pane, ui: &Ui) -> El {
    let mut page = page(ui);
    let pending = p.pending.is_some();
    if p.error {
        page = page.child(
            card(ui)
                .key("activity/error")
                .child(heading(ui, "Couldn’t update local activity"))
                .child(note(
                    ui,
                    "Turn tracking off or try again. Your timer still works.",
                ))
                .child(
                    line()
                        .child(
                            button("Turn off", |s| request(s, Action::Off))
                                .disabled(pending)
                                .build(ui),
                        )
                        .child(
                            button("Retry", |s| request(s, Action::Review))
                                .disabled(pending)
                                .build(ui),
                        ),
                ),
        );
    } else if let Some(r) = &p.report {
        if let Some(edit) = &p.edit {
            page = page.child(editor(ui, edit).key("activity/editor-card"));
        } else if r.status == Status::Off && !has_records(r) {
            page = page
                .child(off_empty(ui, pending).key("activity/off-empty"))
                .child(week_nav(ui, r, p.weeks == 0, pending));
        } else {
            page = page
                .child(controls(ui, r, pending).key("activity/controls"))
                .child(week_nav(ui, r, p.weeks == 0, pending))
                .child(summary(ui, r, p.by_category, p.weeks == 0).key("activity/summary"));
            if let Some(list) = timeline(ui, p, r) {
                page = page.child(list.key("activity/timeline"));
            }
        }
    } else {
        page = page.child(note(ui, "Reading this week…").key("activity/loading"));
    }
    shell(ui, scroll_key(p), page, &p.scroll)
}

fn week_nav(ui: &Ui, r: &Review, current_week: bool, pending: bool) -> El {
    line()
        .key("activity/week")
        .child(heading(ui, history::week_range(&r.monday)))
        .child(el().grow(1.0))
        .child(
            button("Previous week", |s| shift(s, 1))
                .disabled(pending)
                .build(ui),
        )
        .child(
            button("Next week", |s| shift(s, -1))
                .disabled(current_week || pending)
                .build(ui),
        )
}

fn off_empty(ui: &Ui, pending: bool) -> El {
    card(ui)
        .py(20.0)
        .gap(12.0)
        .child(heading(ui, "Tracking is off"))
        .child(lede(
            ui,
            "Turn it on to see which apps held your attention this week, and how much time you spent in each.",
        ))
        .child(note(
            ui,
            "Kept on this device only: once a minute, Work Time notes the foreground app name and idle time — never window titles, sites, or keystrokes. Nothing is uploaded.",
        ))
        .child(
            Button::new("activity/enable", "Enable tracking")
                .on_press(enable)
                .disabled(pending)
                .build(ui),
        )
}

fn shift(s: &mut AppState, delta: i32) {
    if let Some(p) = &mut s.activity {
        p.weeks = p.weeks.saturating_add_signed(delta);
        p.report = None;
        p.limit = 20;
        request(s, Action::Review)
    }
}

fn controls(ui: &Ui, r: &Review, pending: bool) -> El {
    let (title, detail, action) = match r.status {
        Status::Off => (
            "Tracking is off",
            "Past tracked minutes stay here. Turn tracking on to record new minutes on this device.",
            Button::new("activity/enable", "Enable tracking")
                .compact()
                .on_press(enable)
                .disabled(pending)
                .build(ui),
        ),
        Status::Unavailable => (
            "Tracking unavailable",
            "Foreground access isn’t available, so no app minutes are being saved. Your timer still works. Try again to track foreground apps on this device.",
            Button::new("activity/enable", "Try again")
                .compact()
                .on_press(enable)
                .disabled(pending)
                .build(ui),
        ),
        Status::On => (
            "Tracking on",
            "Once a minute, Work Time notes the foreground app and idle time. Only the app in front counts — apps open in the background add no minutes. Kept on this device; no titles, sites, or keystrokes are saved.",
            Button::new("activity/pause-tracking", "Pause tracking")
                .compact()
                .on_press(|s| request(s, Action::Pause))
                .disabled(pending)
                .build(ui),
        ),
        Status::Paused => (
            "Tracking paused",
            "Only the paused time is being saved. Resume to record the foreground app again; minutes already saved stay here.",
            Button::new("activity/resume-tracking", "Resume tracking")
                .compact()
                .on_press(enable)
                .disabled(pending)
                .build(ui),
        ),
    };
    let mut actions = line().child(heading(ui, title)).child(el().grow(1.0));
    if matches!(r.status, Status::On | Status::Paused) {
        actions = actions.child(
            button("Turn off", |s| request(s, Action::Off))
                .ghost()
                .disabled(pending)
                .build(ui),
        );
    }
    card(ui)
        .child(actions.child(action))
        .child(note(ui, detail))
}

fn summary(ui: &Ui, r: &Review, by_category: bool, current_week: bool) -> El {
    let totals = line()
        .child(
            heading(ui, format!("{} active", duration(r.active)))
                .px(10.0)
                .py(4.0)
                .fill(ui.c.marker_tint)
                .radius(9.0),
        )
        .child(
            button(if by_category { "By app" } else { "By category" }, |s| {
                if let Some(p) = s.activity.as_mut() {
                    p.by_category = !p.by_category
                }
            })
            .ghost()
            .disabled(r.active == 0)
            .build(ui),
        )
        .child(el().grow(1.0))
        .child(heading(ui, format!("{} focus", duration(r.focus))))
        .child(note(
            ui,
            format!(
                "{} Pomodoro{}",
                r.pomodoros,
                if r.pomodoros == 1 { "" } else { "s" }
            ),
        ));
    let mut body = card(ui).child(totals).child(note(
        ui,
        "Focus is separate from app time and never added to active time.",
    ));
    if r.active == 0 {
        let copy = if r.rows.is_empty() {
            match r.status {
                Status::On if current_week => {
                    "No app minutes yet. The first appears after the next minute ends."
                }
                Status::Paused if current_week => {
                    "No app minutes yet. Resume tracking; the first appears after the next minute ends."
                }
                _ if current_week => "No foreground app minutes this week.",
                _ => "No app minutes were recorded for this week.",
            }
        } else if current_week {
            "No foreground app minutes this week."
        } else {
            "No app minutes were recorded for this week."
        };
        body = body.child(note(ui, copy));
    }
    let mut groups: Vec<_> = if by_category { &r.categories } else { &r.apps }
        .iter()
        .collect();
    groups.sort_by_key(|(_, m)| std::cmp::Reverse(**m));
    for (label, m) in groups {
        body = body.child(
            line()
                .child(
                    text(format!("{label} · {}", duration(*m)))
                        .font(ty::BUTTON)
                        .color(ui.c.ink)
                        .w(215.0)
                        .wrap(),
                )
                .child(
                    row()
                        .grow(1.0)
                        .h(9.0)
                        .fill(ui.c.quiet)
                        .radius(5.0)
                        .child(el().grow(*m as f32).h(9.0).radius(5.0).fill(ui.c.marker))
                        .child(el().grow((r.active - m) as f32)),
                ),
        );
    }
    let mut parts = Vec::new();
    for (label, value) in [
        ("Away", r.away),
        ("Ignored", r.ignored),
        ("Paused", r.paused),
        ("Asleep / locked", r.asleep),
        ("Removed", r.deleted),
        ("Not tracked", r.untracked),
    ] {
        if value > 0 {
            parts.push(format!("{label} {}", duration(value)));
        }
    }
    if !parts.is_empty() {
        body = body.child(note(ui, parts.join("  ·  ")));
    }
    if r.untracked > 0 {
        body = body.child(note(
            ui,
            if current_week {
                "Not tracked is time this week before tracking started or while Work Time wasn’t open."
            } else {
                "Not tracked is time that week before tracking started or while Work Time wasn’t open."
            },
        ));
    }
    if r.deleted > 0 {
        body = body.child(note(
            ui,
            format!("{} of focus covered", duration(r.covered)),
        ));
    }
    body
}

fn span(range: &Range<i64>) -> String {
    let day = history::day_parts(&history::local_day(range.start));
    format!(
        "{} {}  ·  {}  ·  {}",
        day.short,
        day.date,
        history::span(range.start, range.end),
        duration((range.end - range.start) / MINUTE)
    )
}

fn timeline(ui: &Ui, p: &Pane, r: &Review) -> Option<El> {
    if r.rows.is_empty() && r.excluded.is_empty() {
        return None;
    }
    let mut list = col().w_full().gap(10.0).child(
        row()
            .w_full()
            .center_y()
            .gap(8.0)
            .child(text("APPS & AWAY TIME").font(ty::SECTION).color(ui.c.soft))
            .child(el().grow(1.0))
            .child(
                text("Newest first · one row per foreground stretch")
                    .font(ty::SMALL)
                    .color(ui.c.soft),
            ),
    );
    for item in r.rows.iter().take(p.limit) {
        let row = item.clone();
        let label = row.label();
        let caption = if row.category.is_empty() {
            label.clone()
        } else {
            format!("{label} · {}", row.category)
        };
        let brief = label.chars().take(24).collect::<String>();
        list = list.child(
            card(ui).child(
                line()
                    .child(
                        col()
                            .min_w(0.0)
                            .grow(1.0)
                            .gap(5.0)
                            .child(text(caption).color(ui.c.ink).font(ty::BUTTON).wrap())
                            .child(note(ui, span(&row.range))),
                    )
                    .child(
                        Button::new(
                            format!("activity/edit/{}", row.range.start),
                            format!("Edit {brief}"),
                        )
                        .quiet()
                        .compact()
                        .on_press(move |s: &mut AppState| {
                            if let Some(p) = s.activity.as_mut() {
                                p.edit = Some(Edit {
                                    range: row.range.clone(),
                                    row: row.clone(),
                                    all: false,
                                    confirm: None,
                                });
                            }
                        })
                        .build(ui),
                    ),
            ),
        );
    }
    if p.limit < r.rows.len() {
        list = list.child(
            button("Show more", |s| {
                if let Some(p) = &mut s.activity {
                    p.limit += 20
                }
            })
            .build(ui),
        )
    }
    for app in &r.excluded {
        let name = app.clone();
        list = list.child(
            line()
                .child(note(ui, format!("Ignored · {app}")).grow(1.0))
                .child(
                    Button::new(format!("activity/restore/{app}"), "Stop ignoring")
                        .quiet()
                        .compact()
                        .on_press(move |s: &mut AppState| request(s, Action::Restore(name.clone())))
                        .build(ui),
                ),
        );
    }
    Some(list)
}

fn change(s: &mut AppState, f: impl FnOnce(&mut Edit)) {
    if let Some(e) = s.activity.as_mut().and_then(|p| p.edit.as_mut()) {
        f(e)
    }
}

fn scope_button(ui: &Ui, label: &str, selected: bool, f: impl Fn(&mut AppState) + 'static) -> El {
    let mut b = Button::new(format!("activity/scope/{label}"), label).compact();
    if !selected {
        b = b.quiet();
    }
    b.on_press(f).build(ui)
}

fn editor(ui: &Ui, e: &Edit) -> El {
    let current = if e.row.category.is_empty() {
        if e.row.app.is_empty() {
            "Away"
        } else {
            "Other"
        }
    } else {
        e.row.category.as_str()
    };
    let mut panel = card(ui)
        .gap(12.0)
        .child(heading(ui, e.row.label()).key("activity/editor/title"))
        .child(note(ui, span(&e.range)).key("activity/editor/span"));
    if let Some(confirm) = e.confirm {
        let (label, explain) = match confirm {
            Confirm::Delete => (
                "Delete range",
                "Remove these minutes permanently from activity only? Your focus history stays intact.",
            ),
            Confirm::Ignore => (
                "Ignore app",
                "Erase this app’s past activity and ignore it from now on? You can stop ignoring it later, but its previous details can’t be restored.",
            ),
        };
        return panel.child(note(ui, explain)).child(
            line()
                .child(button("Cancel", |s| change(s, |e| e.confirm = None)).build(ui))
                .child(
                    button(label, move |s| {
                        if let Some(e) = s.activity.as_ref().and_then(|p| p.edit.as_ref()) {
                            let action = match confirm {
                                Confirm::Delete => Action::Delete(e.range.clone()),
                                Confirm::Ignore => Action::Ignore(e.row.app.clone()),
                            };
                            request(s, action);
                        }
                    })
                    .danger()
                    .build(ui),
                ),
        );
    }
    if !e.row.app.is_empty() {
        panel = panel
            .child(
                text("APPLY TO")
                    .font(ty::SECTION)
                    .color(ui.c.soft)
                    .key("activity/editor/scope-label"),
            )
            .child(
                line()
                    .key("activity/editor/scope")
                    .child(scope_button(ui, "This range", !e.all, |s| {
                        change(s, |e| e.all = false)
                    }))
                    .child(scope_button(ui, "All weeks for this app", e.all, |s| {
                        change(s, |e| e.all = true)
                    })),
            )
            .child(
                note(
                    ui,
                    if e.all {
                        format!(
                            "Changes every recorded week for {}. One-off range edits still win.",
                            e.row.label()
                        )
                    } else {
                        "Changes only this time range. Choose All weeks for this app to set a default."
                            .into()
                    },
                )
                .key("activity/editor/scope-note"),
            );
    }
    if !e.all && e.row.range.end - e.row.range.start > MINUTE {
        let mut adjust = line();
        for (name, start, delta) in [
            ("Start −1", true, -MINUTE),
            ("Start +1", true, MINUTE),
            ("End −1", false, -MINUTE),
            ("End +1", false, MINUTE),
        ] {
            let mut range = e.range.clone();
            if start {
                range.start += delta
            } else {
                range.end += delta
            }
            let invalid = range.start < e.row.range.start
                || range.end > e.row.range.end
                || range.start >= range.end;
            adjust = adjust.child(
                button(name, move |s| change(s, |e| e.range = range.clone()))
                    .disabled(invalid)
                    .build(ui),
            );
        }
        panel = panel.child(adjust.key("activity/editor/adjust"));
    }
    panel = panel.child(
        row()
            .key("activity/editor/category")
            .w_full()
            .center_y()
            .gap(8.0)
            .child(text("CATEGORY").font(ty::SECTION).color(ui.c.soft))
            .child(el().grow(1.0))
            .child(note(ui, format!("Current: {current}"))),
    );
    if e.row.app.is_empty() {
        panel = panel.child(
            note(
                ui,
                "Tagging this time does not change that it counts as Away.",
            )
            .key("activity/editor/away-note"),
        );
    }
    for group in CATEGORIES.chunks(3) {
        let mut choices = line();
        for &name in group {
            let selected = e.row.category == name;
            let mut b = Button::new(format!("activity/category/{name}"), name).compact();
            if !selected {
                b = b.quiet();
            }
            b = b.on_press(move |s: &mut AppState| {
                if let Some(e) = s.activity.as_ref().and_then(|p| p.edit.as_ref()) {
                    if !e.all && e.row.category == name {
                        return;
                    }
                    let action = if e.all {
                        Action::Rule(e.row.app.clone(), name)
                    } else {
                        Action::Tag(e.range.clone(), name)
                    };
                    request(s, action)
                }
            });
            choices = choices.child(b.build(ui));
        }
        panel = panel.child(choices.key(format!("activity/editor/categories/{}", group[0])));
    }
    let mut actions = line()
        .key("activity/editor/actions")
        .child(
            button("Cancel", |s| {
                if let Some(p) = &mut s.activity {
                    p.edit = None
                }
            })
            .build(ui),
        )
        .child(el().grow(1.0));
    if !e.row.app.is_empty() {
        actions = actions.child(
            button("Ignore app", |s| {
                change(s, |e| e.confirm = Some(Confirm::Ignore))
            })
            .ghost()
            .build(ui),
        )
    }
    if !e.all {
        actions = actions.child(
            button("Delete range", |s| {
                change(s, |e| e.confirm = Some(Confirm::Delete))
            })
            .ghost()
            .build(ui),
        )
    }
    panel.child(actions)
}
