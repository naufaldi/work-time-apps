//! Surfaces above the page: the confirm dialog, toasts and the popover panel.

use rune::{Color, El, LiveRegion, Shadow, Transition, Tx, col, el, row, text};
use rune_headless::AlertDialog;

use crate::button::Button;
use crate::tokens::{motion, radius, rgba, shadow};
use crate::typography as ty;
use crate::ui::Ui;

/// Lays `overlays` (open lists, dialogs, toasts) over `base`, in order.
pub fn with_layer(base: El, overlays: Vec<El>) -> El {
    rune_headless::root(base, overlays)
}

/// What a [`ConfirmDialog`] asks the person to confirm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirm {
    /// A reversible or neutral action: an ink button.
    Neutral,
    /// Deleting or discarding: a red button.
    Destructive,
}

/// A modal question with two answers (`.card` over a warm scrim). Focus starts on Cancel, Tab
/// stays inside, Escape and Cancel both cancel, and focus returns to the control that opened it.
pub struct ConfirmDialog {
    key: String,
    title: String,
    body: String,
    confirm: String,
    cancel: String,
    kind: Confirm,
    return_to: Option<String>,
}

impl ConfirmDialog {
    pub fn new(
        key: impl Into<String>,
        title: impl Into<String>,
        body: impl Into<String>,
        confirm: impl Into<String>,
    ) -> Self {
        ConfirmDialog {
            key: key.into(),
            title: title.into(),
            body: body.into(),
            confirm: confirm.into(),
            cancel: "Cancel".into(),
            kind: Confirm::Neutral,
            return_to: None,
        }
    }
    pub fn cancel_label(mut self, label: impl Into<String>) -> Self {
        self.cancel = label.into();
        self
    }
    pub fn destructive(mut self) -> Self {
        self.kind = Confirm::Destructive;
        self
    }
    /// The key of the control focus returns to when the dialog closes.
    pub fn return_focus_to(mut self, key: impl Into<String>) -> Self {
        self.return_to = Some(key.into());
        self
    }

    /// Pushes the dialog onto `layer` while `open`.
    pub fn build<S: 'static>(
        self,
        ui: &Ui,
        open: bool,
        layer: &mut Vec<El>,
        on_cancel: impl Fn(&mut S) + Clone + 'static,
        on_confirm: impl Fn(&mut S) + 'static,
    ) {
        let c = &ui.c;
        let title_key = format!("{}-title", self.key);
        let body_key = format!("{}-body", self.key);
        let cancel = Button::new(format!("{}-cancel", self.key), self.cancel)
            .quiet()
            .autofocus()
            .on_press(on_cancel.clone())
            .build(ui);
        let confirm = Button::new(format!("{}-confirm", self.key), self.confirm)
            .variant(match self.kind {
                Confirm::Neutral => crate::button::Variant::Solid,
                Confirm::Destructive => crate::button::Variant::Danger,
            })
            .on_press(on_confirm)
            .build(ui);
        let card = col()
            .w((ui.width - 40.0).clamp(0.0, 440.0))
            .pt(26.0)
            .px(26.0)
            .pb(22.0)
            .gap(10.0)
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
                text(self.title)
                    .key(title_key.clone())
                    .font(ty::DIALOG_TITLE)
                    .color(c.ink)
                    .wrap(),
            )
            .child(
                text(self.body)
                    .key(body_key.clone())
                    .font(ty::BODY)
                    .color(c.soft)
                    .wrap(),
            )
            .child(
                row()
                    .w_full()
                    .pt(12.0)
                    .gap(10.0)
                    .justify_end()
                    .flex_wrap()
                    .child(cancel)
                    .child(confirm),
            );
        let scrim = el()
            .fill(rgba(0x281C0C, 0.32))
            .transition(Transition::opacity());
        let mut dialog = AlertDialog::new(self.key)
            .open(open)
            .labelled_by(title_key)
            .described_by(body_key)
            .content(card)
            .scrim(scrim)
            .on_close(move |s: &mut S| on_cancel(s));
        if let Some(k) = self.return_to {
            dialog = dialog.focus_return(k);
        }
        dialog.build(layer);
    }
}

/// One toast: a short confirmation, optionally with one action ("Undo").
pub struct Toast<'a> {
    /// Stable per toast, so it enters and leaves on its own.
    pub key: &'a str,
    pub message: &'a str,
    pub action: Option<&'a str>,
}

/// The toast stack (`.toasts`): ink pills centred `bottom` points above the window's foot,
/// newest last, each announced politely. `on_action` receives the toast's key.
pub fn toasts<S: 'static>(
    ui: &Ui,
    items: &[Toast<'_>],
    bottom: f32,
    on_action: impl Fn(&mut S, &str, &mut Tx) + Clone + 'static,
) -> El {
    let c = &ui.c;
    let mut stack = col().gap(8.0).items_center();
    for t in items {
        let mut pill = row()
            .key(format!("toast-{}", t.key))
            .min_h(36.0)
            .pl(16.0)
            .pr(if t.action.is_some() { 6.0 } else { 16.0 })
            .gap(10.0)
            .center_y()
            .radius(radius::ROUND)
            .fill(c.ink)
            .shadow(8.0, 20.0, Color::BLACK.alpha(0.2))
            .max_w((ui.width - 32.0).max(0.0))
            .transition(Transition::offset(0.0, 6.0).combined(Transition::opacity()))
            .transition_motion(motion::SURFACE, motion::SURFACE)
            .role("status")
            .live_region(LiveRegion::Polite)
            .child(
                text(t.message.to_owned())
                    .font(ty::TOAST)
                    .color(Color::WHITE)
                    .wrap()
                    .shrink(),
            );
        if let Some(action) = t.action {
            let key = t.key.to_owned();
            let f = on_action.clone();
            let mut acts = rune_headless::Acts::default();
            acts.press_tx(move |s: &mut S, tx: &mut Tx| f(s, &key, tx));
            let btn = row()
                .key(format!("toast-{}-action", t.key))
                .h(ui.target(28.0))
                .px(10.0)
                .radius(radius::ROUND)
                .fill(Color::WHITE.alpha(0.14))
                .hover_fill(Color::WHITE.alpha(0.24))
                .center()
                .child(
                    text(action.to_owned())
                        .font(ty::TOAST)
                        .color(c.marker)
                        .a11y_hidden(),
                );
            pill = pill.child(
                rune_headless::Button::new(btn)
                    .label(action.to_owned())
                    .with_acts(acts)
                    .build(),
            );
        }
        stack = stack.child(pill);
    }
    col()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .items_center()
        .justify_end()
        .pb(bottom)
        .child(stack)
}

/// A popover panel's paper (`.panel`): pass it to an anchored popover as its surface.
pub fn panel(ui: &Ui) -> El {
    let c = &ui.c;
    col()
        .w((ui.width - 24.0).clamp(0.0, 340.0))
        .pt(18.0)
        .px(18.0)
        .pb(16.0)
        .gap(10.0)
        .radius(radius::PANEL)
        .fill(c.surface)
        .border(1.5, c.line2)
        .box_shadow(shadow::lift(18.0, 40.0, 0.2))
        .transition(Transition::scale(motion::ENTER_SCALE).combined(Transition::opacity()))
        .transition_motion(motion::POP, motion::POP)
}
