//! Tidy up: one list control that marks one or several to-dos and deletes them together
//! (NAU-1345). Marks live only in [`super::TodayState`]; the to-do in the current focus can't be
//! marked.

use std::collections::BTreeSet;

use rune::{El, Family, KeyEvent, LiveRegion, TextStyle, Tx, col, el, icon, row, text};
use rune_headless::{self as hl, Acts};
use work_time_core::model::{Snapshot, TaskView};
use wt_ui::tokens::{motion, rgba};
use wt_ui::typography as ty;
use wt_ui::{Breakpoint, Button, Ui, icons};

use super::copy::{deleted_marked, in_play, kept_marked};
use super::ledger::{phase_target, rove, row_key, tidy_order};
use super::{Host, TodayCommand, TodayState, act};

const TRIGGER: &str = "today/tidy-up";
const KEEP: &str = "today/tidy-keep";
const STICKY_TOP: f32 = 8.0;

pub(super) fn mark_key(id: &str) -> String {
    format!("today/mark/{id}")
}

/// Drops marks on to-dos that are gone or now in focus, and ends tidying with nothing left to
/// mark.
pub(super) fn sync(tidy: &mut Option<BTreeSet<String>>, snap: &Snapshot) {
    let Some(marks) = tidy else {
        return;
    };
    let deletable = |t: &&TaskView| !in_play(snap, &t.id);
    marks.retain(|id| snap.tasks.iter().filter(deletable).any(|t| &t.id == id));
    if !snap.tasks.iter().any(|t| deletable(&t)) {
        *tidy = None;
    }
}

/// Leaving Today ends tidying; nothing is deleted.
pub fn leave(state: &mut TodayState) {
    state.tidy = None;
}

/// Escape on Today ends tidying with every to-do kept. True when it was on.
pub fn escape<S: Host>(s: &mut S, tx: &mut Tx) -> bool {
    let on = s.today().tidy.is_some();
    if on {
        close(s, tx);
    }
    on
}

fn open<S: Host>(s: &mut S, tx: &mut Tx) {
    let first = tidy_order(s.snapshot(), s.now_ms())
        .first()
        .map(|id| (*id).to_owned());
    let Some(first) = first else {
        return;
    };
    if tx.by_keys() {
        tx.focus(mark_key(&first), true);
        tx.scroll_into_view(row_key(&first));
    } else {
        tx.focus(KEEP, false);
    }
    let t = s.today_mut();
    t.tidy = Some(BTreeSet::new());
    t.roving = Some(first);
}

fn close<S: Host>(s: &mut S, tx: &mut Tx) {
    s.today_mut().tidy = None;
    let now = s.now_ms();
    let (target, reveal) = if tidy_order(s.snapshot(), now).is_empty() {
        let control = phase_target(s.snapshot(), now);
        (control, control)
    } else {
        (TRIGGER, "today/tools")
    };
    tx.focus(target, tx.by_keys());
    if tx.by_keys() {
        tx.scroll_into_view(reveal);
    }
}

pub(super) fn toggle<S: Host>(s: &mut S, id: &str) {
    let t = s.today_mut();
    let Some(marks) = t.tidy.as_mut() else {
        return;
    };
    if !marks.remove(id) {
        marks.insert(id.to_owned());
    }
    t.roving = Some(id.to_owned());
}

fn marked<'a>(snap: &'a Snapshot, marks: &BTreeSet<String>) -> Vec<&'a TaskView> {
    snap.tasks
        .iter()
        .filter(|t| marks.contains(&t.id))
        .collect()
}

fn delete<S: Host>(s: &mut S, tx: &mut Tx) {
    let Some(marks) = s.today().tidy.as_ref() else {
        return;
    };
    let gone = marked(s.snapshot(), marks);
    let message = deleted_marked(&gone);
    let task_ids = gone.iter().map(|t| t.id.clone()).collect();
    if !act(s, TodayCommand::DeleteMarked { task_ids }) {
        return;
    }
    close(s, tx);
    let now = s.now_ms();
    s.today_mut().show_toast(message, None, now);
}

/// The hairline between Today's other quiet controls and Tidy up.
pub(super) fn rule(ui: &Ui) -> El {
    el().w(1.0)
        .h(18.0)
        .ml(4.0)
        .mr(4.0)
        .fill(ui.c.line2)
        .a11y_hidden()
}

