//! Window-size classes taken from the stylesheet's media queries, so a screen asks one question
//! ("how much room is there?") instead of repeating pixel widths.

/// How wide the window is, from widest to narrowest. Each step matches a `max-width` query in
/// `src/styles.css`: 1100 hides the mini label, 1000 drops the brand and live clock from the bar,
/// 720 stacks the bar into two rows with full-width segments, and 360 drops the account dot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Breakpoint {
    Tiny,
    Narrow,
    Compact,
    Medium,
    Wide,
}

impl Breakpoint {
    pub fn of_width(width: f32) -> Breakpoint {
        match width {
            w if w <= 360.0 => Breakpoint::Tiny,
            w if w <= 720.0 => Breakpoint::Narrow,
            w if w <= 1000.0 => Breakpoint::Compact,
            w if w <= 1100.0 => Breakpoint::Medium,
            _ => Breakpoint::Wide,
        }
    }

    /// The window bar stacks into two rows and segments fill the width.
    pub fn stacks(self) -> bool {
        self <= Breakpoint::Narrow
    }

    /// The bar has room for the brand word and the live clock beside "Scene".
    pub fn shows_brand(self) -> bool {
        self >= Breakpoint::Medium
    }
}

/// The smallest side a control may have: 44pt when the primary pointer can't hover (touch,
/// pen), else the control's own size.
pub fn min_target(hover_none: bool, own: f32) -> f32 {
    if hover_none {
        own.max(crate::tokens::target::TOUCH)
    } else {
        own
    }
}
