mod landscape;
mod notebook;

use rune::{Color, El, ScrollSpec, TextEdit, Tx, col, el, row, text};
use work_time_core::{
    commands::{SceneryArgs, SessionCategoryArgs, StartFocusArgs},
    engine::validate_category,
    model::{BREAK_MS, DEFAULT_CATEGORY, FOCUS_MS, Snapshot},
};
use wt_ui::{
    Button, Choice, Mood, PickList, SelectState, Sky, Tactile, TactileButton, TextField, Ui, clock,
    icons, tokens::shadow, typography as ty, with_layer,
};

use crate::{engine::Command, wiring::Event};

pub trait Host: 'static {
    fn scene(&self) -> &Scene;
    fn scene_mut(&mut self) -> &mut Scene;
    fn snapshot(&self) -> Option<&Snapshot>;
    fn dispatch(&mut self, event: Event);
    fn local_time(ms: i64) -> String;
    /// The Calendar's "Meeting at HH:MM" line under the subtitle, when there is one.
    fn meeting_hint(&self, _ink: Color) -> Option<El> {
        None
    }
}

#[derive(Default)]
pub struct Scene {
    picker: SelectState,
    next_category: Option<String>,
    editor: Option<Category>,
    category_name: TextEdit,
    notebook: notebook::Notebook,
}

struct Category {
    session: Option<String>,
    error: Option<String>,
}

impl Scene {
    pub fn leave(&mut self) {
        self.picker.close();
        self.editor = None;
    }

    pub fn observe(&mut self, s: &Snapshot, rejected: bool) -> bool {
        self.notebook.observe(s, rejected)
    }

    fn next(&self) -> &str {
        self.next_category.as_deref().unwrap_or(DEFAULT_CATEGORY)
    }

    fn start(&self, task_id: Option<String>, phase: &str) -> Command {
        Command::StartFocus(StartFocusArgs {
            task_id,
            category: (phase != "focus").then(|| self.next().to_owned()),
        })
    }

    pub fn primary(&self, s: &Snapshot) -> Option<Event> {
        if self.picker.is_open() || self.editor.is_some() {
            return None;
        }
        let command = match s.phase {
            "focus" if s.paused => Command::Resume,
            "focus" => Command::Pause,
            "focusOver" => Command::StartBreak,
            "idle" | "breakOver" => self.start(None, s.phase),
            _ => return None,
        };
        Some(Event::Engine(command))
    }
}

fn choose<S: Host>(host: &S, s: &Snapshot, ui: &Ui, layers: &mut Vec<El>) -> El {
    PickList::new("scene/scenery", "Scenery", |h: &mut S| {
        &mut h.scene_mut().picker
    })
    .choice(Choice::new("hills", "Hills"))
    .choice(Choice::new("coast", "Coast"))
    .choice(Choice::new("pines", "Pines"))
    .current(Some(s.scenery))
    .build(ui, &host.scene().picker, layers, |h, id, _| {
        h.dispatch(Event::Engine(Command::SetScenery(SceneryArgs {
            scenery: id.into(),
        })));
    })
    .absolute(16., crate::app::BAR_HEIGHT + 12.)
}

fn close<S: Host>(h: &mut S, tx: &mut Tx) {
    h.scene_mut().editor = None;
    tx.focus("scene/category", true);
}

fn save<S: Host>(h: &mut S, tx: &mut Tx) {
    let state = h.scene_mut();
    let Some(editor) = &mut state.editor else {
        return;
    };
    let name = match validate_category(&state.category_name.text) {
        Ok(name) => name,
        Err(err) => {
            editor.error = Some(err.to_string());
            return;
        }
    };
    if let Some(session_id) = editor.session.clone() {
        h.dispatch(Event::Engine(Command::SetSessionCategory(
            SessionCategoryArgs {
                session_id,
                category: name,
            },
        )));
    } else {
        h.scene_mut().next_category = Some(name);
    }
    close(h, tx);
}

