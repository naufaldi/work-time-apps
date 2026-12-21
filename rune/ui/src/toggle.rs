//! Things that hold an on/off or one-of-many state: the done checkbox, the setting switch and the
//! segmented view switch. Behaviour comes from `rune_headless`; the look is Scene & Ledger's.

use rune::{Color, Cx, El, Shadow, Tx, el, icon, row, text};
use rune_headless::{self as hl, Acts, Segmented, SegmentedItem};

use crate::icons;
use crate::tokens::{motion, radius, shadow};
use crate::typography as ty;
use crate::ui::Ui;

/// A to-do's done box (`.check`): a 24pt rounded square that fills with ink and a tick.
/// `label` names what it completes ("Done: Write the report").
pub struct DoneCheckbox {
    key: String,
    label: String,
    checked: bool,
    disabled: bool,
    acts: Acts,
}

impl DoneCheckbox {
    pub fn new(key: impl Into<String>, label: impl Into<String>, checked: bool) -> Self {
        DoneCheckbox {
            key: key.into(),
            label: label.into(),
            checked,
            disabled: false,
            acts: Acts::default(),
        }
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn on_toggle<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.acts.press(f);
        self
    }
    pub fn on_toggle_tx<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.acts.press_tx(f);
        self
    }

    pub fn build(self, ui: &Ui) -> El {
        let c = &ui.c;
        let side = 24.0;
        let hit = ui.target(side);
        let mut boxed = row()
            .key("box")
            .size(side, side)
            .radius(radius::CHECK)
            .center()
            .motion(motion::TOGGLE);
        boxed = if self.checked {
            boxed
                .fill(c.ink)
                .border(2.0, c.ink)
                .child(icon(&icons::TICK, 12.0).color(Color::WHITE))
        } else {
            boxed
                .fill(Color::TRANSPARENT)
                .border(2.0, c.line2)
                .hover_border(c.soft)
        };
        let content = row()
            .key(self.key)
            .size(hit, hit)
            .radius(radius::CHECK)
            .center()
            .opacity(if self.disabled { 0.45 } else { 1.0 })
            .child(boxed.a11y_hidden());
        hl::Checkbox::new(self.checked, content)
            .label(self.label)
            .disabled(self.disabled)
            .with_acts(self.acts)
            .build()
    }
}

/// A setting's on/off switch (`.switch`): a 40×24 track that turns green with a sliding thumb.
pub struct Switch {
    key: String,
    label: String,
    checked: bool,
    disabled: bool,
    show_label: bool,
    acts: Acts,
}

impl Switch {
    /// `label` names the setting; it is also shown to the left unless [`Switch::hide_label`].
    pub fn new(key: impl Into<String>, label: impl Into<String>, checked: bool) -> Self {
        Switch {
            key: key.into(),
            label: label.into(),
            checked,
            disabled: false,
            show_label: true,
            acts: Acts::default(),
        }
    }
    pub fn hide_label(mut self) -> Self {
        self.show_label = false;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn on_toggle<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.acts.press(f);
        self
    }
    pub fn on_toggle_tx<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.acts.press_tx(f);
        self
    }

    pub fn build(self, ui: &Ui) -> El {
        let c = &ui.c;
        let thumb = el()
            .key("thumb")
            .size(18.0, 18.0)
            .radius(9.0)
            .fill(Color::WHITE)
            .shadow(1.0, 2.0, Color::BLACK.alpha(0.25))
            .absolute(if self.checked { 19.0 } else { 3.0 }, 3.0)
            .motion(motion::TOGGLE);
        let track = el()
            .key("track")
            .size(40.0, 24.0)
            .radius(radius::ROUND)
            .fill(if self.checked { c.switch_on } else { c.line2 })
            .motion(motion::TOGGLE)
            .child(thumb)
            .a11y_hidden();
        let mut content = row()
            .key(self.key)
            .min_h(ui.target(if self.show_label { 40.0 } else { 24.0 }))
            .center_y()
            .gap(12.0)
            .radius(radius::BUTTON)
            .opacity(if self.disabled { 0.5 } else { 1.0 });
        if self.show_label {
            content = content.w_full().justify_between().child(
                text(self.label.clone())
                    .font(ty::SETTING)
                    .color(c.ink)
                    .shrink()
                    .wrap()
                    .a11y_hidden(),
            );
        }
        content = content.child(track);
        hl::Switch::new(self.checked, content)
            .label(self.label)
            .disabled(self.disabled)
            .with_acts(self.acts)
            .build()
    }
}

