//! Rename or delete one to-do. Never touches the timer (US-128).

use rune::{
    El, Family, LiveRegion, Shadow, TextEdit, TextStyle, Transition, Tx, col, el, row, text,
};
use rune_headless::Dialog;
use wt_ui::tokens::{motion, radius, rgba};
use wt_ui::typography as ty;
use wt_ui::{Button, TextField, Ui};

use super::copy::{effort, in_play, kept_effort, title_problem};
use super::ledger::{ADD_INPUT, PHASE_FOCUS, delete_key, phase_target, title_key};
use super::{EditMode, EditState, FieldError, Host, TodayCommand, act};

const KEEP: &str = "today/edit-keep";
const DELETE: &str = "today/edit-delete";
const INPUT: &str = "today/edit-title-input";

pub(super) fn open<S: Host>(s: &mut S, task_id: &str, mode: EditMode, tx: &mut Tx) {
    let Some(task) = s.snapshot().tasks.iter().find(|t| t.id == task_id) else {
        return;
    };
    let title = task.title.clone();
    let t = s.today_mut();
    t.edit_draft = TextEdit::new(title.clone());
    t.edit = Some(EditState {
        task_id: task_id.to_owned(),
        base: title,
        error: None,
        mode,
        deleting: false,
    });
    t.roving = Some(task_id.to_owned());
    if mode == EditMode::DeleteFromRow {
        tx.focus(KEEP, true);
    } else {
        tx.focus(INPUT, tx.focus_visible());
    }
}

/// Closes the dialog and puts focus back on the control that opened it, or on the phase's
/// control when that to-do is gone.
fn close<S: Host>(s: &mut S, tx: &mut Tx) {
    let Some(edit) = s.today_mut().edit.take() else {
        return;
    };
    let target = if let Some(task) = s.snapshot().tasks.iter().find(|t| t.id == edit.task_id) {
        if edit.mode == EditMode::DeleteFromRow && task.done_at.is_none() {
            delete_key(&edit.task_id)
        } else {
            title_key(&edit.task_id)
        }
    } else {
        phase_target(s.snapshot(), s.now_ms()).to_owned()
    };
    tx.focus(target, true);
}

fn save<S: Host>(s: &mut S, tx: &mut Tx) {
    let Some(edit) = s.today().edit.clone() else {
        return;
    };
    let draft = s.today().edit_draft.text.clone();
    if let Some(message) = title_problem(&draft) {
        if let Some(e) = s.today_mut().edit.as_mut() {
            e.error = Some(FieldError {
                text: draft,
                message,
            });
        }
        return;
    }
    let title = draft.trim().to_owned();
    if title == edit.base {
        close(s, tx);
        return;
    }
    if act(
        s,
        TodayCommand::Rename {
            task_id: edit.task_id,
            title,
        },
    ) {
        close(s, tx);
    }
}

fn delete<S: Host>(s: &mut S, tx: &mut Tx) {
    let Some(edit) = s.today_mut().edit.as_mut() else {
        return;
    };
    edit.deleting = true;
    let task_id = edit.task_id.clone();
    if act(s, TodayCommand::Delete { task_id }) {
        s.today_mut().edit = None;
        tx.focus(phase_target(s.snapshot(), s.now_ms()), true);
    } else if let Some(e) = s.today_mut().edit.as_mut() {
        e.deleting = false;
    }
}

fn body(ui: &Ui, words: String) -> El {
    text(words)
        .font(
            TextStyle::new(15.0, 500.0)
                .family(Family::Named(ty::UI_FAMILY))
                .lh(15.0 * 1.45),
        )
        .color(ui.c.soft)
        .wrap_anywhere()
}

