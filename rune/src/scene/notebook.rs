use rune::{El, LiveRegion, ScrollSpec, TextEdit, Tx, col, el, icon, row, text};
use rune_headless::{self as hl, Acts};
use work_time_core::{commands::TaskCreateArgs, engine::validate_title, model::Snapshot};
use wt_ui::{Button, TextField, Ui, icons, tokens::shadow, typography as ty};

use super::{Command, Event, Host, Scene};

const ROW_HEIGHT: f32 = 50.;

#[derive(Default)]
pub(super) struct Notebook {
    open: bool,
    jot: TextEdit,
    submitting: Option<(String, Vec<String>)>,
    error: Option<String>,
    added_until: Option<i64>,
}

impl Notebook {
    pub fn observe(&mut self, s: &Snapshot, rejected: bool) -> bool {
        let before = self.added_until;
        self.added_until = self.added_until.filter(|until| s.now_ms < *until);
        if let Some((title, existing)) = &self.submitting {
            if s.tasks
                .iter()
                .any(|t| &t.title == title && !existing.contains(&t.id))
            {
                if self.jot.text.trim() == title {
                    self.jot.clear();
                }
                self.submitting = None;
                self.added_until = Some(s.now_ms + 3000);
            } else if rejected {
                self.submitting = None;
            }
        }
        self.added_until != before
    }
}

fn add<S: Host>(h: &mut S, _: &mut Tx) {
    let book = &mut h.scene_mut().notebook;
    if book.submitting.is_some() {
        return;
    }
    let title = match validate_title(&book.jot.text) {
        Ok(title) => title,
        Err(e) => {
            book.error = Some(e.to_string());
            return;
        }
    };
    book.error = None;
    let Some(s) = h.snapshot() else { return };
    let existing = s
        .tasks
        .iter()
        .filter(|t| t.title == title)
        .map(|t| t.id.clone())
        .collect();
    h.scene_mut().notebook.submitting = Some((title.clone(), existing));
    h.dispatch(Event::Engine(Command::TaskCreate(TaskCreateArgs {
        title,
        estimate: None,
    })));
}

fn play<S: Host>(ui: &Ui, id: String, title: &str, disabled: bool) -> El {
    let face = row()
        .key(format!("scene/play/{id}"))
        .size(44., 44.)
        .radius(22.)
        .focus_ring(2., -2., ui.c.ink)
        .center()
        .child(
            row()
                .size(32., 32.)
                .radius(16.)
                .fill(ui.c.pill_dot)
                .center()
                .child(icon(&icons::PLAY, 16.).color(ui.c.pill))
                .a11y_hidden(),
        );
    let face = if disabled {
        face.opacity(0.4)
    } else {
        ui.paper_button(face).press_scale(0.96)
    };
    let mut acts = Acts::default();
    acts.press_tx(move |h: &mut S, tx| {
        if let Some(s) = h.snapshot() {
            let action = h.scene().start(Some(id.clone()), s.phase);
            h.dispatch(Event::Engine(action));
            tx.focus("scene/tasks", tx.focus_visible());
        }
    });
    hl::Button::new(face)
        .label(format!("Play {title}"))
        .disabled(disabled)
        .with_acts(acts)
        .build()
}

