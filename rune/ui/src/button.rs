//! Buttons: the dark tactile pill at its three sizes, the flat buttons and the icon button.
//!
//! Behaviour (role, focus, Space and Return, disabled) comes from `rune_headless::Button`; the
//! look is Scene & Ledger's. A tactile button sinks into its hard bottom lip while pressed, as the
//! CSS `:active` rule compresses the `0 Npx 0 #000` shadow.

use rune::{Color, El, Icon, Shadow, Tx, el, icon, row, text};
use rune_headless::{self as hl, Acts};

use crate::icons;
use crate::tokens::{motion, radius, shadow};
use crate::typography as ty;
use crate::ui::Ui;

impl Ui {
    pub fn paper_button(&self, face: El) -> El {
        face.hover_fill(self.c.quiet.mix(self.c.line2, 0.55))
            .press_fill(self.c.line2)
    }

    fn dark_button(&self, face: El, fill: Color) -> El {
        face.hover_fill(fill.mix(self.c.soft, 0.4)).press_fill(fill)
    }
}

/// One of the three tactile sizes from the design: `.pill`, `.go` and `.play`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tactile {
    /// The Scene call to action: 64pt, a 46pt dot, Fredoka 22.
    Scene,
    /// A row's "Scene" button: 40pt, a 26pt dot, Fredoka 16.
    Go,
    /// A row's inline play: a 46pt circle with a 30pt dot and no text.
    Play,
}

struct TactileMetrics {
    height: f32,
    dot: f32,
    pad_left: f32,
    pad_right: f32,
    gap: f32,
    lip: f32,
    glyph: f32,
    top_light: f32,
}

impl Tactile {
    fn metrics(self) -> TactileMetrics {
        match self {
            Tactile::Scene => TactileMetrics {
                height: 64.0,
                dot: 46.0,
                pad_left: 9.0,
                pad_right: 26.0,
                gap: 12.0,
                lip: 5.0,
                glyph: 16.0,
                top_light: 0.18,
            },
            Tactile::Go => TactileMetrics {
                height: 40.0,
                dot: 26.0,
                pad_left: 8.0,
                pad_right: 14.0,
                gap: 8.0,
                lip: 3.0,
                glyph: 12.0,
                top_light: 0.16,
            },
            Tactile::Play => TactileMetrics {
                height: 46.0,
                dot: 30.0,
                pad_left: 8.0,
                pad_right: 8.0,
                gap: 0.0,
                lip: 3.0,
                glyph: 13.0,
                top_light: 0.16,
            },
        }
    }
}

/// A dark tactile button with the yellow dot. Every tactile button needs an accessible name;
/// [`Tactile::Play`] shows no text, so its name is the only thing a screen reader hears.
pub struct TactileButton {
    key: String,
    size: Tactile,
    name: String,
    text: Option<String>,
    glyph: &'static Icon,
    hint: Option<String>,
    disabled: bool,
    acts: Acts,
}

