use crate::{
    engine::{self, Update},
    history,
    wiring::AppState,
};
use rune::{El, ScrollSpec, col, el, row, text};
use std::ops::Range;
use work_time_core::activity::{Action, CATEGORIES, MINUTE, Review, Row, Status};
use wt_ui::{Button, Ui, tokens::shadow, typography as ty};

#[derive(Default)]
pub(crate) struct Pane {
    weeks: u32,
    pending: Option<uuid::Uuid>,
    report: Option<Box<Review>>,
    minute: i64,
    error: bool,
    edit: Option<Edit>,
    limit: usize,
    by_app: bool,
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
    s.activity = Some(Pane {
        limit: 20,
        ..Default::default()
    });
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

pub fn view(p: &Pane, ui: &Ui) -> El {
    let mut page = col()
        .w_full()
        .max_w(980.0)
        .px(if ui.width < 840.0 { 20.0 } else { 40.0 })
        .py(30.0)
        .gap(16.0)
        .child(
            line()
                .child(
                    text("Weekly activity")
                        .font(ty::CLOCK_ROW)
                        .color(ui.c.ink)
                        .role("heading"),
                )
                .child(el().grow(1.0))
                .child(button("Back to history", |s| s.activity = None).build(ui)),
        );
    if p.error {
        page = page
            .child(note(
                ui,
                "Couldn’t update local activity. Turn tracking off or try again.",
            ))
            .child(
                line()
                    .child(button("Turn off", |s| request(s, Action::Off)).build(ui))
                    .child(button("Retry", |s| request(s, Action::Review)).build(ui)),
            );
    } else if let Some(r) = &p.report {
        if let Some(edit) = &p.edit {
            page = page.child(editor(ui, edit));
        } else {
            page = page
                .child(controls(ui, r.status))
                .child(
                    line()
                        .child(heading(ui, history::week_range(&r.monday)))
                        .child(el().grow(1.0))
                        .child(button("Previous week", |s| shift(s, 1)).build(ui))
                        .child(
                            button("Next week", |s| shift(s, -1))
                                .disabled(p.weeks == 0)
                                .build(ui),
                        ),
                )
                .child(summary(ui, r, p.by_app))
                .child(timeline(ui, p, r));
        }
    } else {
        page = page.child(note(ui, "Reading this week…"))
    }
    col()
        .key("activity")
        .role("region")
        .label("Weekly activity")
        .w_full()
        .h_full()
        .fill(ui.c.paper)
        .child(wt_ui::display::ruled_paper(ui, ui.height).absolute(0.0, 0.0))
        .child(
            col()
                .key(if p.edit.is_some() {
                    "activity/editor"
                } else {
                    "activity/scroll"
                })
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(row().w_full().justify_center().child(page)),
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

fn controls(ui: &Ui, status: Status) -> El {
    let (title, detail) = match status {
        Status::Off => (
            "Tracking off",
            "Once a minute, save the foreground app and idle time on this device until you quit or switch profiles. No titles, sites or keystrokes. No extra permissions or uploads.",
        ),
        Status::Unavailable => (
            "Tracking off",
            "Foreground access is unavailable. Your timer still works. Retry to track app names and idle time locally until you quit or switch profiles.",
        ),
        Status::On => (
            "Tracking on",
            "Local only, including while hidden. Five idle minutes count as Away. Browser sites stay unknown.",
        ),
        Status::Paused => (
            "Tracking paused",
            "Only the paused duration is saved. Resume to track app names and idle time on this device.",
        ),
    };
    let mut actions = line().child(heading(ui, title)).child(el().grow(1.0));
    if matches!(status, Status::On | Status::Paused) {
        actions = actions.child(
            button("Turn off", |s| request(s, Action::Off))
                .ghost()
                .build(ui),
        );
    }
    actions = actions.child(match status {
        Status::On => button("Pause tracking", |s| request(s, Action::Pause)).build(ui),
        Status::Paused => button("Resume tracking", enable).build(ui),
        _ => Button::new("activity/enable", "Enable tracking")
            .compact()
            .on_press(enable)
            .build(ui),
    });
    card(ui).child(actions).child(note(ui, detail))
}

fn summary(ui: &Ui, r: &Review, by_app: bool) -> El {
    let mut totals = line()
        .child(
            heading(ui, format!("{} active", duration(r.active)))
                .px(10.0)
                .py(4.0)
                .fill(ui.c.marker_tint)
                .radius(9.0),
        )
        .child(
            button(if by_app { "By category" } else { "By app" }, |s| {
                if let Some(p) = s.activity.as_mut() {
                    p.by_app = !p.by_app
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
    if r.deleted > 0 {
        totals = col().w_full().gap(4.0).child(totals).child(
            row()
                .w_full()
                .justify_end()
                .child(note(ui, format!("{} covered", duration(r.covered)))),
        );
    }
    let mut body = card(ui).child(totals);
    let mut groups: Vec<_> = if by_app { &r.apps } else { &r.categories }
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
    let states = format!(
        "Away {}   ·   Ignored {}   ·   Paused {}   ·   Asleep / locked {}   ·   Not tracked {}",
        duration(r.away),
        duration(r.ignored),
        duration(r.paused),
        duration(r.asleep),
        duration(r.untracked)
    );
    let total = format!(
        "{} elapsed − {} deleted = {} in the ledger. Focus is separate.",
        duration(r.wall),
        duration(r.deleted),
        duration(r.wall - r.deleted)
    );
    body.child(note(ui, states)).child(note(ui, total))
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

fn timeline(ui: &Ui, p: &Pane, r: &Review) -> El {
    let mut list = col()
        .w_full()
        .gap(10.0)
        .child(text("APPS & AWAY TIME").font(ty::SECTION).color(ui.c.soft));
    if r.rows.is_empty() {
        list = list.child(note(
            ui,
            "No activity this week. Tracked minutes appear here after the next minute ends.",
        ))
    }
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
    list
}

fn change(s: &mut AppState, f: impl FnOnce(&mut Edit)) {
    if let Some(e) = s.activity.as_mut().and_then(|p| p.edit.as_mut()) {
        f(e)
    }
}

fn editor(ui: &Ui, e: &Edit) -> El {
    let mut panel = card(ui)
        .child(heading(ui, e.row.label()))
        .child(note(ui, span(&e.range)));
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
        panel = panel.child(
            line()
                .child(
                    button("This range", |s| change(s, |e| e.all = false))
                        .disabled(!e.all)
                        .build(ui),
                )
                .child(
                    button("All weeks for this app", |s| change(s, |e| e.all = true))
                        .disabled(e.all)
                        .build(ui),
                ),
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
        panel = panel.child(adjust);
    }
    panel = panel.child(note(
        ui,
        if e.row.app.is_empty() {
            "Tag this time. It will still count as Away."
        } else if e.all {
            "Choose a default for this app, including past weeks. Range edits take priority."
        } else {
            "Choose a category for this time only."
        },
    ));
    for group in CATEGORIES.chunks(3) {
        let mut choices = line();
        for &name in group {
            choices = choices.child(
                button(name, move |s| {
                    if let Some(e) = s.activity.as_ref().and_then(|p| p.edit.as_ref()) {
                        let action = if e.all {
                            Action::Rule(e.row.app.clone(), name)
                        } else {
                            Action::Tag(e.range.clone(), name)
                        };
                        request(s, action)
                    }
                })
                .build(ui),
            );
        }
        panel = panel.child(choices);
    }
    let mut actions = line()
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
