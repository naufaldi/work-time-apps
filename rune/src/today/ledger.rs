//! The ledger page: the phase headline, quick add, Start fresh, the to-do rows and the Archive
//! link. An 860pt ledger column on ruled paper.

use std::collections::BTreeSet;

use rune::{El, Family, Key, KeyEvent, TextStyle, Tx, col, el, icon, memo, row, text};
use rune_headless::{self as hl, Acts};
use work_time_core::model::{Snapshot, TaskView};
use wt_ui::tokens::{radius, rgb, rgba, shadow};
use wt_ui::typography as ty;
use wt_ui::{
    Breakpoint, DoneCheckbox, Tactile, TactileButton, TextField, Ui, add_button, clock,
    icon_button, icons, marker, pips, section_label,
};

use super::copy::{
    completion_line, effort, fresh_note, fresh_offer, hhmm, in_play, live, past_focus_receipt,
    title_problem, todo_count,
};
use super::{Beside, FieldError, Host, TodayCommand, act, tidy};

/// The focus red of the active row's clock (`--focus-a`).
const FOCUS_A: u32 = 0xE2502F;

pub(super) const ADD_INPUT: &str = "today/add-input";
pub(super) const ARCHIVE_LINK: &str = "today/archive-link";

pub(super) fn title_key(id: &str) -> String {
    format!("today/title/{id}")
}

pub(super) fn row_key(id: &str) -> String {
    format!("today/row/{id}")
}

/// What phase the ledger is in, read once from the snapshot.
struct Phase<'a> {
    running: bool,
    can_start: bool,
    complete: bool,
    ready: bool,
    receipt: Option<String>,
    active: Option<&'a TaskView>,
}

fn phase(s: &Snapshot, now: i64) -> Phase<'_> {
    let running = s.phase == "focus";
    let can_start = s.phase != "break" && s.phase != "gapPending";
    let receipt = if s.phase == "focusOver" {
        past_focus_receipt(s.gap_start_ms, now)
    } else {
        None
    };
    let complete = s.phase == "focusOver" && receipt.is_none();
    let active = if running {
        s.tasks
            .iter()
            .find(|t| Some(t.id.as_str()) == s.task_id.as_deref())
    } else {
        None
    };
    Phase {
        running,
        can_start,
        complete,
        ready: can_start && !running && !complete,
        receipt,
        active,
    }
}

/// The control focus lands on when the one it was on goes away.
pub(super) fn phase_target(s: &Snapshot, now: i64) -> &'static str {
    let p = phase(s, now);
    if p.complete {
        "today/start-break"
    } else if p.running {
        "today/pause"
    } else if s.phase == "break" {
        "today/break-heading"
    } else if p.receipt.is_some() {
        "today/receipt-break"
    } else if p.ready {
        "today/start-untitled"
    } else {
        ADD_INPUT
    }
}

/// Wraps the phase's focus target so a timer control that goes away (a focus ending, a break
/// starting) hands focus to the next phase's control instead of the window's first field.
pub(super) const PHASE_FOCUS: &str = "today/phase-focus";

fn timer_control(target: &str, key: &str, control: El, full: bool) -> El {
    let control = control.focus_return(PHASE_FOCUS);
    if key != target {
        return control;
    }
    let slot = row().key(PHASE_FOCUS);
    if full { slot.w_full() } else { slot }.child(control)
}

/// To-dos in the order they appear, for the ledger's arrow keys.
fn row_order<'a>(s: &'a Snapshot, p: &Phase<'a>) -> Vec<&'a str> {
    let mut ids: Vec<&str> = p.active.iter().map(|t| t.id.as_str()).collect();
    let rest = |done: bool| {
        s.tasks
            .iter()
            .filter(move |t| Some(t.id.as_str()) != p.active.map(|a| a.id.as_str()))
            .filter(move |t| t.done_at.is_some() == done)
            .map(|t| t.id.as_str())
    };
    ids.extend(rest(false));
    ids.extend(rest(true));
    ids
}

fn sentence(ui: &Ui) -> TextStyle {
    let size = (ui.width * 0.05).clamp(30.0, 42.0);
    TextStyle::new(size, 700.0)
        .family(Family::Named(ty::HEADLINE_FAMILY))
        .lh(size * 1.14)
        .tracking(-0.028 * size)
}

/// To-dos Tidy up can delete, in the order they appear.
pub(super) fn tidy_order(s: &Snapshot, now: i64) -> Vec<&str> {
    let mut ids = row_order(s, &phase(s, now));
    ids.retain(|id| !in_play(s, id));
    ids
}

