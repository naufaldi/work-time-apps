//! The app's icons. Tint them with `.color()`.

use rune::Icon;

pub static PLAY: Icon = Icon::svg(
    "wt-play",
    r#"<svg viewBox="0 0 14 14" xmlns="http://www.w3.org/2000/svg"><path d="M3.5 1.5v11l9-5.5z" fill="currentColor"/></svg>"#,
);
pub static PAUSE: Icon = Icon::svg(
    "wt-pause",
    r#"<svg viewBox="0 0 14 14" xmlns="http://www.w3.org/2000/svg"><rect x="2.5" y="1.5" width="3.2" height="11" rx="1" fill="currentColor"/><rect x="8.3" y="1.5" width="3.2" height="11" rx="1" fill="currentColor"/></svg>"#,
);
pub static STOP: Icon = Icon::svg(
    "wt-stop",
    r#"<svg viewBox="0 0 14 14" xmlns="http://www.w3.org/2000/svg"><rect x="2.5" y="2.5" width="9" height="9" rx="2" fill="currentColor"/></svg>"#,
);
pub static CUP: Icon = Icon::svg(
    "wt-cup",
    r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path d="M2.5 5h8.5v4.2A3.8 3.8 0 0 1 7.2 13h-.9a3.8 3.8 0 0 1-3.8-3.8zM11 6h1.2a1.8 1.8 0 0 1 0 3.6H11" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/></svg>"#,
);
pub static DROP: Icon = Icon::svg(
    "wt-drop",
    r#"<svg viewBox="0 0 14 14" xmlns="http://www.w3.org/2000/svg"><path d="M7 1.6c2.3 2.8 4 5 4 7a4 4 0 0 1-8 0c0-2 1.7-4.2 4-7z" fill="currentColor"/></svg>"#,
);
pub static CHEVRON_DOWN: Icon = Icon::svg(
    "wt-chevron-down",
    r#"<svg viewBox="0 0 12 12" xmlns="http://www.w3.org/2000/svg"><path d="M2.5 4.5 6 8l3.5-3.5" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,
);
pub static CHEVRON_RIGHT: Icon = Icon::svg(
    "wt-chevron-right",
    r#"<svg viewBox="0 0 12 12" xmlns="http://www.w3.org/2000/svg"><path d="M4.5 2.5 8 6l-3.5 3.5" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,
);
pub static TICK: Icon = Icon::svg(
    "wt-tick",
    r#"<svg viewBox="0 0 12 12" xmlns="http://www.w3.org/2000/svg"><path d="M2 6.5l2.6 2.5L10 3" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,
);
pub static BELL: Icon = Icon::svg(
    "wt-bell",
    r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path d="M4 11.25V7.5a4 4 0 0 1 8 0v3.75l1.25 1.25H2.75zM6.5 13.75a1.6 1.6 0 0 0 3 0" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" stroke-linecap="round"/></svg>"#,
);
pub static MINI: Icon = Icon::svg(
    "wt-mini",
    r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><rect x="1.75" y="3.25" width="12.5" height="9.5" rx="2.25" fill="none" stroke="currentColor" stroke-width="1.5"/><rect x="7.5" y="7.25" width="5" height="3.75" rx="1" fill="currentColor"/></svg>"#,
);
pub static PENCIL: Icon = Icon::svg(
    "wt-pencil",
    r#"<svg viewBox="0 0 14 14" xmlns="http://www.w3.org/2000/svg"><path d="M9.2 2.3l2.5 2.5-6.9 6.9-3.1.6.6-3.1z" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"/></svg>"#,
);
pub static CROSS: Icon = Icon::svg(
    "wt-cross",
    r#"<svg viewBox="0 0 12 12" xmlns="http://www.w3.org/2000/svg"><path d="M3 3l6 6M9 3l-6 6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>"#,
);
/// A line of a list struck out in red pencil; its other lines take the text colour.
pub static STRIKE: Icon = Icon::svg(
    "wt-strike",
    r##"<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg"><path d="M6 7.5h12M6 17.5h8" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" opacity=".5"/><path d="M2.5 13C6 11.3 9 13.7 12 12.5s6-1.3 9.5-.4" fill="none" stroke="#B3341B" stroke-width="2.4" stroke-linecap="round"/></svg>"##,
);
/// A hand-drawn cross that marks a to-do for deletion.
pub static PENCIL_CROSS: Icon = Icon::svg(
    "wt-pencil-cross",
    r#"<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg"><path d="M5.5 5.2c3.8 3.6 8 8.6 13 13.8M18.8 4.8C14 9 9.3 13.7 5 19.5" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,
);

/// Every icon, for the gallery and tests.
pub static ALL: &[&Icon] = &[
    &PLAY,
    &PAUSE,
    &STOP,
    &CUP,
    &DROP,
    &CHEVRON_DOWN,
    &CHEVRON_RIGHT,
    &TICK,
    &BELL,
    &MINI,
    &PENCIL,
    &CROSS,
    &STRIKE,
    &PENCIL_CROSS,
];
