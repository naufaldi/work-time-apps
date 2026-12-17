//! The per-view context every component reads: palette, window class and pointer kind.

use rune::Cx;

use crate::responsive::{Breakpoint, min_target};
use crate::tokens::{Ledger, focus};

/// What a component needs to know about the window it draws in. Make one at the top of a view
/// with [`Ui::install`] and pass it by reference.
#[derive(Clone, Copy, Debug)]
pub struct Ui {
    pub c: Ledger,
    pub width: f32,
    pub height: f32,
    pub breakpoint: Breakpoint,
    /// The primary pointer can't hover (touch or pen): targets grow to 44pt.
    pub hover_none: bool,
    pub reduced_motion: bool,
}

impl Ui {
    /// Reads the window and sets the window-wide defaults: ink text and the design's keyboard
    /// focus ring (2.5pt ink, 2pt outside), shown only when focus came from the keyboard.
    pub fn install<S>(cx: &mut Cx<S>) -> Ui {
        let c = Ledger::new();
        cx.foreground(c.ink);
        cx.focus_ring(focus::WIDTH, focus::OFFSET, c.ink);
        let (width, height) = cx.window_size();
        Ui {
            c,
            width,
            height,
            breakpoint: Breakpoint::of_width(width),
            hover_none: cx.hover_none(),
            reduced_motion: cx.is_reduced_motion(),
        }
    }

    /// A context for a fixed window size, for tests and stories that don't run a view.
    pub fn fixed(width: f32, height: f32) -> Ui {
        Ui {
            c: Ledger::new(),
            width,
            height,
            breakpoint: Breakpoint::of_width(width),
            hover_none: false,
            reduced_motion: false,
        }
    }

    /// `own` points, raised to 44 on a pointer that can't hover.
    pub fn target(&self, own: f32) -> f32 {
        min_target(self.hover_none, own)
    }
}