pub(super) fn ledger<S: Host>(s: &S, ui: &Ui, layer: &mut Vec<El>) -> El {
    let snap = s.snapshot();
    let now = s.now_ms();
    let p = phase(snap, now);
    let narrow = ui.breakpoint <= Breakpoint::Narrow;
    let open: Vec<&TaskView> = snap
        .tasks
        .iter()
        .filter(|t| t.done_at.is_none() && Some(t.id.as_str()) != p.active.map(|a| a.id.as_str()))
        .collect();
    let done: Vec<&TaskView> = snap
        .tasks
        .iter()
        .filter(|t| t.done_at.is_some() && Some(t.id.as_str()) != p.active.map(|a| a.id.as_str()))
        .collect();
    let marks = s.today().tidy.as_ref();
    let order = if marks.is_some() {
        tidy_order(snap, now)
    } else {
        row_order(snap, &p)
    };
    let stop = s
        .today()
        .roving
        .as_deref()
        .filter(|id| order.contains(id))
        .or_else(|| order.first().copied());
    let rows = Rows {
        ui,
        snap,
        now,
        p: &p,
        stop,
        marks,
        target: phase_target(snap, now),
    };

    let mut page = col()
        .key("today/ledger")
        .w_full()
        .max_w(860.0)
        .px(if narrow { 16.0 } else { 40.0 })
        .pt((ui.height * 0.05).clamp(24.0, 64.0))
        .pb(32.0);

    page = page.child(headline(s, ui, &rows));
    if snap.phase == "breakOver" {
        page = page.child(sub(ui, "Break ended"));
    }
    page = page.child(quick_add(s, ui, layer));
    let (mut triggers, mut strips) = (Vec::new(), Vec::new());
    for (key, beside) in [
        ("today/up-next", s.up_next(ui, layer)),
        ("today/ai-limits", s.ai_limits(ui, layer)),
    ] {
        match beside {
            Some(Beside::Trigger(el)) => triggers.push(el),
            Some(Beside::Strip(el)) => strips.push((key, el)),
            None => {}
        }
    }
    let offered = !tidy_order(snap, now).is_empty();
    if offered {
        if !triggers.is_empty() {
            triggers.push(tidy::rule(ui));
        }
        triggers.push(tidy::trigger::<S>(ui));
    }
    let triggers = (!triggers.is_empty()).then(|| {
        row()
            .gap(4.0)
            .center_y()
            .flex_wrap()
            .justify_end()
            .children(triggers)
    });
    if let Some(marks) = marks {
        page = page.child(tidy::bar::<S>(ui, snap, marks));
    } else if p.ready {
        let mut tools = row()
            .key("today/tools")
            .w_full()
            .items_center()
            .flex_wrap()
            .pt(8.0)
            .pb(if strips.is_empty() { 12.0 } else { 4.0 })
            .child(timer_control(
                rows.target,
                "today/start-untitled",
                link_button(
                    ui,
                    "today/start-untitled",
                    "Start focus without a task",
                    |s: &mut S, _| {
                        if act(s, TodayCommand::StartFocus { task_id: None }) {
                            s.open_scene();
                        }
                    },
                ),
                false,
            ));
        if let Some(trigger) = triggers {
            tools = tools.child(el().grow(1.0)).child(trigger);
        }
        page = page.child(tools);
    } else if let Some(trigger) = triggers {
        page = page.child(
            row()
                .key("today/tools")
                .w_full()
                .justify_end()
                .pt(8.0)
                .pb(12.0)
                .child(trigger),
        );
    }
    for (key, strip) in strips {
        page = page.child(row().key(key).w_full().pb(12.0).child(strip));
    }
    if let Some(offer) = fresh_offer(snap) {
        page = page.child(fresh_card::<S>(ui, offer.ids.len(), offer.open, offer.done));
    }
    if !open.is_empty() {
        let mut list = col()
            .key("today/open")
            .role("list")
            .label("To-dos")
            .w_full()
            .pt(16.0);
        for t in &open {
            list = list.child(rows.row::<S>(t));
        }
        page = page.child(list);
    }
    if !done.is_empty() {
        let mut list = col().key("today/done").role("list").label("Done").w_full();
        for t in &done {
            list = list.child(rows.row::<S>(t));
        }
        page = page
            .child(
                el().pt(28.0)
                    .px(16.0)
                    .pb(2.0)
                    .child(section_label(ui, "Done today and earlier")),
            )
            .child(list);
    }
    if let Some(receipt) = &p.receipt {
        page = page.child(receipt_line::<S>(ui, snap, receipt, rows.target));
    }
    page = page.child(archive_link::<S>(ui, snap.archived.len()));
    row().w_full().justify_center().child(page)
}

