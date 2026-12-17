//! Scene & Ledger colours and type the shell's own surfaces use (main's `styles.css` tokens).
//! Family names match `wt_ui::typography`, which registers the fonts app-wide.

use rune::{Color, Family, TextStyle, hex};

pub struct Palette {
    pub paper: Color,
    pub surface: Color,
    pub ink: Color,
    pub soft: Color,
    pub line2: Color,
    pub marker: Color,
    pub marker_tint: Color,
    pub pip: Color,
    pub pill: Color,
    pub pill_dot: Color,
    pub break_a: Color,
    pub break_b: Color,
    pub quiet: Color,
    pub badge: Color,
    pub scrim: Color,
}

pub fn palette() -> Palette {
    let c = |h: &str| hex(h).unwrap_or(Color::BLACK);
    Palette {
        paper: c("#f6f2e9"),
        surface: c("#fffdf8"),
        ink: c("#17171c"),
        soft: c("#69655b"),
        line2: c("#cfc5b2"),
        marker: c("#ffc83d"),
        marker_tint: c("#fff0c2"),
        pip: c("#ef4f35"),
        pill: c("#1d1712"),
        pill_dot: c("#ffd452"),
        break_a: c("#3fae9b"),
        break_b: c("#23806f"),
        quiet: c("#f1ebdd"),
        badge: c("#8a2a17"),
        scrim: c("#17171c80"),
    }
}

const UI: Family = Family::Named("Figtree Light");
const HEADLINE: Family = Family::Named("Bricolage Grotesque 96pt ExtraBold");
const CLOCK: Family = Family::Named("Fredoka Light");

/// `.mini-kind`: 12.5px, 700, upper case, 0.04em.
pub const KIND: TextStyle = TextStyle::new(12.5, 700.0).family(UI).tracking(0.04 * 12.5);
/// `.mini-top .setting`.
pub const SETTING: TextStyle = TextStyle::new(12.5, 600.0).family(UI);
/// `.mini-time`: Fredoka 44px, 600, tabular.
pub const CLOCK_BIG: TextStyle = TextStyle::new(44.0, 600.0)
    .family(CLOCK)
    .features("'tnum' 1")
    .tracking(-0.01 * 44.0);
/// `.mini-task`: Bricolage 15px, 700.
pub const TASK: TextStyle = TextStyle::new(15.0, 700.0).family(HEADLINE);
/// `.mini-done` and notices.
pub const DETAIL: TextStyle = TextStyle::new(12.5, 650.0).family(UI);
/// `.pill.mini-pill`: Fredoka 16px, 600.
pub const PILL: TextStyle = TextStyle::new(16.0, 600.0).family(CLOCK);
/// `.btn` at the mini's 13.5px.
pub const BUTTON: TextStyle = TextStyle::new(13.5, 700.0).family(UI);
/// Dialog title and body (`.card h2`, body copy).
pub const DIALOG_TITLE: TextStyle = TextStyle::new(22.0, 700.0).family(HEADLINE);
pub const BODY: TextStyle = TextStyle::new(14.5, 500.0).family(UI).lh(14.5 * 1.45);
pub const DIALOG_BUTTON: TextStyle = TextStyle::new(14.5, 700.0).family(UI);