fn category_dialog<S: Host>(ui: &Ui, s: &Snapshot, editor: &Category, name: &TextEdit) -> El {
    let mut card = col()
        .w((ui.width - 32.).min(450.))
        .gap(14.)
        .padding(22.)
        .radius(20.)
        .fill(ui.c.surface)
        .box_shadow(shadow::cast(14., 38., 0.24))
        .child(
            text(if editor.session.is_some() {
                "Category of this focus"
            } else {
                "Category for the next focus"
            })
            .font(ty::DIALOG_TITLE),
        )
        .child(
            TextField::new("scene/name", "Category", |h: &mut S| {
                &mut h.scene_mut().category_name
            })
            .error(editor.error.clone())
            .on_submit(save::<S>)
            .build(ui, name),
        );
    if !s.categories.is_empty() {
        let mut choices = row().w_full().gap(6.).flex_wrap();
        for (i, name) in s.categories.iter().enumerate() {
            let value = name.clone();
            choices = choices.child(
                Button::new(format!("scene/suggestion/{i}"), name)
                    .quiet()
                    .compact()
                    .on_press(move |h: &mut S| {
                        let state = h.scene_mut();
                        if let Some(e) = &mut state.editor {
                            state.category_name = TextEdit::new(&value);
                            e.error = None;
                        }
                    })
                    .build(ui)
                    .max_w(ui.width.min(450.) - 80.)
                    .clip_rounded(10.),
            );
        }
        card = card.child(
            col()
                .w_full()
                .h(if s.categories.len() > 3 { 96. } else { 44. })
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .child(choices),
        );
    }
    card = card.child(
        row()
            .w_full()
            .justify_end()
            .gap(10.)
            .child(
                Button::new("scene/cancel", "Cancel")
                    .quiet()
                    .on_press_tx(close::<S>)
                    .build(ui),
            )
            .child(
                Button::new("scene/save", "Save category")
                    .on_press_tx(save::<S>)
                    .build(ui),
            ),
    );
    el().key("scene/editor")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .center()
        .fill(ui.c.pill.alpha(0.3))
        .role("dialog")
        .label("Category")
        .modal_tx(false, close::<S>)
        .child(card)
}

fn label<S: Host>(s: &Snapshot, state: &Scene, ui: &Ui, ink: Color) -> El {
    let (kind, title) = match s.phase {
        "break" => ("BREAK", "Stand up, look far away"),
        "idle" => ("READY", "Pick a to-do in Today, or just focus"),
        "breakOver" => ("BREAK OVER", "Pick a to-do in Today, or just focus"),
        phase => {
            let kind = match phase {
                "gapPending" => "AWAY",
                "focusOver" => "FOCUS DONE",
                _ if s.paused => "PAUSED",
                _ => "FOCUS",
            };
            (
                kind,
                s.task_title
                    .as_deref()
                    .unwrap_or("Untitled focus — name it from Today"),
            )
        }
    };
    let mut line = row()
        .center_y()
        .gap(8.)
        .max_w((ui.width - 348.).max(365.))
        .child(
            text(kind)
                .font(ty::SECTION)
                .color(Color::WHITE)
                .px(14.)
                .py(5.)
                .radius(20.)
                .fill(ink),
        )
        .child(
            text(title)
                .font(ty::LEAD)
                .color(ink)
                .px(10.)
                .py(4.)
                .radius(16.)
                .fill(Color::WHITE.alpha(0.32))
                .max_w((ui.width - 380.).clamp(130., 430.))
                .shrink()
                .truncate(),
        );
    if s.phase != "break" {
        let session = match s.phase {
            "focus" | "focusOver" | "gapPending" => s.session_id.clone(),
            _ => None,
        };
        let name = if session.is_some() {
            s.session_category.as_deref().unwrap_or(DEFAULT_CATEGORY)
        } else {
            state.next()
        }
        .to_owned();
        line = line.child(
            Button::new("scene/category", &name)
                .quiet()
                .compact()
                .on_press_tx(move |h: &mut S, tx| {
                    h.scene_mut().category_name = TextEdit::new(&name);
                    h.scene_mut().editor = Some(Category {
                        session: session.clone(),
                        error: None,
                    });
                    tx.focus_when_shown("scene/name-input", true);
                })
                .build(ui)
                .max_w(150.)
                .clip_rounded(16.)
                .radius(16.),
        );
    }
    line
}

fn subtitle<S: Host>(s: &Snapshot) -> String {
    let nth = format!("Pomodoro {} of the day", s.today.pomodoros + 1);
    match s.phase {
        "focus" if s.paused => "Paused · the countdown is holding".into(),
        "focus" => format!(
            "ends {} · {nth}",
            S::local_time(s.deadline_ms.unwrap_or(s.now_ms))
        ),
        "focusOver" => format!(
            "25 min complete · finished {}{}",
            S::local_time(s.gap_start_ms.unwrap_or(s.now_ms)),
            if s.badge { " · break waiting" } else { "" }
        ),
        "break" => format!(
            "back at {} · the full 5 minutes",
            S::local_time(s.break_deadline_ms.unwrap_or(s.now_ms))
        ),
        "breakOver" => format!("Start the next focus when you’re ready · {nth}"),
        "gapPending" => "The countdown is frozen until you answer".into(),
        _ => nth,
    }
}