fn sub(ui: &Ui, words: &str) -> El {
    text(words.to_owned())
        .key("today/sub")
        .font(ty::LEAD)
        .color(ui.c.soft)
        .pb(20.0)
}

fn headline<S: Host>(s: &S, ui: &Ui, rows: &Rows<'_>) -> El {
    let snap = rows.snap;
    let p = rows.p;
    let big = |words: String| {
        text(words)
            .key("today/headline")
            .role("heading")
            .font(sentence(ui))
            .color(ui.c.ink)
            .wrap_anywhere()
    };
    if p.complete {
        let mut card = col()
            .key("today/completion")
            .w_full()
            .pb(32.0)
            .child(big(completion_line(snap.gap_start_ms)).pb(8.0));
        if let Some(title) = &snap.task_title {
            card = card.child(
                text(title.clone())
                    .key("today/completion-task")
                    .font(TextStyle::new(19.0, 700.0).family(Family::Named(ty::UI_FAMILY)))
                    .color(ui.c.ink)
                    .wrap_anywhere()
                    .pb(6.0),
            );
        }
        let note = if snap.badge {
            "Extra time isn’t counted · Break waiting"
        } else {
            "Extra time isn’t counted"
        };
        return card
            .child(text(note).font(ty::BODY).color(ui.c.soft))
            .child(
                row()
                    .pt(20.0)
                    .gap(14.0)
                    .flex_wrap()
                    .center_y()
                    .child(timer_control(
                        rows.target,
                        "today/start-break",
                        TactileButton::new(
                            "today/start-break",
                            Tactile::Go,
                            "Start 5-minute break",
                        )
                        .on_press(|s: &mut S| {
                            act(s, TodayCommand::StartBreak);
                        })
                        .build(ui),
                        false,
                    ))
                    .child(timer_control(
                        rows.target,
                        "today/start-next",
                        ghost(
                            ui,
                            "today/start-next",
                            "Start next focus",
                            "Start next focus",
                            |s: &mut S, _| {
                                act(s, TodayCommand::StartFocus { task_id: None });
                            },
                        ),
                        false,
                    )),
            );
    }
    if p.running {
        let ends = match snap.deadline_ms {
            Some(at) => format!("ends {}", hhmm(at)),
            None => "Paused".into(),
        };
        let current = match p.active {
            Some(t) => rows.row::<S>(t),
            None => rows.untitled::<S>(),
        };
        return col()
            .w_full()
            .child(big("In focus".into()).pb(10.0))
            .child(sub(ui, &ends))
            .child(
                col()
                    .key("today/current")
                    .role("list")
                    .label("Current focus")
                    .w_full()
                    .pb(24.0)
                    .child(current),
            );
    }
    let _ = s;
    match snap.phase {
        "break" => {
            let left = live(snap, rows.now).remaining_ms;
            let time = super::copy::clock(left);
            let heading = row()
                .key("today/break-heading")
                .role("heading")
                .label(format!("Break · {time} left"))
                .focusable(true)
                .tab_index(-1)
                .w_full()
                .flex_wrap()
                .center_y()
                .gap(10.0)
                .pb(24.0)
                .child(
                    text("Break ·")
                        .font(sentence(ui))
                        .color(ui.c.ink)
                        .a11y_hidden(),
                )
                .child(marker(ui, &time, true).a11y_hidden())
                .child(
                    text("left")
                        .font(sentence(ui))
                        .color(ui.c.ink)
                        .a11y_hidden(),
                );
            timer_control(rows.target, "today/break-heading", heading, true)
        }
        "gapPending" => big("You were away. Keep or discard that time?".into()).pb(24.0),
        _ => {
            let mut open = 0;
            let mut done = 0;
            for t in &rows.snap.tasks {
                if t.done_at.is_none() {
                    open += 1;
                } else {
                    done += 1;
                }
            }
            let words = if open > 0 {
                format!("{open} open today")
            } else if done > 0 {
                "Nothing left open".into()
            } else {
                "What’s first today?".into()
            };
            big(words).pb(24.0)
        }
    }
}

fn quick_add<S: Host>(s: &S, ui: &Ui, layer: &mut Vec<El>) -> El {
    let t = s.today();
    let estimate = estimate_select::<S>(ui, t.estimate, &t.estimate_menu, layer);
    let error = t
        .error
        .as_ref()
        .filter(|e| e.text == t.draft.text)
        .map(|e| e.message.clone());
    let ready = !t.draft.text.trim().is_empty();
    TextField::new("today/add", "New to-do", |s: &mut S| {
        &mut s.today_mut().draft
    })
    .placeholder("Add a to-do")
    .on_submit(add::<S>)
    .trailing(estimate)
    .trailing(add_button(ui, "today/add-submit", ready, add::<S>))
    .error(error)
    .build(ui, &t.draft)
}