pub(super) fn dialog<S: Host>(s: &S, ui: &Ui, layer: &mut Vec<El>) {
    let t = s.today();
    let snap = s.snapshot();
    let Some(edit) = t.edit.as_ref() else {
        return;
    };
    let Some(task) = snap.tasks.iter().find(|x| x.id == edit.task_id) else {
        return;
    };
    let c = &ui.c;
    let confirming = edit.mode != EditMode::Rename;
    let locked = in_play(snap, &task.id);
    let lock_message =
        "This to-do is in the current focus. Finish it or switch to-dos to delete it.";
    let mut card = col()
        .w((ui.width - 40.0).clamp(0.0, 440.0))
        .pt(26.0)
        .px(26.0)
        .pb(22.0)
        .gap(8.0)
        .radius(radius::CARD)
        .fill(c.surface)
        .border(1.5, c.line2)
        .box_shadow(Shadow {
            x: 0.0,
            y: 24.0,
            blur: 60.0,
            spread: 0.0,
            color: rgba(0x281400, 0.28),
            inset: false,
        })
        .transition(Transition::scale(motion::ENTER_SCALE).combined(Transition::opacity()))
        .child(
            text(if confirming {
                "Delete to-do"
            } else {
                "Edit to-do"
            })
            .key("today/edit-heading")
            .font(ty::DIALOG_TITLE)
            .color(c.ink),
        )
        .child(
            text(effort(task))
                .key("today/edit-effort")
                .font(TextStyle::new(15.0, 500.0).family(Family::Named(ty::UI_FAMILY)))
                .color(c.soft)
                .pb(12.0),
        );
    if confirming {
        let question = if locked {
            lock_message.to_owned()
        } else {
            format!("Delete {}? {}", task.title, kept_effort(task))
        };
        card = card
            .child(body(ui, question).key("today/edit-question").pb(12.0))
            .child(
                row()
                    .w_full()
                    .gap(10.0)
                    .justify_end()
                    .flex_wrap()
                    .child(
                        Button::new(KEEP, "Keep it")
                            .quiet()
                            .on_press_tx(|s: &mut S, tx: &mut Tx| {
                                if let Some(e) = s.today_mut().edit.as_mut()
                                    && e.mode == EditMode::DeleteFromEdit
                                {
                                    e.mode = EditMode::Rename;
                                    tx.focus(DELETE, true);
                                } else {
                                    close(s, tx);
                                }
                            })
                            .build(ui),
                    )
                    .child(if locked {
                        el()
                    } else {
                        Button::new("today/edit-confirm-delete", "Delete to-do")
                            .danger()
                            .on_press_tx(delete::<S>)
                            .build(ui)
                    }),
            );
    } else {
        let error = edit
            .error
            .as_ref()
            .filter(|e| e.text == t.edit_draft.text)
            .map(|e| e.message.clone());
        card = card.child(
            TextField::new("today/edit-title", "Title", |s: &mut S| {
                &mut s.today_mut().edit_draft
            })
            .show_label()
            .on_submit(save::<S>)
            .error(error)
            .build(ui, &t.edit_draft),
        );
        if locked {
            card = card.child(
                text(lock_message)
                    .key("today/edit-locked")
                    .font(TextStyle::new(13.5, 500.0).family(Family::Named(ty::UI_FAMILY)))
                    .color(c.soft)
                    .wrap()
                    .live_region(LiveRegion::Polite),
            );
        }
        card = card.child(
            row()
                .w_full()
                .pt(12.0)
                .gap(10.0)
                .center_y()
                .child(
                    Button::new(DELETE, "Delete")
                        .quiet()
                        .disabled(locked)
                        .on_press_tx(|s: &mut S, tx: &mut Tx| {
                            if let Some(e) = s.today_mut().edit.as_mut() {
                                e.mode = EditMode::DeleteFromEdit;
                            }
                            tx.focus(KEEP, true);
                        })
                        .build(ui),
                )
                .child(el().grow(1.0))
                .child(
                    Button::new("today/edit-cancel", "Cancel")
                        .quiet()
                        .on_press_tx(close::<S>)
                        .build(ui),
                )
                .child(
                    Button::new("today/edit-save", "Save")
                        .on_press_tx(save::<S>)
                        .build(ui),
                ),
        );
    }
    let back = match phase_target(snap, s.now_ms()) {
        ADD_INPUT => ADD_INPUT,
        _ => PHASE_FOCUS,
    };
    Dialog::new("today/edit")
        .open(true)
        .focus_return(back)
        .labelled_by("today/edit-heading")
        .described_by(if confirming {
            "today/edit-question"
        } else {
            "today/edit-effort"
        })
        .content(card)
        .scrim(
            el().fill(rgba(0x281C0C, 0.32))
                .transition(Transition::opacity()),
        )
        .on_close_tx(close::<S>)
        .build(layer);
}