impl TactileButton {
    /// `name` is the accessible name and, except on [`Tactile::Play`], the visible text.
    pub fn new(key: impl Into<String>, size: Tactile, name: impl Into<String>) -> Self {
        let name = name.into();
        let text = (size != Tactile::Play).then(|| name.clone());
        TactileButton {
            key: key.into(),
            size,
            name,
            text,
            glyph: &icons::PLAY,
            hint: None,
            disabled: false,
            acts: Acts::default(),
        }
    }
    /// Visible text that differs from the accessible name ("Pause" for "Pause focus on Report").
    pub fn text(mut self, text: impl Into<String>) -> Self {
        if self.size != Tactile::Play {
            self.text = Some(text.into());
        }
        self
    }
    /// The glyph inside the dot: play by default.
    pub fn glyph(mut self, glyph: &'static Icon) -> Self {
        self.glyph = glyph;
        self
    }
    /// A keycap after the text, as the Scene pill shows `Space`.
    pub fn hint(mut self, key: impl Into<String>) -> Self {
        self.hint = Some(key.into());
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn on_press<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.acts.press(f);
        self
    }
    pub fn on_press_tx<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.acts.press_tx(f);
        self
    }

    pub fn build(self, ui: &Ui) -> El {
        let c = &ui.c;
        let mut m = self.size.metrics();
        m.height = ui.target(m.height);
        let round = self.size == Tactile::Play;
        let dot = row()
            .key("dot")
            .size(m.dot, m.dot)
            .radius(m.dot / 2.0)
            .fill(c.pill_dot)
            .center()
            .child(icon(self.glyph, m.glyph).color(c.pill))
            .a11y_hidden();
        let dot = if self.size == Tactile::Scene {
            dot.box_shadow(Shadow {
                x: 0.0,
                y: -3.0,
                blur: 0.0,
                spread: 0.0,
                color: Color::BLACK.alpha(0.14),
                inset: true,
            })
        } else {
            dot
        };
        let mut face = row()
            .key(self.key.clone())
            .h(m.height)
            .radius(m.height / 2.0)
            .fill(c.pill)
            .box_shadow(shadow::top_light(m.top_light))
            .center_y()
            .gap(m.gap)
            .child(dot);
        face = if round {
            face.w(m.height).justify_center()
        } else {
            face.pl(m.pad_left).pr(m.pad_right)
        };
        if let Some(t) = self.text {
            let style = if self.size == Tactile::Scene {
                ty::PILL
            } else {
                ty::GO
            };
            face = face.child(text(t).font(style).color(Color::WHITE).a11y_hidden());
        }
        if let Some(k) = self.hint {
            face = face.child(kbd_on_dark(&k));
        }
        if !self.disabled {
            face = ui
                .dark_button(face, c.pill)
                .press_offset(0.0, m.lip - 1.0)
                .press_motion(motion::PRESS, motion::PRESS);
        }
        let face = hl::Button::new(face)
            .label(self.name)
            .disabled(self.disabled)
            .with_acts(self.acts)
            .build();
        let lip = el()
            .key("lip")
            .absolute(0.0, m.lip)
            .w_full()
            .h(m.height)
            .radius(m.height / 2.0)
            .fill(Color::BLACK)
            .a11y_hidden();
        let lip = match self.size {
            Tactile::Scene => lip.box_shadow(shadow::cast(9.0, 28.0, 0.3)),
            Tactile::Play => lip.box_shadow(shadow::cast(3.0, 14.0, 0.22)),
            Tactile::Go => lip,
        };
        let dim = if self.disabled {
            if round { 0.35 } else { 0.6 }
        } else {
            1.0
        };
        el().key(format!("{}-tactile", self.key))
            .w_fit()
            .h(m.height)
            .opacity(dim)
            .child(lip)
            .child(face)
    }
}

/// A flat button's job: `.btn.solid`, `.btn.quiet`, `.btn.solid.danger` or `.ghost-btn`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Variant {
    /// The one primary action in a group: ink with a hard lip.
    #[default]
    Solid,
    /// A secondary action: Cancel, Not now.
    Quiet,
    /// A destructive confirmation.
    Danger,
    /// A low-emphasis action on paper: an outline pill.
    Ghost,
}

/// A text button. Pick one [`Variant::Solid`] per group; the rest are quiet or ghost.
pub struct Button {
    key: String,
    label: String,
    variant: Variant,
    icon: Option<&'static Icon>,
    disabled: bool,
    dimmed: bool,
    compact: bool,
    autofocus: bool,
    acts: Acts,
}

