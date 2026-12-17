//! "Edit this focus": the to-do a finished focus counts toward (US-120), its category (P15) and
//! the extra focus its Outside-cycle gap allows (US-110). Each control saves on its own, through
//! the engine's owner, and the dialog follows every reload of the week.

use rune::{
    El, Family, LiveRegion, Shadow, TextEdit, TextStyle, Transition, Tx, col, el, row, text,
};
use rune_headless::{self as hl, Acts, Dialog};
use wt_ui::tokens::{motion, radius, rgba};
use wt_ui::typography as ty;
use wt_ui::{Button, Choice, PickList, TextField, Ui};

use super::copy::*;
use super::page::edit_key;
use super::{Busy, EditState, FieldError, HistoryEdit, HistoryRequest, Host, entry, selected};

const HEADING: &str = "history/edit-heading";
const DESCRIPTION: &str = "history/edit-description";
const CATEGORY: &str = "history/edit-category";
const MINUTES: &str = "history/edit-minutes";

/// The entry's Edit button: opens the dialog on that focus with drafts from what it holds now.
pub(super) fn opener<S: Host>(face: El, entry_id: &str, title: &str) -> El {
    let id = entry_id.to_owned();
    let mut acts = Acts::default();
    acts.press_tx(move |s: &mut S, tx: &mut Tx| open(s, &id, tx));
    hl::Button::new(face)
        .label(format!("Edit {title}"))
        .with_acts(acts)
        .build()
}

fn shown_entry<S: Host>(s: &S, id: &str) -> Option<work_time_core::model::HistoryEntry> {
    let day = selected(s);
    let profile = s.snapshot().profile.clone();
    s.history()
        .showing(&profile, &day)
        .and_then(|w| entry(w, id))
        .cloned()
}

fn open<S: Host>(s: &mut S, id: &str, tx: &mut Tx) {
    let Some(x) = shown_entry(s, id) else {
        return;
    };
    let h = s.history_mut();
    h.category_draft = TextEdit::new(x.category.clone());
    h.minutes_draft = TextEdit::new(x.extra_min.to_string());
    h.edit = Some(EditState {
        entry_id: x.id.clone(),
        base: (x.category.clone(), x.extra_min),
        saved: None,
        error: None,
        busy: None,
    });
    tx.focus("history/edit-done", tx.focus_visible());
}

/// Closes the dialog and puts focus back on the Edit that opened it.
fn close<S: Host>(s: &mut S, tx: &mut Tx) {
    let Some(e) = s.history_mut().edit.take() else {
        return;
    };
    if shown_entry(s, &e.entry_id).is_some() {
        tx.focus(edit_key(&e.entry_id), true);
    }
}

/// A reload of the week moves the dialog with it: untouched drafts follow a change made
/// elsewhere, its own save's echo leaves what is typed next alone, and a focus that is gone
/// closes it.
pub(super) fn follow<S: Host>(s: &mut S) {
    let Some(id) = s.history().edit.as_ref().map(|e| e.entry_id.clone()) else {
        return;
    };
    let day = selected(s);
    let profile = s.snapshot().profile.clone();
    let h = s.history_mut();
    if h.showing(&profile, &day).is_none() {
        return;
    }
    let Some(x) = h
        .showing(&profile, &day)
        .and_then(|w| entry(w, &id))
        .cloned()
    else {
        h.edit = None;
        return;
    };
    let now = (x.category.clone(), x.extra_min);
    let Some(e) = h.edit.as_mut() else {
        return;
    };
    if e.base == now {
        return;
    }
    e.base = now.clone();
    if e.saved.as_ref() == Some(&now) {
        e.saved = None;
        return;
    }
    e.error = None;
    h.category_draft = TextEdit::new(x.category.clone());
    h.minutes_draft = TextEdit::new(x.extra_min.to_string());
}

fn busy<S: Host>(s: &S) -> bool {
    s.history().edit.as_ref().is_some_and(|e| e.busy.is_some())
}

fn refuse<S: Host>(s: &mut S, message: String) {
    let h = s.history_mut();
    let error = FieldError {
        category: h.category_draft.text.clone(),
        minutes: h.minutes_draft.text.clone(),
        message,
    };
    if let Some(e) = h.edit.as_mut() {
        e.error = Some(error);
    }
}

fn send<S: Host>(s: &mut S, edit: HistoryEdit, sent: Option<(String, i64)>) {
    if busy(s) {
        return;
    }
    let h = s.history_mut();
    let seq = h.seq();
    if let Some(e) = h.edit.as_mut() {
        e.busy = Some(Busy { seq, sent });
        e.error = None;
    }
    s.send(HistoryRequest::Edit { seq, edit });
}

