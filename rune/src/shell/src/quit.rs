//! Quit during a focus asks first (P7), with main's words. Every other phase quits right away.
//! The prompt is part of the main window; the root draws [`prompt`] over its body.

use rune::{Cx, El, Tx, col, row, text};

use crate::Host;
use crate::style::{self, palette};

pub const TITLE: &str = "Quit and end this focus?";
pub const BODY: &str = "Quit ends this focus as partial: the minutes so far count, with no Pomodoro. If 0:00 has already passed, it counts as completed.";

/// The confirmation, while it is open: a modal card over a scrim. `Esc` or Keep focusing
/// closes it; Quit ends the focus as partial and quits.
pub fn prompt<S: Host>(s: &S, _: &mut Cx<S>) -> Option<El> {
    if !s.shell().quit_prompt {
        return None;
    }
    let p = palette();
    let keep = row()
        .key("quit/keep")
        .role("button")
        .label("Keep focusing")
        .focusable(true)
        .autofocus()
        .press_on_return()
        .h(42.0)
        .px(18.0)
        .center()
        .radius(12.0)
        .fill(p.quiet)
        .on_press(|s: &mut S| s.shell_mut().quit_prompt = false)
        .child(
            text("Keep focusing")
                .font(style::DIALOG_BUTTON)
                .color(p.ink),
        );
    let quit = row()
        .key("quit/confirm")
        .role("button")
        .label("Quit")
        .focusable(true)
        .press_on_return()
        .h(42.0)
        .px(18.0)
        .center()
        .radius(12.0)
        .fill(p.ink)
        .on_press(|s: &mut S, tx: &mut Tx| confirm(s, tx))
        .child(
            text("Quit")
                .font(style::DIALOG_BUTTON)
                .color(rune::Color::WHITE),
        );
    let card = col()
        .key("quit/card")
        .role("alertdialog")
        .label(TITLE)
        .modal(false, |s: &mut S| s.shell_mut().quit_prompt = false)
        .w(440.0)
        .padding(24.0)
        .gap(10.0)
        .radius(20.0)
        .fill(p.surface)
        .child(
            text(TITLE)
                .key("quit/title")
                .font(style::DIALOG_TITLE)
                .color(p.ink),
        )
        .child(text(BODY).font(style::BODY).color(p.soft).wrap().w_full())
        .child(
            row()
                .mt(8.0)
                .gap(8.0)
                .justify_end()
                .w_full()
                .child(keep)
                .child(quit),
        );
    Some(
        col()
            .key("quit")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .center()
            .fill(p.scrim)
            .child(card),
    )
}

/// Keys while the prompt is open: `Esc` keeps focusing. Returns true when it used the key.
pub fn on_key<S: Host>(s: &mut S, key: &rune::KeyEvent) -> bool {
    if s.shell().quit_prompt && matches!(key.key, rune::Key::Escape) {
        s.shell_mut().quit_prompt = false;
        return true;
    }
    false
}

fn confirm<S: Host>(s: &mut S, tx: &mut Tx) {
    s.shell_mut().quit_prompt = false;
    tx.quit();
}
