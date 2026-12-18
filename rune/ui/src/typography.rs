//! The three Scene & Ledger typefaces and the type scale.
//!
//! Bricolage Grotesque sets headlines and row titles, Fredoka sets every clock and call to action,
//! and Figtree sets UI text. All three are the Latin subsets of the variable fonts the current app
//! ships, under the SIL Open Font License 1.1. Fredoka has no tabular figures, so set clocks with
//! [`crate::display::clock`], which gives each digit a fixed cell.

use rune::{Family, TextStyle};

/// Font files to pass as `AppSpec::fonts`.
pub const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/figtree.woff2"),
    include_bytes!("../assets/fonts/bricolage-grotesque.woff2"),
    include_bytes!("../assets/fonts/fredoka.woff2"),
];

/// The fonts' copyright notices and the full OFL 1.1 text. The licence requires it to travel with
/// every copy of the fonts, so an app embedding [`FONTS`] shows or ships it (an About or
/// licences screen, or a file in the bundle).
pub const FONT_LICENSE: &str = include_str!("../assets/fonts/OFL.txt");

/// `AppSpec::families`: Figtree is the sans slot every unstyled text falls back to.
pub const FAMILIES: (&str, &str) = (UI_FAMILY, "ui-monospace");

// The subsets carry no typographic family name (name ID 16), so Rune registers each variable
// font under its default instance's legacy name (ID 1). Weights still come from the `wght` axis.
pub const UI_FAMILY: &str = "Figtree Light";
pub const HEADLINE_FAMILY: &str = "Bricolage Grotesque 96pt ExtraBold";
pub const CLOCK_FAMILY: &str = "Fredoka Light";

const UI: Family = Family::Named(UI_FAMILY);
const HEADLINE: Family = Family::Named(HEADLINE_FAMILY);
const CLOCK: Family = Family::Named(CLOCK_FAMILY);

const fn ui(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).family(UI)
}
const fn headline(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).family(HEADLINE)
}
const fn clock(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).family(CLOCK)
}

/// Today's sentence headline (`.sent`: 42px/1.14, -0.028em).
pub const SENTENCE: TextStyle = headline(42.0, 700.0)
    .lh(42.0 * 1.14)
    .tracking(-0.028 * 42.0);
/// A dialog title (`.card h2`).
pub const DIALOG_TITLE: TextStyle = headline(26.0, 700.0).lh(26.0 * 1.15).tracking(-0.02 * 26.0);
/// A to-do row's title (`.rt`).
pub const ROW_TITLE: TextStyle = headline(20.0, 600.0).tracking(-0.012 * 20.0);
/// The brand word in the window bar.
pub const BRAND: TextStyle = headline(15.0, 700.0).tracking(-0.01 * 15.0);

/// Sub-headline copy under the sentence (`.sub`).
pub const LEAD: TextStyle = ui(15.5, 400.0);
/// Body copy in panels and dialogs.
pub const BODY: TextStyle = ui(14.5, 500.0).lh(14.5 * 1.45);
/// Controls: buttons, segments, settings rows.
pub const CONTROL: TextStyle = ui(14.0, 650.0);
/// The solid and quiet buttons (`.btn`).
pub const BUTTON: TextStyle = ui(14.5, 700.0);
/// Ghost and compact buttons (\`.ghost-btn\`, \`.qa .add\`).
pub const BUTTON_SMALL: TextStyle = ui(14.0, 700.0);
/// A settings row's label (\`.setting\`).
pub const SETTING: TextStyle = ui(14.0, 600.0);
/// A select trigger (\`.effort\`).
pub const SELECT: TextStyle = ui(13.0, 600.0);
/// A select option, and the chosen one.
pub const OPTION: TextStyle = ui(14.0, 600.0);
pub const OPTION_SELECTED: TextStyle = ui(14.0, 750.0);
/// A chip's label (\`.chip\`).
pub const CHIP: TextStyle = ui(13.0, 700.0);
/// Error text under a field (\`.qa-error\`).
pub const ERROR: TextStyle = ui(13.5, 600.0);
/// A toast's message.
pub const TOAST: TextStyle = ui(14.0, 600.0);
/// Text people type: 16pt so nothing zooms and it reads at arm's length.
pub const INPUT: TextStyle = ui(16.0, 400.0);
/// Small labels: chips, meta lines, errors.
pub const SMALL: TextStyle = ui(13.0, 650.0);
/// Section labels (`.row-heading`): 12px, 0.08em, upper case.
pub const SECTION: TextStyle = ui(12.0, 750.0).tracking(0.08 * 12.0);
/// Keycaps (`kbd`).
pub const KBD: TextStyle = ui(11.0, 700.0);

/// The live clock inside the sentence and on the active row.
pub const CLOCK_INLINE: TextStyle = clock(42.0, 600.0).tracking(-0.01 * 42.0);
/// The active row's running clock (\`.rclock\`): Fredoka 30 in the focus red, soft when paused.
pub const CLOCK_ROW: TextStyle = clock(30.0, 600.0);
/// The live clock in the segmented control and history durations.
pub const CLOCK_SMALL: TextStyle = clock(16.0, 600.0);
/// The live clock beside "Scene" in the view switch (\`.seg .mini\`).
pub const CLOCK_BAR: TextStyle = clock(14.0, 600.0);
/// The Scene pill's label (`.pill`).
pub const PILL: TextStyle = clock(22.0, 600.0);
/// The row's Scene button (`.go`).
pub const GO: TextStyle = clock(16.0, 600.0);

/// The Scene timer: `clamp(96px, 24vh, 196px)` of the window height.
pub fn scene_timer(window_height: f32) -> TextStyle {
    clock((window_height * 0.24).clamp(96.0, 196.0), 600.0).tracking(-0.02 * 96.0)
}