fn add<S: Host>(s: &mut S, _: &mut Tx) {
    let text = s.today().draft.text.clone();
    if let Some(message) = title_problem(&text) {
        s.today_mut().error = Some(FieldError { text, message });
        return;
    }
    s.today_mut().error = None;
    let estimate = s.today().estimate;
    let title = text.trim().to_owned();
    if act(s, TodayCommand::AddTask { title, estimate }) {
        let now = s.now_ms();
        let t = s.today_mut();
        t.draft.clear();
        t.show_toast("Added to Today · timer untouched", None, now);
    }
}

fn fresh_card<S: Host>(ui: &Ui, n: usize, open: usize, done: usize) -> El {
    let c = &ui.c;
    let mut lead = row().flex_wrap().child(
        text(format!("{} from before today", todo_count(n)))
            .font(TextStyle::new(15.0, 700.0).family(Family::Named(ty::UI_FAMILY)))
            .color(c.ink),
    );
    if done > 0 {
        lead = lead.child(
            text(format!(" · {open} open, {done} done"))
                .font(TextStyle::new(15.0, 500.0).family(Family::Named(ty::UI_FAMILY)))
                .color(c.soft),
        );
    }
    row()
        .key("today/fresh")
        .w_full()
        .flex_wrap()
        .gap(10.0)
        .center_y()
        .justify_between()
        .mb(18.0)
        .pt(14.0)
        .pb(14.0)
        .pl(18.0)
        .pr(16.0)
        .radius(18.0)
        .fill(c.surface)
        .border(1.5, c.line2)
        .box_shadow(shadow::lip(0.08))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(lead)
                .child(
                    text(fresh_note(n))
                        .font(TextStyle::new(13.5, 500.0).family(Family::Named(ty::UI_FAMILY)))
                        .color(c.soft)
                        .wrap(),
                ),
        )
        .child(ghost(
            ui,
            "today/start-fresh",
            "Start fresh",
            &format!("Start fresh: archive {} from before today", todo_count(n)),
            |s: &mut S, _| start_fresh(s),
        ))
}

fn start_fresh<S: Host>(s: &mut S) {
    let Some(offer) = fresh_offer(s.snapshot()) else {
        return;
    };
    if !act(
        s,
        TodayCommand::Archive {
            task_ids: offer.ids.clone(),
        },
    ) {
        return;
    }
    let moved: Vec<String> = offer
        .ids
        .into_iter()
        .filter(|id| s.snapshot().archived.iter().any(|t| &t.id == id))
        .collect();
    if moved.is_empty() {
        return;
    }
    let now = s.now_ms();
    let message = format!("Archived {} · History kept", todo_count(moved.len()));
    s.today_mut().show_toast(message, Some(moved), now);
}

fn receipt_line<S: Host>(ui: &Ui, snap: &Snapshot, receipt: &str, target: &str) -> El {
    let mut words = receipt.to_owned();
    if let Some(title) = &snap.task_title {
        words.push_str(" · ");
        words.push_str(title);
    }
    words.push_str(" · Extra time not counted");
    col()
        .key("today/receipt")
        .w_full()
        .mt(24.0)
        .pt(12.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], ui.c.line2)
        .child(
            text(words)
                .font(TextStyle::new(14.0, 500.0).family(Family::Named(ty::UI_FAMILY)))
                .color(ui.c.soft)
                .wrap_anywhere(),
        )
        .child(timer_control(
            target,
            "today/receipt-break",
            link_button(
                ui,
                "today/receipt-break",
                "Start 5-minute break",
                |s: &mut S, _| {
                    act(s, TodayCommand::StartBreak);
                },
            ),
            false,
        ))
}

fn archive_link<S: Host>(ui: &Ui, count: usize) -> El {
    let c = &ui.c;
    let face = row()
        .key(ARCHIVE_LINK)
        .h(ui.target(44.0).max(44.0))
        .pl(16.0)
        .pr(12.0)
        .gap(8.0)
        .center_y()
        .radius(12.0)
        .hover_fill(rgba(0x3C280A, 0.035))
        .child(
            text("ARCHIVE")
                .font(ty::SECTION)
                .color(c.soft)
                .a11y_hidden(),
        )
        .child(
            row()
                .px(7.0)
                .radius(radius::ROUND)
                .fill(rgba(0x3C280A, 0.07))
                .child(
                    text(count.to_string())
                        .font(ty::SMALL)
                        .color(c.soft)
                        .a11y_hidden(),
                ),
        )
        .child(
            icon(&icons::CHEVRON_RIGHT, 12.0)
                .color(c.soft)
                .a11y_hidden(),
        );
    let mut acts = Acts::default();
    acts.press_tx(super::archive::open::<S>);
    let button = hl::Button::new(face)
        .label(format!("Archive, {}", todo_count(count)))
        .with_acts(acts)
        .build();
    row()
        .key("today/archive-row")
        .pt(20.0)
        .child(button)
        .hidden(count == 0)
}