fn link<S: Host>(s: &mut S, choice: &str) {
    let Some(id) = s.history().edit.as_ref().map(|e| e.entry_id.clone()) else {
        return;
    };
    let task_id = (choice != UNTITLED).then(|| choice.to_owned());
    send(
        s,
        HistoryEdit::LinkSession {
            session_id: id,
            task_id,
        },
        None,
    );
}

fn save_category<S: Host>(s: &mut S, _: &mut Tx) {
    let Some(e) = s.history().edit.as_ref() else {
        return;
    };
    let (id, extra) = (e.entry_id.clone(), e.base.1);
    let draft = s.history().category_draft.text.clone();
    if let Some(problem) = category_error(&draft) {
        refuse(s, problem);
        return;
    }
    let category = draft.trim().to_owned();
    send(
        s,
        HistoryEdit::SetCategory {
            session_id: id,
            category: category.clone(),
        },
        Some((category, extra)),
    );
}

fn save_minutes<S: Host>(s: &mut S, _: &mut Tx) {
    let Some(e) = s.history().edit.as_ref() else {
        return;
    };
    let (id, category) = (e.entry_id.clone(), e.base.0.clone());
    let Some(x) = shown_entry(s, &id) else {
        return;
    };
    let (Some(gap_id), Some(max)) = (x.gap_id.clone(), x.max_extra_min) else {
        return;
    };
    let draft = s.history().minutes_draft.text.clone();
    if let Some(problem) = extra_minutes_error(&draft, max) {
        refuse(s, problem);
        return;
    }
    let Some(minutes) = whole_minutes(&draft) else {
        return;
    };
    send(
        s,
        HistoryEdit::SetExtraFocus { gap_id, minutes },
        Some((category, minutes)),
    );
}

fn note(ui: &Ui, key: &str, words: &str) -> El {
    text(words.to_owned())
        .key(key.to_owned())
        .font(
            TextStyle::new(13.0, 500.0)
                .family(Family::Named(ty::UI_FAMILY))
                .lh(13.0 * 1.4),
        )
        .color(ui.c.soft)
        .wrap()
}

fn label(ui: &Ui, words: &str) -> El {
    text(words.to_uppercase())
        .font(
            TextStyle::new(12.5, 700.0)
                .family(Family::Named(ty::UI_FAMILY))
                .tracking(0.05 * 12.5),
        )
        .color(ui.c.soft)
        .a11y_hidden()
}

fn section(ui: &Ui) -> El {
    col()
        .w_full()
        .gap(8.0)
        .pt(12.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], ui.c.line)
}

