//! Text entry: the quick-add field with its trailing controls, and a labelled field for forms.

use rune::{El, LiveRegion, TextEdit, Tx, col, row, text, text_input};

use crate::tokens::{radius, shadow};
use crate::typography as ty;
use crate::ui::Ui;

type Submit<S> = Box<dyn Fn(&mut S, &mut Tx)>;

/// The paper field people type into (`.qa`): a raised 16pt-radius slip whose outline turns to
/// a 2pt ink ring while it, or a control inside it, has focus. Return submits; the error line
/// under it is announced.
pub struct TextField<S: 'static> {
    key: String,
    label: String,
    placeholder: String,
    lens: fn(&mut S) -> &mut TextEdit,
    submit: Option<Submit<S>>,
    trailing: Vec<El>,
    error: Option<String>,
    visible_label: bool,
}

impl<S: 'static> TextField<S> {
    /// `lens` points at the field's `TextEdit` in the app state; `label` names the field for
    /// screen readers (and above it, with [`TextField::show_label`]).
    pub fn new(
        key: impl Into<String>,
        label: impl Into<String>,
        lens: fn(&mut S) -> &mut TextEdit,
    ) -> Self {
        TextField {
            key: key.into(),
            label: label.into(),
            placeholder: String::new(),
            lens,
            submit: None,
            trailing: Vec::new(),
            error: None,
            visible_label: false,
        }
    }
    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = text.into();
        self
    }
    /// Return submits. The handler decides what a blank or invalid entry does.
    pub fn on_submit(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.submit = Some(Box::new(f));
        self
    }
    /// A control at the end of the slip: an effort select, the Add button.
    pub fn trailing(mut self, el: El) -> Self {
        self.trailing.push(el);
        self
    }
    pub fn error(mut self, error: Option<impl Into<String>>) -> Self {
        self.error = error
            .map(Into::into)
            .filter(|e: &String| !e.trim().is_empty());
        self
    }
    pub fn show_label(mut self) -> Self {
        self.visible_label = true;
        self
    }

    pub fn build(self, ui: &Ui, edit: &TextEdit) -> El {
        let c = &ui.c;
        let input_key = format!("{}-input", self.key);
        let error_key = format!("{}-error", self.key);
        let lens = self.lens;
        let mut input = text_input(edit, ty::INPUT)
            .key(input_key)
            .label(self.label.clone())
            .placeholder(self.placeholder, c.faint)
            .single_line()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .py(8.0)
            .no_focus_ring()
            .on_edit(move |s: &mut S| lens(s));
        if let Some(submit) = self.submit {
            input = input.on_submit(move |s: &mut S, tx: &mut Tx| submit(s, tx));
        }
        if self.error.is_some() {
            input = input.described_by(error_key.clone());
        }
        let mut slip = row()
            .key(format!("{}-slip", self.key))
            .w_full()
            .min_h(ui.target(50.0))
            .gap(10.0)
            .center_y()
            .pl(16.0)
            .pr(6.0)
            .py(6.0)
            .radius(radius::FIELD)
            .fill(c.surface)
            .border(1.5, c.line2)
            .box_shadow(shadow::lip(0.08))
            .focus_within_ring(2.0, 0.0, c.ink)
            .child(input);
        for t in self.trailing {
            slip = slip.child(t);
        }
        let mut root = col().key(self.key).w_full().gap(6.0);
        if self.visible_label {
            root = root.child(
                text(self.label)
                    .font(ty::SETTING)
                    .color(c.ink)
                    .a11y_hidden(),
            );
        }
        root = root.child(slip);
        let message = self.error.unwrap_or_default();
        root.child(
            text(message.clone())
                .key(error_key)
                .font(ty::ERROR)
                .color(c.error)
                .wrap()
                .mx(4.0)
                .hidden(message.is_empty())
                .live_region(LiveRegion::Assertive),
        )
    }
}

/// The quick-add's Add button (`.qa .add`): ink, 38pt, a 2pt lip that compresses on press. It
/// dims until there is something to add, but stays focusable so the field explains why.
pub fn add_button<S: 'static>(
    ui: &Ui,
    key: impl Into<String>,
    ready: bool,
    on_press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    crate::button::Button::new(key, "Add")
        .compact()
        .dimmed(!ready)
        .on_press_tx(on_press)
        .build(ui)
}