/// One segment of a [`ViewSwitch`].
pub struct Segment {
    pub id: String,
    pub label: String,
    /// A live clock shown after the label, in Fredoka pip red (the running timer beside "Scene").
    pub clock: Option<String>,
    /// The clock is holding (paused): drawn in the soft tone with a pause glyph.
    pub clock_paused: bool,
    /// A keycap after the label naming the segment's shortcut (\`T\` for Today).
    pub hint: Option<String>,
}

impl Segment {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Segment {
            id: id.into(),
            label: label.into(),
            clock: None,
            clock_paused: false,
            hint: None,
        }
    }
    pub fn hint(mut self, key: impl Into<String>) -> Self {
        self.hint = Some(key.into());
        self
    }
    pub fn clock(mut self, clock: Option<impl Into<String>>) -> Self {
        self.clock = clock.map(Into::into);
        self
    }
    /// Mark the clock as holding, so it reads as paused rather than running.
    pub fn clock_paused(mut self, paused: bool) -> Self {
        self.clock_paused = paused;
        self
    }
}

/// The window bar's view switch (`.seg`): segments in a sunken well with a raised paper
/// indicator that slides to the selected one. Arrow keys move between segments and select them;
/// Tab enters at the selected segment only. Under 1000pt it tightens the segments to keep the
/// live clock, drops the keycaps; under 720pt it fills the width with 44pt segments; on a sky
/// it turns translucent.
pub struct ViewSwitch {
    key: String,
    label: String,
    segments: Vec<Segment>,
    selected: usize,
    on_sky: Option<Color>,
}

