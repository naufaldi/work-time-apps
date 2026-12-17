//! The Archive panel: to-dos set aside with Start fresh, grouped by the day they were archived,
//! each with Restore (main's archive `SidePanel`, NAU-387). A right-hand panel, or a bottom
//! sheet under 720pt.

use rune::icon;
use rune::{El, Family, ScrollSpec, Shadow, TextStyle, Transition, Tx, col, el, row, text};
use rune_headless::{self as hl, Acts, Dialog};
use wt_ui::tokens::{motion, rgba};
use wt_ui::typography as ty;
use wt_ui::{Breakpoint, Ui, icons};

use super::copy::{archive_groups, effort, todo_count};
use super::ledger::{ARCHIVE_LINK, ghost, phase_target};
use super::{Host, TodayCommand, act};

const EMPTY: &str = "today/archive-empty";

fn restore_key(id: &str) -> String {
    format!("today/restore/{id}")
}

pub(super) fn open<S: Host>(s: &mut S, _: &mut Tx) {
    s.today_mut().archive_open = true;
}

/// Closes the panel; focus goes back to the Archive link, or to the phase's control when the
/// link has gone because everything was restored.
fn close<S: Host>(s: &mut S, tx: &mut Tx) {
    s.today_mut().archive_open = false;
    let target = if s.snapshot().archived.is_empty() {
        phase_target(s.snapshot(), s.now_ms())
    } else {
        ARCHIVE_LINK
    };
    tx.focus(target, true);
}

fn restore<S: Host>(s: &mut S, task_id: &str, tx: &mut Tx) {
    let ids: Vec<String> = s.snapshot().archived.iter().map(|t| t.id.clone()).collect();
    let Some(at) = ids.iter().position(|id| id == task_id) else {
        return;
    };
    let title = s.snapshot().archived[at].title.clone();
    let next = ids
        .get(at + 1)
        .or_else(|| at.checked_sub(1).and_then(|i| ids.get(i)));
    let focus = next
        .map(|id| restore_key(id))
        .unwrap_or_else(|| EMPTY.into());
    if act(
        s,
        TodayCommand::Restore {
            task_ids: vec![task_id.to_owned()],
        },
    ) {
        let now = s.now_ms();
        s.today_mut()
            .show_toast(format!("{title} is back in Today"), None, now);
        tx.focus(focus, true);
    }
}