pub(super) fn trigger<S: Host>(ui: &Ui) -> El {
    let c = &ui.c;
    let face = row()
        .key(TRIGGER)
        .h(ui.target(40.0))
        .px(12.0)
        .gap(6.0)
        .center_y()
        .radius(12.0)
        .hover_fill(c.ink.alpha(0.05))
        .press_fill(c.ink.alpha(0.08))
        .child(icon(&icons::STRIKE, 17.0).color(c.ink).a11y_hidden())
        .child(
            text("Tidy up")
                .font(TextStyle::new(13.0, 700.0).family(Family::Named(ty::UI_FAMILY)))
                .color(c.ink)
                .a11y_hidden(),
        );
    let mut acts = Acts::default();
    acts.press_tx(open::<S>);
    hl::Button::new(face)
        .label("Tidy up: choose to-dos to delete")
        .with_acts(acts)
        .build()
}

/// Takes the tools row's place while tidying, and stays in view over a long list.
pub(super) fn bar<S: Host>(ui: &Ui, snap: &Snapshot, marks: &BTreeSet<String>) -> El {
    let c = &ui.c;
    let gone = marked(snap, marks);
    let n = gone.len();
    let words = col()
        .key("today/tidy-status")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .role("status")
        .live_region(LiveRegion::Polite)
        .child(
            text(if n == 0 {
                "Tidy up".to_owned()
            } else {
                format!("{n} struck out")
            })
            .font(
                TextStyle::new(15.0, 700.0)
                    .family(Family::Named(ty::UI_FAMILY))
                    .lh(19.0),
            )
            .color(c.ink),
        )
        .child(
            text(kept_marked(&gone))
                .font(
                    TextStyle::new(14.0, 500.0)
                        .family(Family::Named(ty::UI_FAMILY))
                        .lh(19.0),
                )
                .color(c.soft)
                .wrap(),
        );
    let mut buttons = row().gap(10.0).child(
        Button::new(KEEP, if n == 0 { "Done" } else { "Keep all" })
            .quiet()
            .on_press_tx(close::<S>)
            .build(ui),
    );
    if n > 0 {
        buttons = buttons.child(
            Button::new("today/tidy-delete", format!("Delete {n}"))
                .danger()
                .on_press_tx(delete::<S>)
                .build(ui),
        );
    }
    let stacked = ui.breakpoint <= Breakpoint::Narrow && ui.width < 560.0;
    let face = if stacked {
        col()
            .child(words.w_full())
            .child(buttons.w_full().justify_end())
    } else {
        row().center_y().child(words).child(buttons)
    };
    face.key("today/tidy")
        .role("region")
        .label("Tidy up")
        .w_full()
        .min_h(56.0)
        .gap(10.0)
        .mt(8.0)
        .pt(6.0)
        .pb(6.0)
        .pl(16.0)
        .pr(7.0)
        .radius(16.0)
        .fill(c.surface)
        .border(1.5, c.line2)
        .shadow(6.0, 18.0, rgba(0x3C280A, 0.12))
        .sticky_top(STICKY_TOP)
}

/// Why the to-do in the current focus has no mark.
pub(super) fn stays(ui: &Ui) -> El {
    text("In the current focus, so it stays.")
        .font(TextStyle::new(14.0, 600.0).family(Family::Named(ty::UI_FAMILY)))
        .color(ui.c.error)
        .wrap()
}

/// The round pencil cross in Play's place. All marks share one Tab stop, as titles do.
pub(super) fn mark<S: Host>(ui: &Ui, t: &TaskView, marked: bool, stop: bool) -> El {
    let c = &ui.c;
    let (fill, edge, ink) = if marked {
        (c.danger, c.danger, rune::Color::WHITE)
    } else {
        (c.surface, c.line2, c.danger)
    };
    let face = row()
        .key(mark_key(&t.id))
        .size(46.0, 46.0)
        .radius(23.0)
        .fill(fill)
        .border(2.0, edge)
        .hover_border(c.danger)
        .press_scale(0.97)
        .press_motion(motion::PRESS, motion::PRESS)
        .center()
        .child(icon(&icons::PENCIL_CROSS, 22.0).color(ink).a11y_hidden());
    let id = t.id.clone();
    let mut acts = Acts::default();
    acts.press(move |s: &mut S| toggle(s, &id));
    let me = t.id.clone();
    hl::Button::new(face)
        .label(format!("Strike out {}", t.title))
        .pressed(marked)
        .with_acts(acts)
        .build()
        .tab_index(if stop { 0 } else { -1 })
        .on_key(move |s: &mut S, k: &KeyEvent, tx: &mut Tx| rove(s, &me, k, tx))
}