/// A pill outlined in the line colour (`.ghost-btn`), whose accessible name may say more than
/// its words.
pub(super) fn ghost<S: 'static>(
    ui: &Ui,
    key: &str,
    words: &str,
    name: &str,
    on_press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let c = &ui.c;
    let face = row()
        .key(key.to_owned())
        .h(ui.target(40.0))
        .px(14.0)
        .radius(radius::ROUND)
        .border(1.5, c.line2)
        .hover_fill(c.ink.alpha(0.04))
        .press_fill(c.ink.alpha(0.08))
        .center()
        .child(
            text(words.to_owned())
                .font(ty::BUTTON_SMALL)
                .color(c.ink)
                .a11y_hidden(),
        );
    let mut acts = Acts::default();
    acts.press_tx(on_press);
    hl::Button::new(face)
        .label(name.to_owned())
        .with_acts(acts)
        .build()
}

/// An underlined text button (`.just button`, `.receipt button`): marker underline, 44pt tall.
fn link_button<S: 'static>(
    ui: &Ui,
    key: &str,
    words: &str,
    on_press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let face = col()
        .key(key.to_owned())
        .min_h(44.0)
        .px(2.0)
        .justify_center()
        .gap(1.0)
        .child(
            text(words.to_owned())
                .font(TextStyle::new(14.5, 700.0).family(Family::Named(ty::UI_FAMILY)))
                .color(ui.c.ink)
                .a11y_hidden(),
        )
        .child(
            el().h(4.0)
                .w_full()
                .radius(2.0)
                .fill(ui.c.marker)
                .a11y_hidden(),
        );
    let mut acts = Acts::default();
    acts.press_tx(on_press);
    hl::Button::new(face)
        .label(words.to_owned())
        .with_acts(acts)
        .build()
        .w_fit()
}

struct Rows<'a> {
    ui: &'a Ui,
    snap: &'a Snapshot,
    now: i64,
    p: &'a Phase<'a>,
    stop: Option<&'a str>,
    /// The marked to-dos while Tidy up is on.
    marks: Option<&'a BTreeSet<String>>,
    target: &'static str,
}

