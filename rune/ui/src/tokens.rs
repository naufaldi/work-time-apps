//! Scene & Ledger tokens, copied from the `:root` of `design/scene-ledger.html` and the
//! production stylesheet (`src/styles.css` at main b0015af). Hex values are kept as written there
//! so a reviewer can diff them against the source; [`rgb`] turns one into a Rune colour.

use rune::{Color, Shadow, Spring};

/// The design's colours as `0xRRGGBB`, by job.
pub mod hex {
    /// Ruled ledger paper behind Today.
    pub const PAPER: u32 = 0xF6F2E9;
    /// Raised paper: fields, popovers, dialogs.
    pub const SURFACE: u32 = 0xFFFDF8;
    /// Row rules and hairlines.
    pub const LINE: u32 = 0xE2DACB;
    /// Control borders.
    pub const LINE2: u32 = 0xCFC5B2;
    /// Primary text and the solid button.
    pub const INK: u32 = 0x17171C;
    /// Secondary text.
    pub const SOFT: u32 = 0x69655B;
    /// Tertiary text: captions, section labels.
    pub const FAINT: u32 = 0x8C8677;
    /// The current subject only: active task, remaining time.
    pub const MARKER: u32 = 0xFFC83D;
    /// The active row's tint.
    pub const MARKER_TINT: u32 = 0xFFF0C2;
    /// A done pomodoro pip and the brand dot.
    pub const PIP: u32 = 0xEF4F35;
    /// A planned, not yet done, pomodoro pip.
    pub const PIP_EMPTY: u32 = 0xE9C9BF;
    /// The dark tactile button.
    pub const PILL: u32 = 0x1D1712;
    /// The yellow circle inside the tactile button.
    pub const PILL_DOT: u32 = 0xFFD452;
    /// The quiet button and select trigger fill.
    pub const QUIET: u32 = 0xF1EBDD;
    /// The segmented control's well.
    pub const WELL: u32 = 0xECE6D8;
    /// Error text.
    pub const ERROR: u32 = 0xB2321C;
    /// The danger button.
    pub const DANGER: u32 = 0xB3341B;
    /// The danger button's hard bottom edge.
    pub const DANGER_EDGE: u32 = 0x6E1D0D;
    /// Links inside panels.
    pub const LINK: u32 = 0x8A2A17;
    /// A switch that is on (the break green).
    pub const SWITCH_ON: u32 = 0x23806F;

    pub const IDLE_TOP: u32 = 0xFFCF3F;
    pub const IDLE_BOT: u32 = 0xFFF1BF;
    pub const IDLE_INK: u32 = 0x2A1E0E;
    pub const IDLE_A: u32 = 0xF2A93B;
    pub const IDLE_B: u32 = 0xE8862F;
    pub const FOCUS_TOP: u32 = 0xFF6E47;
    pub const FOCUS_BOT: u32 = 0xFFC38A;
    pub const FOCUS_INK: u32 = 0x2B1208;
    pub const FOCUS_A: u32 = 0xE2502F;
    pub const FOCUS_B: u32 = 0xB83A22;
    pub const BREAK_TOP: u32 = 0x7FD3C4;
    pub const BREAK_BOT: u32 = 0xE3F6EF;
    pub const BREAK_INK: u32 = 0x0F2A26;
    pub const BREAK_A: u32 = 0x3FAE9B;
    pub const BREAK_B: u32 = 0x23806F;
}

/// A token from [`hex`] as a Rune colour.
pub fn rgb(hex: u32) -> Color {
    Color::srgb(hex)
}

/// A token with straight alpha, as CSS `rgba()` writes it.
pub fn rgba(hex: u32, alpha: f32) -> Color {
    Color::srgb(hex).alpha(alpha)
}

/// The ledger surface's colours, resolved once per view.
#[derive(Clone, Copy, Debug)]
pub struct Ledger {
    pub paper: Color,
    pub surface: Color,
    pub line: Color,
    pub line2: Color,
    pub ink: Color,
    pub soft: Color,
    pub faint: Color,
    pub marker: Color,
    pub marker_tint: Color,
    pub pip: Color,
    pub pip_empty: Color,
    pub pill: Color,
    pub pill_dot: Color,
    pub quiet: Color,
    pub well: Color,
    pub error: Color,
    pub danger: Color,
    pub danger_edge: Color,
    pub link: Color,
    pub switch_on: Color,
}

impl Ledger {
    pub fn new() -> Ledger {
        use hex::*;
        Ledger {
            paper: rgb(PAPER),
            surface: rgb(SURFACE),
            line: rgb(LINE),
            line2: rgb(LINE2),
            ink: rgb(INK),
            soft: rgb(SOFT),
            faint: rgb(FAINT),
            marker: rgb(MARKER),
            marker_tint: rgb(MARKER_TINT),
            pip: rgb(PIP),
            pip_empty: rgb(PIP_EMPTY),
            pill: rgb(PILL),
            pill_dot: rgb(PILL_DOT),
            quiet: rgb(QUIET),
            well: rgb(WELL),
            error: rgb(ERROR),
            danger: rgb(DANGER),
            danger_edge: rgb(DANGER_EDGE),
            link: rgb(LINK),
            switch_on: rgb(SWITCH_ON),
        }
    }
}