impl ViewSwitch {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        ViewSwitch {
            key: key.into(),
            label: label.into(),
            segments: Vec::new(),
            selected: 0,
            on_sky: None,
        }
    }
    pub fn segment(mut self, segment: Segment) -> Self {
        self.segments.push(segment);
        self
    }
    pub fn selected(mut self, index: usize) -> Self {
        self.selected = index;
        self
    }
    /// Draw over a Scene sky whose ink is `ink`.
    pub fn on_sky(mut self, ink: Color) -> Self {
        self.on_sky = Some(ink);
        self
    }

    /// `on_select` receives the chosen segment's index. Reads the segments' laid-out boxes to
    /// place the sliding indicator, so it takes the view's `Cx`.
    pub fn build<S: 'static>(
        self,
        ui: &Ui,
        cx: &Cx<S>,
        on_select: impl Fn(&mut S, usize) + 'static,
    ) -> El {
        let c = ui.c;
        let stack = ui.breakpoint.stacks();
        let height = if stack { 44.0 } else { ui.target(32.0) };
        let ink = self.on_sky.unwrap_or(c.ink);
        let rest = self.on_sky.unwrap_or(c.soft);
        let key = self.key.clone();
        let item_key = {
            let key = key.clone();
            move |i: usize| format!("{key}-item-{i}")
        };
        let clock_key = {
            let key = key.clone();
            move |i: usize| format!("{key}-clock-{i}")
        };
        let selected = self.selected.min(self.segments.len().saturating_sub(1));

        let indicator = match (
            cx.layout_in(&self.key, &item_key(selected)),
            cx.layout(&self.key),
        ) {
            (Some([x, y, w, h]), Some([gx, gy, _, _])) => Some(
                el().key("indicator")
                    .absolute(x - gx, y - gy)
                    .size(w, h)
                    .radius(radius::ROUND)
                    .fill(if self.on_sky.is_some() {
                        Color::WHITE.alpha(0.85)
                    } else {
                        c.surface
                    })
                    .box_shadow(Shadow {
                        x: 0.0,
                        y: 1.0,
                        blur: 0.0,
                        spread: 0.0,
                        color: Color::WHITE,
                        inset: true,
                    })
                    .shadow(1.0, 3.0, Color::BLACK.alpha(0.12))
                    .motion(motion::TOGGLE)
                    .a11y_hidden(),
            ),
            _ => None,
        };

        // At compact widths the live clock stays beside "Scene"; the keycaps still wait for the
        // wide bar (\`.bar .seg .mini\`).
        let show_hints = ui.breakpoint.shows_brand();
        let pad = if stack {
            0.0
        } else if show_hints {
            16.0
        } else {
            8.0
        };
        let clocks: Vec<Option<String>> = self.segments.iter().map(|s| s.clock.clone()).collect();
        let paused: Vec<bool> = self.segments.iter().map(|s| s.clock_paused).collect();
        let hints: Vec<Option<String>> = self
            .segments
            .iter()
            .map(|s| s.hint.clone().filter(|_| show_hints))
            .collect();
        let kbd_fill = ink.alpha(0.08);
        let mut group = Segmented::new(self.key.clone())
            .label(self.label)
            .selected(selected);
        for s in self.segments {
            group = group.item(SegmentedItem::new(s.id, s.label));
        }
        let pip = c.pip;
        let group = group
            .render_item(move |st| {
                let mut item = row()
                    .key(item_key(st.index))
                    .h(height)
                    .px(pad)
                    .radius(radius::ROUND)
                    .hover_fill(ink.alpha(0.18))
                    .press_fill(ink.alpha(0.30))
                    .center()
                    .gap(8.0)
                    .child(
                        text(st.label.to_owned())
                            .font(ty::CONTROL)
                            .color(if st.selected { ink } else { rest })
                            .a11y_hidden(),
                    );
                if stack {
                    item = item.grow(1.0);
                }
                if let Some(Some(key)) = hints.get(st.index) {
                    item = item.child(
                        row()
                            .px(6.0)
                            .py(2.0)
                            .radius(6.0)
                            .fill(kbd_fill)
                            .child(text(key.clone()).font(ty::KBD).color(ink))
                            .a11y_hidden(),
                    );
                }
                if let Some(Some(clock)) = clocks.get(st.index) {
                    let held = paused.get(st.index).copied().unwrap_or(false);
                    let tone = if held { rest } else { pip };
                    let mut status = row().key(clock_key(st.index)).center_y().gap(5.0);
                    if held {
                        status = status.child(
                            icon(&icons::PAUSE, 10.0)
                                .key(format!("{}-pause", clock_key(st.index)))
                                .color(tone)
                                .a11y_hidden(),
                        );
                    }
                    let mut face = crate::display::clock(clock, ty::CLOCK_BAR, tone).min_w(44.0);
                    if held {
                        face = face.label(format!("Paused, {clock} left"));
                    }
                    item = item.child(status.child(face));
                }
                item
            })
            .on_select(move |s: &mut S, i, _| on_select(s, i))
            .build();

        let well = if self.on_sky.is_some() {
            Color::WHITE.alpha(0.35)
        } else {
            c.well
        };
        let mut root = el()
            .key(self.key)
            .padding(3.0)
            .radius(radius::ROUND)
            .fill(well)
            .box_shadow(shadow::well());
        root = if stack { root.w_full() } else { root.w_fit() };
        if let Some(ind) = indicator {
            root = root.child(ind);
        }
        root.child(if stack { group.w_full() } else { group })
    }
}
