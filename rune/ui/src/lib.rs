//! Scene & Ledger, the Work Time design system, as native Rune components.
//!
//! The canonical design is `design/design.md`: the editorial Today Ledger on ruled paper for
//! to-dos and the illustrated Focus Scene for the Pomodoro, sharing one live timer. Tokens and
//! measurements come from that sketch and from the current app's stylesheet so the native app
//! looks the same. Behaviour (roles, focus, keys, dismissal) comes from `rune_headless`; this
//! crate supplies only the look, as UI SDK did for the React app.
//!
//! Every view starts with [`Ui::install`]; components take the [`Ui`] it returns and are generic
//! over the app's state type.

#![forbid(unsafe_code)]

pub mod button;
pub mod display;
pub mod field;
pub mod icons;
pub mod overlay;
pub mod responsive;
pub mod select;
pub mod toggle;
pub mod tokens;
pub mod typography;
mod ui;

pub use button::{Button, Tactile, TactileButton, Variant, icon_button, kbd};
pub use display::{ChipDot, chip, clock, effort_chip, marker, pips, section_label};
pub use field::{TextField, add_button};
pub use overlay::{Confirm, ConfirmDialog, Toast, panel, toasts, with_layer};
pub use responsive::Breakpoint;
pub use select::{Choice, PickList};
pub use toggle::{DoneCheckbox, Segment, Switch, ViewSwitch};
pub use tokens::{Ledger, Mood, Sky};
pub use ui::Ui;

/// Re-exported so apps hold the select state type without naming `rune_headless`.
pub use rune_headless::SelectState;