impl Default for Ledger {
    fn default() -> Self {
        Ledger::new()
    }
}

/// Which sky the Scene paints: yellow while idle, tomato while focusing, mint on a break.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mood {
    #[default]
    Idle,
    Focus,
    Break,
}

/// One Scene sky: the gradient, the ink on it and the two hill tones.
#[derive(Clone, Copy, Debug)]
pub struct Sky {
    pub top: Color,
    pub bottom: Color,
    pub ink: Color,
    pub hill_a: Color,
    pub hill_b: Color,
}

impl Sky {
    pub fn of(mood: Mood) -> Sky {
        use hex::*;
        let [top, bottom, ink, a, b] = match mood {
            Mood::Idle => [IDLE_TOP, IDLE_BOT, IDLE_INK, IDLE_A, IDLE_B],
            Mood::Focus => [FOCUS_TOP, FOCUS_BOT, FOCUS_INK, FOCUS_A, FOCUS_B],
            Mood::Break => [BREAK_TOP, BREAK_BOT, BREAK_INK, BREAK_A, BREAK_B],
        };
        Sky {
            top: rgb(top),
            bottom: rgb(bottom),
            ink: rgb(ink),
            hill_a: rgb(a),
            hill_b: rgb(b),
        }
    }
}

/// Corner radii in points.
pub mod radius {
    /// Small chips' inner corners and the done checkbox.
    pub const CHECK: f32 = 8.0;
    /// Select options.
    pub const OPTION: f32 = 9.0;
    /// Solid, quiet and danger buttons; the quick-add's add button.
    pub const BUTTON: f32 = 12.0;
    /// Select lists.
    pub const LIST: f32 = 14.0;
    /// The quick-add field and Up next card.
    pub const FIELD: f32 = 16.0;
    /// Popover panels and the active row.
    pub const PANEL: f32 = 18.0;
    /// Dialog cards.
    pub const CARD: f32 = 22.0;
    /// Fully round: pills, chips, segmented control.
    pub const ROUND: f32 = 999.0;
}

/// Spacing steps in points, from the gaps and paddings the stylesheet uses.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
    pub const XXL: f32 = 40.0;
}

/// Hit target sizes in points.
pub mod target {
    /// The smallest target the stylesheet allows on a coarse pointer.
    pub const TOUCH: f32 = 44.0;
}

/// Focus ring: `:focus-visible { outline: 2.5px solid var(--ink); outline-offset: 2px }`.
pub mod focus {
    pub const WIDTH: f32 = 2.5;
    pub const OFFSET: f32 = 2.0;
}

/// Shadows, each one layer of a `box-shadow` in the stylesheet.
pub mod shadow {
    use super::{Color, Shadow, rgba};

    const fn layer(y: f32, blur: f32, color: Color, inset: bool) -> Shadow {
        Shadow {
            x: 0.0,
            y,
            blur,
            spread: 0.0,
            color,
            inset,
        }
    }

    /// A tactile button's hard bottom edge (`0 Npx 0 #000`), `depth` points deep.
    pub fn edge(depth: f32) -> Shadow {
        layer(depth, 0.0, Color::BLACK, false)
    }

    /// The top highlight on dark tactile buttons (`inset 0 1px 0 rgba(255,255,255,.16)`).
    pub fn top_light(alpha: f32) -> Shadow {
        layer(1.0, 0.0, Color::WHITE.alpha(alpha), true)
    }

    /// The soft cast under the Scene pill and row play button.
    pub fn cast(y: f32, blur: f32, alpha: f32) -> Shadow {
        layer(y, blur, rgba(0x1E0F05, alpha), false)
    }

    /// The lift under popovers, lists and dialogs.
    pub fn lift(y: f32, blur: f32, alpha: f32) -> Shadow {
        layer(y, blur, rgba(0x3C280A, alpha), false)
    }

    /// The sunken well of the segmented control (\`inset 0 1px 2px rgba(60,40,10,.12)\`).
    pub fn well() -> Shadow {
        layer(1.0, 2.0, rgba(0x3C280A, 0.12), true)
    }

    /// The paper lip under raised fields and icon buttons (`0 2px 0 rgba(120,100,60,.08)`).
    pub fn lip(alpha: f32) -> Shadow {
        layer(2.0, 0.0, rgba(0x78643C, alpha), false)
    }
}

/// Motion, mapped from the stylesheet's ease-out curves (`--ease: cubic-bezier(.23,1,.32,1)`)
/// to critically damped springs of about the same settle time. Rune swaps spatial travel for a
/// short fade when the system asks to reduce motion.
pub mod motion {
    use super::Spring;

    /// Press feedback: a tactile button sinking into its lip (CSS `:active`, instant down).
    pub const PRESS: Spring = Spring::new(0.12, 0.0);
    /// Small state changes: a switch thumb, a checkbox fill, the segmented indicator (160ms).
    pub const TOGGLE: Spring = Spring::new(0.2, 0.0);
    /// A popover, select list or row entering (140–150ms ease-out).
    pub const POP: Spring = Spring::new(0.18, 0.0);
    /// Toasts and dialogs (180–200ms ease-out).
    pub const SURFACE: Spring = Spring::new(0.24, 0.0);
    /// The scale a popover or dialog starts from as it fades in.
    pub const ENTER_SCALE: f32 = 0.97;
}