impl Button {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Button {
            key: key.into(),
            label: label.into(),
            variant: Variant::Solid,
            icon: None,
            disabled: false,
            dimmed: false,
            compact: false,
            autofocus: false,
            acts: Acts::default(),
        }
    }
    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }
    pub fn quiet(self) -> Self {
        self.variant(Variant::Quiet)
    }
    pub fn danger(self) -> Self {
        self.variant(Variant::Danger)
    }
    pub fn ghost(self) -> Self {
        self.variant(Variant::Ghost)
    }
    pub fn icon(mut self, icon: &'static Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Drawn quiet (paper fill, soft text, no lip) but still focusable and pressable, so its
    /// handler can explain what is missing: the quick-add's Add before anything is typed.
    pub fn dimmed(mut self, dimmed: bool) -> Self {
        self.dimmed = dimmed;
        self
    }
    /// The 38pt size used inside a field (\`.qa .add\`).
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }
    /// Focus this button when its dialog opens: the safe choice, usually Cancel.
    pub fn autofocus(mut self) -> Self {
        self.autofocus = true;
        self
    }
    pub fn on_press<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.acts.press(f);
        self
    }
    pub fn on_press_tx<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.acts.press_tx(f);
        self
    }

    pub fn build(self, ui: &Ui) -> El {
        let c = &ui.c;
        let (fill, ink, lip) = match self.variant {
            _ if self.dimmed && !self.disabled => (c.quiet, c.soft, None),
            Variant::Solid => (c.ink, Color::WHITE, Some(Color::BLACK)),
            Variant::Danger => (c.danger, Color::WHITE, Some(c.danger_edge)),
            Variant::Quiet => (c.quiet, c.ink, None),
            Variant::Ghost => (Color::TRANSPARENT, c.ink, None),
        };
        let ghost = self.variant == Variant::Ghost;
        let height = ui.target(if ghost {
            40.0
        } else if self.compact {
            38.0
        } else {
            42.0
        });
        let corner = if ghost { radius::ROUND } else { radius::BUTTON };
        let mut face = row()
            .key(self.key.clone())
            .h(height)
            .px(if ghost {
                14.0
            } else if self.compact {
                16.0
            } else {
                18.0
            })
            .radius(corner)
            .fill(fill)
            .center()
            .gap(8.0);
        if let Some(i) = self.icon {
            face = face.child(icon(i, 14.0).color(ink).a11y_hidden());
        }
        let style = if ghost || self.compact {
            ty::BUTTON_SMALL
        } else {
            ty::BUTTON
        };
        face = face.child(
            text(self.label.clone())
                .font(style)
                .color(ink)
                .a11y_hidden(),
        );
        if ghost {
            face = face.border(1.5, c.line2);
        } else if lip.is_some() {
            face = face.box_shadow(shadow::top_light(0.18));
        }
        if self.disabled {
            face = face.opacity(0.45);
        } else if lip.is_some() {
            face = if self.variant == Variant::Danger {
                face.hover_fill(c.danger.mix(c.danger_edge, 0.5))
                    .press_fill(c.danger_edge)
            } else {
                ui.dark_button(face, fill)
            }
            .press_offset(0.0, 2.0)
            .press_motion(motion::PRESS, motion::PRESS);
        } else {
            face = ui.paper_button(face);
        }
        if self.autofocus {
            face = face.autofocus();
        }
        let face = hl::Button::new(face)
            .label(self.label)
            .disabled(self.disabled)
            .with_acts(self.acts)
            .build();
        let mut root = el().key(format!("{}-button", self.key)).w_fit().h(height);
        if let (Some(lip), false) = (lip, self.disabled) {
            root = root.child(
                el().key("lip")
                    .absolute(0.0, 2.0)
                    .w_full()
                    .h(height)
                    .radius(corner)
                    .fill(lip)
                    .a11y_hidden(),
            );
        }
        root.child(face)
    }
}

/// A round icon-only button on paper (`.ib`). The label is required: it is the button's only
/// name for screen readers and its tooltip.
pub fn icon_button<S: 'static>(
    ui: &Ui,
    key: impl Into<String>,
    glyph: &'static Icon,
    label: impl Into<String>,
    on_press: impl Fn(&mut S) + 'static,
) -> El {
    let c = &ui.c;
    let side = ui.target(40.0);
    let label = label.into();
    let face = row()
        .key(key.into())
        .size(side, side)
        .radius(side / 2.0)
        .fill(c.surface)
        .border(1.5, c.line2)
        .box_shadow(shadow::lip(0.12))
        .press_scale(0.96)
        .press_motion(motion::PRESS, motion::PRESS)
        .center()
        .help(label.clone())
        .child(icon(glyph, 16.0).color(c.ink).a11y_hidden());
    let mut acts = Acts::default();
    acts.press(on_press);
    hl::Button::new(ui.paper_button(face))
        .label(label)
        .with_acts(acts)
        .build()
}

/// A keycap on paper (`kbd`).
pub fn kbd(ui: &Ui, key: &str) -> El {
    row()
        .px(6.0)
        .py(2.0)
        .radius(6.0)
        .fill(ui.c.ink.alpha(0.08))
        .child(text(key.to_owned()).font(ty::KBD).color(ui.c.ink))
}

fn kbd_on_dark(key: &str) -> El {
    row()
        .px(6.0)
        .py(2.0)
        .radius(6.0)
        .fill(Color::WHITE.alpha(0.16))
        .child(
            text(key.to_owned())
                .font(ty::KBD)
                .color(Color::WHITE.alpha(0.85)),
        )
        .a11y_hidden()
}