impl Rows<'_> {
    /// A row drawn again only when something it shows or does changed, so typing and the running
    /// clock don't rebuild the whole list. Whatever [`Rows::build`] reads belongs in the version;
    /// the current focus's row counts down, so it is always built.
    fn row<S: Host>(&self, t: &TaskView) -> El {
        if self.active(t) {
            return self.build::<S>(t);
        }
        let TaskView {
            id,
            title,
            estimate,
            done_at,
            created_at: _,
            pomodoros,
            focus_ms,
            partial_ms,
            archived_at: _,
        } = t;
        let version = (
            (title, estimate, done_at.is_some()),
            (pomodoros, focus_ms, partial_ms),
            (self.p.can_start, self.stop == Some(id.as_str())),
            (self.ui.breakpoint, self.ui.hover_none),
            (self.marked(t), in_play(self.snap, id)),
        );
        memo(row_key(id), version, || self.build::<S>(t))
    }

    /// Whether the to-do is marked, or None when Tidy up is off.
    fn marked(&self, t: &TaskView) -> Option<bool> {
        self.marks.map(|m| m.contains(&t.id))
    }

    fn active(&self, t: &TaskView) -> bool {
        self.p.running && self.snap.task_id.as_deref() == Some(t.id.as_str())
    }

    fn build<S: Host>(&self, t: &TaskView) -> El {
        let ui = self.ui;
        let c = &ui.c;
        let active = self.active(t);
        let is_done = t.done_at.is_some();
        let marked = self.marked(t);
        let locked = marked.is_some() && in_play(self.snap, &t.id);
        let id = t.id.clone();
        let check = DoneCheckbox::new(
            format!("today/done/{}", t.id),
            format!("Done: {}", t.title),
            is_done,
        )
        .disabled(marked.is_some())
        .on_toggle(move |s: &mut S| {
            act(
                s,
                TodayCommand::SetDone {
                    task_id: id.clone(),
                    done: !is_done,
                },
            );
        })
        .build(ui);
        let mut meta = row().gap(10.0).flex_wrap().center_y().pt(5.0);
        let planned = t.estimate.unwrap_or(0).max(0) as u32;
        let done_n = t.pomodoros.max(0) as u32;
        if planned.max(done_n) > 0 {
            meta = meta.child(pips(ui, done_n, planned));
        }
        if t.estimate.is_some() {
            meta = meta.child(est_chip(ui, done_n, planned, active));
        } else if active {
            meta = meta.child(text("No estimate").font(ty::SMALL).color(c.soft));
        }
        if !active || t.focus_ms > 0 {
            meta = meta.child(
                text(effort(t))
                    .key(format!("today/effort/{}", t.id))
                    .font(TextStyle::new(14.0, 500.0).family(Family::Named(ty::UI_FAMILY)))
                    .color(c.soft),
            );
        }
        if locked {
            meta = row().pt(5.0).child(tidy::stays(ui));
        }
        let mut middle = col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .child(self.title::<S>(t, is_done))
            .child(meta);
        if active {
            middle = middle.child(fuse(ui, live(self.snap, self.now).progress));
        }
        let right = if active {
            self.controls::<S>()
        } else if locked {
            row().key("end")
        } else if let Some(marked) = marked {
            tidy::mark::<S>(ui, t, marked, self.stop == Some(t.id.as_str()))
        } else if is_done {
            row().key("end")
        } else {
            let id = t.id.clone();
            TactileButton::new(
                format!("today/play/{}", t.id),
                Tactile::Play,
                format!("Start focus on {}", t.title),
            )
            .disabled(!self.p.can_start)
            .on_press(move |s: &mut S| {
                if act(
                    s,
                    TodayCommand::StartFocus {
                        task_id: Some(id.clone()),
                    },
                ) {
                    s.open_scene();
                }
            })
            .build(ui)
        };
        let r = self.frame(row_key(&t.id), active, check, middle, right);
        if marked.is_none() || locked {
            return r;
        }
        let id = t.id.clone();
        r.on_press(move |s: &mut S| tidy::toggle(s, &id))
    }

    fn frame(&self, key: String, active: bool, check: El, middle: El, right: El) -> El {
        let ui = self.ui;
        let c = &ui.c;
        let stacked = active && ui.breakpoint <= Breakpoint::Narrow;
        let mut r = if stacked {
            col()
                .key(key)
                .role("listitem")
                .w_full()
                .gap(10.0)
                .px(10.0)
                .py(14.0)
                .child(
                    row()
                        .w_full()
                        .gap(10.0)
                        .center_y()
                        .child(check)
                        .child(middle),
                )
                .child(row().w_full().justify_end().child(right))
        } else {
            row()
                .key(key)
                .role("listitem")
                .w_full()
                .gap(if ui.breakpoint <= Breakpoint::Narrow {
                    10.0
                } else {
                    16.0
                })
                .px(if ui.breakpoint <= Breakpoint::Narrow {
                    10.0
                } else {
                    16.0
                })
                .py(14.0)
                .center_y()
                .child(check)
                .child(middle)
                .child(right)
        };
        r = if active {
            r.fill(c.marker_tint)
                .radius(18.0)
                .border(1.5, rgba(0xFFC83D, 0.6))
                .shadow(10.0, 24.0, rgba(0x785A14, 0.12))
        } else {
            r.border_sides([0.0, 0.0, 1.0, 0.0], c.line)
        };
        r
    }

    fn untitled<S: Host>(&self) -> El {
        let ui = self.ui;
        let c = &ui.c;
        let check = el()
            .size(24.0, 24.0)
            .radius(radius::CHECK)
            .border(2.0, c.line2)
            .a11y_hidden();
        let middle = col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .child(
                text("Focus without a task")
                    .key("today/untitled")
                    .font(ty::ROW_TITLE)
                    .color(c.soft)
                    .truncate(),
            )
            .child(
                text("Play a to-do to name this focus")
                    .font(TextStyle::new(14.0, 500.0).family(Family::Named(ty::UI_FAMILY)))
                    .color(c.soft)
                    .pt(5.0),
            )
            .child(fuse(ui, live(self.snap, self.now).progress));
        self.frame(
            "today/row/untitled".into(),
            true,
            check,
            middle,
            self.controls::<S>(),
        )
    }

    /// The running clock, pause or resume, finish, and Scene (`.rr` on the active row).
    fn controls<S: Host>(&self) -> El {
        let ui = self.ui;
        let paused = self.snap.paused;
        let left = super::copy::clock(live(self.snap, self.now).remaining_ms);
        let narrow = ui.breakpoint <= Breakpoint::Narrow;
        let style = if narrow {
            TextStyle::new(25.0, 600.0).family(Family::Named(ty::CLOCK_FAMILY))
        } else {
            ty::CLOCK_ROW
        };
        let color = if paused { ui.c.soft } else { rgb(FOCUS_A) };
        let mut r = row().gap(if narrow { 8.0 } else { 10.0 }).center_y();
        r = r.child(
            row().key("today/row-clock").child(
                clock(&left, style, color)
                    .label(format!("{left} left"))
                    .role("timer"),
            ),
        );
        if narrow {
            r = r.child(el().grow(1.0));
        }
        let (glyph, name) = if paused {
            (&icons::PLAY, "Resume focus")
        } else {
            (&icons::PAUSE, "Pause focus")
        };
        let target = self.target;
        r.child(timer_control(
            target,
            "today/pause",
            icon_button(ui, "today/pause", glyph, name, move |s: &mut S| {
                act(
                    s,
                    if paused {
                        TodayCommand::Resume
                    } else {
                        TodayCommand::Pause
                    },
                );
            }),
            false,
        ))
        .child(timer_control(
            target,
            "today/finish",
            icon_button(
                ui,
                "today/finish",
                &icons::STOP,
                "Finish now, count as partial",
                |s: &mut S| {
                    act(s, TodayCommand::Finish);
                },
            ),
            false,
        ))
        .child(timer_control(
            target,
            "today/scene",
            TactileButton::new("today/scene", Tactile::Go, "Scene")
                .on_press(|s: &mut S| s.open_scene())
                .build(ui),
            false,
        ))
    }

    /// The to-do's title: opens the edit dialog. All titles share one Tab stop; Up, Down, Home
    /// and End move between them.
    fn title<S: Host>(&self, t: &TaskView, is_done: bool) -> El {
        let ui = self.ui;
        let c = &ui.c;
        let marked = self.marked(t);
        let color = match marked {
            _ if is_done => c.faint,
            Some(true) => c.soft,
            _ => c.ink,
        };
        let mut words = text(t.title.clone())
            .font(ty::ROW_TITLE)
            .color(color)
            .shrink()
            .min_w(0.0)
            .help_when_truncated(t.title.clone())
            .a11y_hidden();
        words = if ui.breakpoint <= Breakpoint::Narrow {
            words.wrap_anywhere().max_lines(2)
        } else {
            words.truncate()
        };
        if marked == Some(true) {
            words = words.strike(0, t.title.len(), Some(c.danger));
        } else if is_done {
            words = words.strike(0, t.title.len(), Some(c.faint));
        }
        if marked.is_some() {
            return row()
                .key(title_key(&t.id))
                .max_w_full()
                .min_w(0.0)
                .px(6.0)
                .py(2.0)
                .ml(-6.0)
                .role("label")
                .label(t.title.clone())
                .child(words);
        }
        let face = row()
            .key(title_key(&t.id))
            .max_w_full()
            .min_w(0.0)
            .gap(8.0)
            .center_y()
            .px(6.0)
            .py(2.0)
            .ml(-6.0)
            .radius(8.0)
            .hover_fill(c.ink.alpha(0.05))
            .child(words)
            .hover_group()
            .child({
                let pencil = icon(&icons::PENCIL, 14.0).color(c.faint).a11y_hidden();
                if ui.breakpoint <= Breakpoint::Narrow {
                    pencil
                } else {
                    pencil.group_opacity(0.0, 1.0)
                }
            });
        let id = t.id.clone();
        let mut acts = Acts::default();
        acts.press_tx(move |s: &mut S, tx: &mut Tx| {
            super::edit::open(s, &id, tx);
        });
        let me = t.id.clone();
        hl::Button::new(face)
            .label(format!("Edit {}", t.title))
            .with_acts(acts)
            .build()
            .tab_index(if self.stop == Some(t.id.as_str()) {
                0
            } else {
                -1
            })
            .on_key(move |s: &mut S, k: &KeyEvent, tx: &mut Tx| rove(s, &me, k, tx))
    }
}