fn actions<S: Host>(ui: &Ui, state: &Scene, s: &Snapshot) -> El {
    let label = match s.phase {
        "focus" if s.paused => "Resume",
        "focus" => "Pause",
        "focusOver" => "Start 5-minute break",
        "break" => "On break",
        "gapPending" => "Answer first",
        _ => "Start focus",
    };
    let small = ui.height < 620. || ui.width < 720.;
    let mut main = TactileButton::new(
        "scene/primary",
        if small { Tactile::Go } else { Tactile::Scene },
        label,
    )
    .text(label)
    .glyph(if label == "Pause" {
        &icons::PAUSE
    } else {
        &icons::PLAY
    })
    .disabled(matches!(s.phase, "break" | "gapPending"))
    .on_press(|h: &mut S| {
        if let Some(event) = h.snapshot().and_then(|s| h.scene().primary(s)) {
            h.dispatch(event);
        }
    });
    if !small {
        main = main.hint("Space");
    }
    let mut main = main.build(ui);
    if s.phase == "focus" {
        let width = if small { 118. } else { 224. };
        main = main.w(width);
        if let Some(face) = main.children.last_mut() {
            face.set_w(width);
        }
    }
    let mut row = row().gap(12.).center_y().justify_center().child(main);
    if s.phase == "focus" {
        row = row.child(
            Button::new("scene/stop", "Finish now (partial)")
                .quiet()
                .icon(&icons::STOP)
                .on_press(|h: &mut S| h.dispatch(Event::Engine(Command::Finish)))
                .build(ui)
                .radius(24.),
        );
    }
    if s.phase == "focusOver" {
        let category = state.next().to_owned();
        row = row.child(
            Button::new("scene/next", "Start next focus")
                .quiet()
                .on_press(move |h: &mut S| {
                    h.dispatch(Event::Engine(Command::StartFocus(StartFocusArgs {
                        task_id: None,
                        category: Some(category.clone()),
                    })));
                })
                .build(ui)
                .radius(24.),
        );
    }
    row.child(
        Button::new("scene/back", "← Today")
            .quiet()
            .on_press(|h: &mut S| h.dispatch(Event::BackToToday))
            .build(ui)
            .radius(24.),
    )
}

pub fn view<S: Host>(host: &S, ui: &Ui) -> El {
    let Some(s) = host.snapshot() else {
        return el();
    };
    let state = host.scene();
    let (mood, total, left) = match s.phase {
        "focus" | "gapPending" => (Mood::Focus, FOCUS_MS, s.remaining_ms.unwrap_or_default()),
        "break" => (Mood::Break, BREAK_MS, s.remaining_ms.unwrap_or_default()),
        "focusOver" => (Mood::Idle, FOCUS_MS, 0),
        _ => (Mood::Idle, FOCUS_MS, FOCUS_MS),
    };
    let progress = 1. - left as f32 / total as f32;
    let secs = if s.phase == "focusOver" {
        FOCUS_MS / 1000
    } else {
        (left.max(0) + 999) / 1000
    };
    let dial = format!("{:02}:{:02}", secs / 60, secs % 60);
    let mut overlays = Vec::new();
    let picker = choose(host, s, ui, &mut overlays);
    if let Some(editor) = &state.editor {
        overlays.push(category_dialog::<S>(ui, s, editor, &state.category_name));
    }
    let ink = Sky::of(mood).ink;
    let short = ui.height < 620.;
    let top = (ui.height * 0.115).clamp(38., 130.);
    let style = ty::scene_timer(ui.height.min((ui.width - 360.) / 0.64));
    let content = col()
        .key("scene/content")
        .w_full()
        .h_full()
        .items_center()
        .clip_rounded(0.)
        .child(landscape::draw(ui, mood, progress, s.scenery))
        .child(picker)
        .child(el().h(top))
        .child(label::<S>(s, state, ui, ink))
        .child(
            clock(&dial, style, ink)
                .key("scene/dial")
                .h(style.size * 1.03),
        )
        .child(text(subtitle::<S>(s)).font(ty::CONTROL).color(ink))
        .children(host.meeting_hint(ink).map(|hint| hint.mt(4.)))
        .child(el().h(if short { 10. } else { 24. }))
        .child(actions::<S>(ui, state, s))
        .child(notebook::view::<S>(ui, state, s));
    with_layer(content, overlays).key("scene/root")
}

#[cfg(test)]
mod tests;