pub(super) fn view<S: Host>(ui: &Ui, state: &Scene, s: &Snapshot) -> El {
    let book = &state.notebook;
    let count = s.tasks.iter().filter(|t| t.done_at.is_none()).count();
    let width = (ui.width - 32.).min(510.);
    let toggle_label = if book.open { "Hide list" } else { "Show list" };
    let mut acts = Acts::default();
    acts.press(|h: &mut S| {
        let b = &mut h.scene_mut().notebook;
        b.open = !b.open;
    });
    let toggle = hl::Button::new(
        ui.paper_button(
            row()
                .key("scene/list-toggle")
                .h(ui.target(38.))
                .px(8.)
                .radius(10.)
                .center()
                .gap(6.)
                .child(text(toggle_label).font(ty::SETTING).color(ui.c.soft))
                .child(
                    icon(
                        if book.open {
                            &icons::CHEVRON_DOWN
                        } else {
                            &icons::CHEVRON_RIGHT
                        },
                        14.,
                    )
                    .color(ui.c.soft)
                    .a11y_hidden(),
                ),
        ),
    )
    .label(toggle_label)
    .with_acts(acts)
    .build();
    let status = if let Some(error) = &book.error {
        text(error).font(ty::ERROR).color(ui.c.error)
    } else if book.added_until.is_some() {
        text("Added to Today · timer untouched")
            .font(ty::CHIP)
            .color(ui.c.ink)
    } else {
        text(format!("{count} open"))
            .font(ty::CHIP)
            .color(ui.c.soft)
    };
    let mut slip = col()
        .key("scene/notebook")
        .role("group")
        .label("Today notebook")
        .pin(
            Some((ui.width - width) / 2.),
            None,
            None,
            Some(if ui.height < 620. { 10. } else { 24. }),
        )
        .w(width)
        .padding(8.)
        .gap(5.)
        .radius(16.)
        .fill(ui.c.surface)
        .box_shadow(shadow::cast(8., 22., 0.22))
        .child(
            el().absolute((width - 72.) / 2., -8.)
                .size(72., 18.)
                .rotate(0.025)
                .fill(ui.c.marker.alpha(0.68)),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(10.)
                .pl(6.)
                .child(text("Today").font(ty::BRAND))
                .child(status.live_region(LiveRegion::Polite).shrink().truncate())
                .child(el().grow(1.))
                .child(toggle),
        );
    if book.open {
        let max = (ui.height * 0.34 - 115.).clamp(ROW_HEIGHT, 166.);
        let mut list = col()
            .key("scene/tasks")
            .role("list")
            .label("Open tasks in Today")
            .focusable(true)
            .focus_ring(2., -2., ui.c.soft)
            .focus_ring_radius(12.)
            .w_full()
            .h((count.max(1) as f32 * ROW_HEIGHT).min(max))
            .min_h(0.)
            .scroll_margin(3.)
            .scroll(ScrollSpec::default());
        if count == 0 {
            list = list.child(
                text("Nothing open in Today. Jot a to-do below.")
                    .font(ty::BODY)
                    .px(8.)
                    .py(6.),
            );
        }
        for task in s.tasks.iter().filter(|t| t.done_at.is_none()) {
            let active = s.phase == "focus" && s.task_id.as_ref() == Some(&task.id);
            let id = task.id.clone();
            let mut item = row()
                .key(format!("scene/task/{id}"))
                .w_full()
                .center_y()
                .gap(8.)
                .px(8.)
                .h(ROW_HEIGHT)
                .min_h(ROW_HEIGHT)
                .child(
                    text(&task.title)
                        .font(if active { ty::BUTTON } else { ty::BODY })
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                );
            if active {
                item = item.child(
                    text("Focusing")
                        .font(ty::SMALL)
                        .px(10.)
                        .py(5.)
                        .radius(14.)
                        .fill(ui.c.marker_tint),
                );
            } else {
                if let Some(plan) = task.estimate {
                    item = item.child(
                        text(format!("{} / {plan}", task.pomodoros))
                            .font(ty::SMALL)
                            .color(ui.c.soft),
                    );
                }
                item = item.child(play::<S>(
                    ui,
                    id,
                    &task.title,
                    matches!(s.phase, "break" | "gapPending"),
                ));
            }
            list = list.child(item);
        }
        slip = slip.child(list);
    }
    let button = Button::new("scene/add", "Add to Today")
        .compact()
        .dimmed(book.jot.text.trim().is_empty())
        .disabled(book.submitting.is_some())
        .on_press_tx(add::<S>)
        .build(ui);
    let mut field_ui = *ui;
    field_ui.c.faint = ui.c.soft;
    let jot = TextField::new("scene/jot", "Quick add", |h: &mut S| {
        &mut h.scene_mut().notebook.jot
    })
    .placeholder("Jot a to-do — the timer keeps running")
    .on_submit(add::<S>)
    .build(&field_ui, &book.jot);
    slip.child(
        row()
            .w_full()
            .center_y()
            .gap(10.)
            .child(el().grow(1.).min_w(0.).child(jot))
            .child(button),
    )
}