pub(super) fn dialog<S: Host>(s: &S, ui: &Ui, layer: &mut Vec<El>) {
    let h = s.history();
    let Some(e) = h.edit.as_ref() else {
        return;
    };
    let Some(x) = shown_entry(s, &e.entry_id) else {
        return;
    };
    let c = &ui.c;
    let busy = e.busy.is_some();
    let error = e
        .error
        .as_ref()
        .filter(|f| f.category == h.category_draft.text && f.minutes == h.minutes_draft.text)
        .map(|f| f.message.clone());

    let mut picker = PickList::new("history/edit-task", "To-do", |s: &mut S| {
        &mut s.history_mut().task_menu
    })
    .current(Some(
        x.task_id.clone().unwrap_or_else(|| UNTITLED.to_owned()),
    ))
    .disabled(busy);
    for choice in task_choices(&s.snapshot().tasks, &x) {
        picker = picker.choice(Choice::new(choice.id, choice.label));
    }
    let picker = picker.build(
        ui,
        &h.task_menu,
        layer,
        |s: &mut S, id: &str, _: &mut Tx| link(s, id),
    );

    let mut card = col()
        .w((ui.width - 40.0).clamp(0.0, 440.0))
        .max_h((ui.height - 40.0).max(0.0))
        .pt(26.0)
        .px(26.0)
        .pb(22.0)
        .gap(14.0)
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
            col()
                .w_full()
                .gap(6.0)
                .child(
                    text("Edit this focus")
                        .key(HEADING)
                        .font(ty::DIALOG_TITLE)
                        .color(c.ink),
                )
                .child(
                    text(edit_description(&x))
                        .key(DESCRIPTION)
                        .font(TextStyle::new(15.0, 500.0).family(Family::Named(ty::UI_FAMILY)))
                        .color(c.soft)
                        .wrap(),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(10.0)
                .child(
                    row()
                        .w_full()
                        .gap(12.0)
                        .center_y()
                        .justify_between()
                        .child(text("To-do").font(ty::SETTING).color(c.ink).a11y_hidden())
                        .child(picker),
                )
                .child(note(
                    ui,
                    "history/edit-link-note",
                    "Linking moves the whole session, with its Pomodoro and any extra focus, to that to-do. The day’s totals never change.",
                )),
        );

    let mut category = section(ui).child(label(ui, "Category")).child(
        TextField::new(CATEGORY, "Category", |s: &mut S| {
            &mut s.history_mut().category_draft
        })
        .on_submit(save_category::<S>)
        .trailing(
            Button::new("history/edit-save-category", "Save category")
                .compact()
                .disabled(busy)
                .on_press_tx(save_category::<S>)
                .build(ui),
        )
        .build(ui, &h.category_draft),
    );
    let used = &s.snapshot().categories;
    if !used.is_empty() {
        let mut chips = row().w_full().gap(8.0).flex_wrap();
        for name in used {
            let pick = name.clone();
            chips = chips.child(suggestion::<S>(ui, name, move |s: &mut S| {
                s.history_mut().category_draft = TextEdit::new(pick.clone());
            }));
        }
        category = category.child(
            col()
                .key("history/edit-suggestions")
                .role("group")
                .label("Categories already used")
                .w_full()
                .gap(6.0)
                .child(
                    text("Categories already used")
                        .font(TextStyle::new(12.5, 700.0).family(Family::Named(ty::UI_FAMILY)))
                        .color(c.soft)
                        .a11y_hidden(),
                )
                .child(chips),
        );
    }
    card = card.child(category);

    card = card.child(match (&x.gap_id, x.max_extra_min) {
        (Some(_), Some(max)) => section(ui)
            .child(label(ui, "Extra focus"))
            .child(
                TextField::new(MINUTES, "Extra focus minutes", |s: &mut S| {
                    &mut s.history_mut().minutes_draft
                })
                .on_submit(save_minutes::<S>)
                .trailing(
                    text(format!("of {max} min"))
                        .key("history/edit-max")
                        .font(TextStyle::new(14.0, 600.0).family(Family::Named(ty::UI_FAMILY)))
                        .color(c.soft)
                        .pr(10.0),
                )
                .build(ui, &h.minutes_draft),
            )
            .child(note(
                ui,
                "history/edit-extra-note",
                "Replaces the earlier value. It adds focus minutes and never a Pomodoro.",
            ))
            .child(
                Button::new("history/edit-save-minutes", "Save minutes")
                    .disabled(busy)
                    .on_press_tx(save_minutes::<S>)
                    .build(ui),
            ),
        _ => section(ui).child(note(ui, "history/edit-why", no_extra_reason(&x))),
    });

    let message = error.unwrap_or_default();
    card = card
        .child(
            text(message.clone())
                .key("history/edit-error")
                .role("alert")
                .font(ty::ERROR)
                .color(c.error)
                .wrap()
                .hidden(message.is_empty())
                .live_region(LiveRegion::Assertive),
        )
        .child(
            row().w_full().justify_end().child(
                Button::new("history/edit-done", "Done")
                    .quiet()
                    .on_press_tx(close::<S>)
                    .build(ui),
            ),
        );

    Dialog::new("history/edit")
        .open(true)
        .labelled_by(HEADING)
        .described_by(DESCRIPTION)
        .content(card.scroll(rune::ScrollSpec {
            stick_bottom: false,
        }))
        .scrim(
            el().fill(rgba(0x281C0C, 0.32))
                .transition(Transition::opacity()),
        )
        .on_close_tx(close::<S>)
        .build(layer);
}

/// A category already used, as a small ghost pill that fills the draft.
fn suggestion<S: Host>(ui: &Ui, name: &str, on_press: impl Fn(&mut S) + 'static) -> El {
    let face = row()
        .h(ui.target(32.0))
        .px(12.0)
        .max_w(360.0)
        .radius(radius::ROUND)
        .border(1.5, ui.c.line2)
        .hover_fill(ui.c.ink.alpha(0.04))
        .press_fill(ui.c.ink.alpha(0.08))
        .center()
        .child(
            text(name.to_owned())
                .font(TextStyle::new(13.0, 700.0).family(Family::Named(ty::UI_FAMILY)))
                .color(ui.c.ink)
                .truncate()
                .a11y_hidden(),
        );
    let mut acts = Acts::default();
    acts.press(on_press);
    hl::Button::new(face)
        .label(name.to_owned())
        .with_acts(acts)
        .build()
}