pub(super) fn panel<S: Host>(s: &S, ui: &Ui, layer: &mut Vec<El>) {
    let t = s.today();
    if !t.archive_open {
        return;
    }
    let snap = s.snapshot();
    let c = &ui.c;
    let sheet = ui.breakpoint <= Breakpoint::Narrow;
    let ui_font =
        |size: f32, weight: f32| TextStyle::new(size, weight).family(Family::Named(ty::UI_FAMILY));

    let head = col()
        .w_full()
        .pt(if sheet { 10.0 } else { 22.0 })
        .pr(18.0)
        .pb(14.0)
        .pl(24.0)
        .gap(4.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], c.line)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(
                    text("Archive")
                        .key("today/archive-heading")
                        .font(
                            TextStyle::new(24.0, 700.0)
                                .family(Family::Named(ty::HEADLINE_FAMILY))
                                .tracking(-0.02 * 24.0),
                        )
                        .color(c.ink)
                        .grow(1.0),
                )
                .child(close_button::<S>(ui)),
        )
        .child(
            text("To-dos you set aside with Start fresh. Their focus time stays in History.")
                .key("today/archive-about")
                .font(ui_font(14.0, 500.0))
                .color(c.soft)
                .wrap(),
        );

    let mut list = col().key("today/archive-list").w_full().pt(6.0).pb(20.0);
    if snap.archived.is_empty() {
        list = list.child(
            text("Nothing archived. Restored to-dos are back in Today.")
                .key(EMPTY)
                .focusable(true)
                .tab_index(-1)
                .font(ui_font(15.0, 500.0))
                .color(c.soft)
                .wrap()
                .px(24.0)
                .py(28.0),
        );
    } else {
        for g in archive_groups(&snap.archived, s.now_ms()) {
            let mut day = col().w_full().role("group").label(g.label.clone()).child(
                text(g.label.to_uppercase())
                    .role("heading")
                    .label(g.label.clone())
                    .font(ty::SECTION)
                    .color(c.soft)
                    .pt(14.0)
                    .px(24.0)
                    .pb(6.0),
            );
            for task in g.tasks {
                let meta = if task.done_at.is_some() {
                    format!("done · {}", effort(task))
                } else {
                    effort(task)
                };
                let id = task.id.clone();
                day = day.child(
                    row()
                        .key(format!("today/archived/{}", task.id))
                        .mx(12.0)
                        .px(12.0)
                        .py(10.0)
                        .gap(12.0)
                        .center_y()
                        .border_sides([0.0, 0.0, 1.0, 0.0], c.line)
                        .child(
                            col()
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text(task.title.clone())
                                        .font(
                                            TextStyle::new(16.0, 600.0)
                                                .family(Family::Named(ty::HEADLINE_FAMILY)),
                                        )
                                        .color(c.ink)
                                        .truncate()
                                        .help_when_truncated(task.title.clone()),
                                )
                                .child(text(meta).font(ui_font(13.0, 500.0)).color(c.soft)),
                        )
                        .child(ghost(
                            ui,
                            &restore_key(&task.id),
                            "Restore",
                            &format!("Restore {}", task.title),
                            move |s: &mut S, tx: &mut Tx| restore(s, &id, tx),
                        )),
                );
            }
            list = list.child(day);
        }
    }

    let width = (ui.width - 48.0).clamp(0.0, 400.0);
    let surface = col()
        .fill(c.surface)
        .border(1.5, c.line2)
        .box_shadow(Shadow {
            x: 0.0,
            y: 24.0,
            blur: 60.0,
            spread: 0.0,
            color: rgba(0x281400, 0.22),
            inset: false,
        })
        .transition(
            Transition::offset(
                if sheet { 0.0 } else { 24.0 },
                if sheet { 24.0 } else { 0.0 },
            )
            .combined(Transition::opacity()),
        )
        .transition_motion(motion::SURFACE, motion::SURFACE)
        .child(head)
        .child({
            let body = col()
                .key("today/archive-body")
                .w_full()
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(list);
            if sheet {
                body.max_h((ui.height - 48.0 - 120.0).max(120.0))
            } else {
                body.grow(1.0).min_h(0.0)
            }
        });
    let (surface, layer_box) = if sheet {
        (
            surface
                .w_full()
                .max_h((ui.height - 48.0).max(0.0))
                .corners([22.0, 22.0, 0.0, 0.0]),
            col().justify_end(),
        )
    } else {
        (
            surface.w(width).h_full().corners([22.0, 0.0, 0.0, 22.0]),
            row().justify_end(),
        )
    };
    Dialog::new("today/archive")
        .open(true)
        .label(format!("Archive, {}", todo_count(snap.archived.len())))
        .labelled_by("today/archive-heading")
        .described_by("today/archive-about")
        .content(surface)
        .layer_box(layer_box)
        .scrim(
            el().fill(rgba(0x281C0C, 0.32))
                .transition(Transition::opacity()),
        )
        .on_close_tx(close::<S>)
        .build(layer);
}

/// The panel's close control (`.side-panel-close`): a quiet 36pt round button.
fn close_button<S: Host>(ui: &Ui) -> El {
    let side = ui.target(36.0);
    let face = row()
        .key("today/archive-close")
        .size(side, side)
        .radius(side / 2.0)
        .hover_fill(rgba(0x78643C, 0.08))
        .center()
        .child(icon(&icons::CROSS, 16.0).color(ui.c.soft).a11y_hidden());
    let mut acts = Acts::default();
    acts.press_tx(close::<S>);
    hl::Button::new(face)
        .label("Close Archive")
        .with_acts(acts)
        .build()
}