/// Up, Down, Home and End from one title, or one mark while tidying, to another.
pub(super) fn rove<S: Host>(s: &mut S, me: &str, k: &KeyEvent, tx: &mut Tx) -> bool {
    if k.mods.cmd || k.mods.ctrl || k.mods.alt || k.mods.shift {
        return false;
    }
    let snap = s.snapshot();
    let tidying = s.today().tidy.is_some();
    let order = if tidying {
        tidy_order(snap, s.now_ms())
    } else {
        row_order(snap, &phase(snap, s.now_ms()))
    };
    let Some(at) = order.iter().position(|id| *id == me) else {
        return false;
    };
    let next = match k.key {
        Key::Up => at.saturating_sub(1),
        Key::Down => (at + 1).min(order.len() - 1),
        Key::Home => 0,
        Key::End => order.len() - 1,
        _ => return false,
    };
    let id = order[next].to_owned();
    tx.focus(
        if tidying {
            tidy::mark_key(&id)
        } else {
            title_key(&id)
        },
        true,
    );
    tx.scroll_into_view(row_key(&id));
    s.today_mut().roving = Some(id);
    true
}

fn fuse(ui: &Ui, progress: f32) -> El {
    el().key("today/fuse")
        .w_full()
        .h(5.0)
        .mt(8.0)
        .radius(3.0)
        .fill(ui.c.pip.alpha(0.16))
        .clip_rounded(3.0)
        .a11y_hidden()
        .child(
            el().h_full()
                .w_frac(progress.clamp(0.0, 1.0))
                .fill(ui.c.pip),
        )
}

/// The estimate chip `1 / 2 🍅` beside the pips (`.est`): 12pt bold in a line-coloured pill.
fn est_chip(ui: &Ui, done: u32, planned: u32, active: bool) -> El {
    let unit = match (active, planned) {
        (false, _) => "🍅",
        (true, 1) => "Pomodoro",
        (true, _) => "Pomodoros",
    };
    row()
        .px(8.0)
        .py(1.0)
        .radius(radius::ROUND)
        .border(1.5, ui.c.line2)
        .role("label")
        .label(format!("{done} of {planned} pomodoros done"))
        .child(
            text(format!("{done} / {planned} {unit}"))
                .font(TextStyle::new(12.0, 700.0).family(Family::Named(ty::UI_FAMILY)))
                .color(ui.c.ink)
                .a11y_hidden(),
        )
}

/// The quick add's optional estimate, 1 to 4 Pomodoros (P3): the trigger
/// reads "est 2 🍅", the options "2 Pomodoros".
fn estimate_select<S: Host>(
    ui: &Ui,
    current: i64,
    state: &rune_headless::SelectState,
    layer: &mut Vec<El>,
) -> El {
    use rune_headless::{Select, SelectOption};
    let c = ui.c;
    let options: Vec<SelectOption> = (1..=4)
        .map(|n: i64| {
            let label = if n == 1 {
                "1 Pomodoro".to_string()
            } else {
                format!("{n} Pomodoros")
            };
            SelectOption::new(n.to_string(), label)
        })
        .collect();
    let trigger = row()
        .h(ui.target(32.0))
        .pl(12.0)
        .pr(10.0)
        .gap(6.0)
        .center_y()
        .radius(radius::ROUND)
        .fill(c.quiet)
        .hover_fill(c.quiet.mix(c.line2, 0.35))
        .child(
            text(format!("est {current} 🍅"))
                .font(ty::SELECT)
                .color(c.ink)
                .a11y_hidden(),
        )
        .child(
            icon(&icons::CHEVRON_DOWN, 12.0)
                .color(c.ink.alpha(0.55))
                .a11y_hidden(),
        );
    let surface = col()
        .min_w(150.0)
        .padding(6.0)
        .gap(2.0)
        .radius(radius::LIST)
        .fill(c.surface)
        .border(1.5, c.line2)
        .box_shadow(shadow::lift(12.0, 28.0, 0.16));
    let option_h = ui.target(36.0);
    let current = current.to_string();
    Select::new("today/estimate")
        .label("Estimate")
        .options(&options)
        .current(Some(current.as_str()))
        .trigger(trigger)
        .surface(surface)
        .transition(
            rune::Transition::scale(wt_ui::tokens::motion::ENTER_SCALE)
                .combined(rune::Transition::opacity()),
        )
        .render_option(move |o| {
            let mut r = row()
                .w_full()
                .h(option_h)
                .px(10.0)
                .gap(12.0)
                .center_y()
                .justify_between()
                .radius(radius::OPTION)
                .child(
                    text(o.label.to_owned())
                        .font(if o.selected {
                            ty::OPTION_SELECTED
                        } else {
                            ty::OPTION
                        })
                        .color(c.ink)
                        .a11y_hidden(),
                );
            if o.highlighted {
                r = r.fill(c.marker_tint);
            }
            if o.selected {
                r = r.child(el().size(8.0, 8.0).radius(4.0).fill(c.pip).a11y_hidden());
            }
            r
        })
        .open_state(state, |s: &mut S| &mut s.today_mut().estimate_menu)
        .on_choose(|s: &mut S, id: &str, _: &mut Tx| {
            if let Ok(n) = id.parse::<i64>()
                && (1..=4).contains(&n)
            {
                s.today_mut().estimate = n;
            }
        })
        .build(layer)
}
