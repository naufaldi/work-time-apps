//! A pick-one menu (the effort select): a quiet pill trigger and a paper listbox anchored under
//! it. `rune_headless::Select` owns the behaviour: Space, Return or a click opens it, arrows
//! move the highlight, Return or a click picks, Escape or a click outside closes and focus goes
//! back to the trigger.

use rune::{El, Tx, icon, row, text};
use rune_headless::{Select, SelectOption, SelectState};

use crate::icons;
use crate::tokens::{motion, radius, shadow};
use crate::typography as ty;
use crate::ui::Ui;

/// One choice in a [`PickList`].
#[derive(Clone, Debug)]
pub struct Choice {
    pub id: String,
    pub label: String,
}

impl Choice {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Choice {
            id: id.into(),
            label: label.into(),
        }
    }
}

/// The effort select and every other pick-one in the app.
pub struct PickList<S: 'static> {
    key: String,
    label: String,
    choices: Vec<Choice>,
    current: Option<String>,
    lens: fn(&mut S) -> &mut SelectState,
    disabled: bool,
}

impl<S: 'static> PickList<S> {
    /// `lens` points at this menu's open state in the app state.
    pub fn new(
        key: impl Into<String>,
        label: impl Into<String>,
        lens: fn(&mut S) -> &mut SelectState,
    ) -> Self {
        PickList {
            key: key.into(),
            label: label.into(),
            choices: Vec::new(),
            current: None,
            lens,
            disabled: false,
        }
    }
    pub fn choice(mut self, choice: Choice) -> Self {
        self.choices.push(choice);
        self
    }
    pub fn current(mut self, id: Option<impl Into<String>>) -> Self {
        self.current = id.map(Into::into);
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Returns the trigger and pushes the open listbox onto `layer`, which the view hands to
    /// `rune_headless::root` (or [`crate::overlay::with_layer`]) so it draws above everything.
    pub fn build(
        self,
        ui: &Ui,
        state: &SelectState,
        layer: &mut Vec<El>,
        on_choose: impl Fn(&mut S, &str, &mut Tx) + Clone + 'static,
    ) -> El {
        let c = ui.c;
        let options: Vec<SelectOption> = self
            .choices
            .iter()
            .map(|ch| SelectOption::new(ch.id.clone(), ch.label.clone()))
            .collect();
        let current_label = self
            .current
            .as_deref()
            .and_then(|id| self.choices.iter().find(|ch| ch.id == id))
            .map(|ch| ch.label.clone())
            .unwrap_or_else(|| self.label.clone());
        let trigger = row()
            .h(ui.target(32.0))
            .pl(12.0)
            .pr(10.0)
            .gap(6.0)
            .center_y()
            .radius(radius::ROUND)
            .fill(c.quiet)
            .opacity(if self.disabled { 0.5 } else { 1.0 })
            .child(
                text(current_label)
                    .font(ty::SELECT)
                    .color(c.ink)
                    .a11y_hidden(),
            )
            .child(
                icon(&icons::CHEVRON_DOWN, 12.0)
                    .color(c.ink.alpha(0.55))
                    .a11y_hidden(),
            );
        let surface = rune::col()
            .min_w(150.0)
            .padding(6.0)
            .gap(2.0)
            .radius(radius::LIST)
            .fill(c.surface)
            .border(1.5, c.line2)
            .box_shadow(shadow::lift(12.0, 28.0, 0.16));
        let lens = self.lens;
        Select::new(self.key)
            .label(self.label)
            .options(&options)
            .current(self.current.as_deref())
            .disabled(self.disabled)
            .trigger(if self.disabled {
                trigger
            } else {
                ui.paper_button(trigger)
            })
            .surface(surface)
            .transition(
                rune::Transition::scale(motion::ENTER_SCALE).combined(rune::Transition::opacity()),
            )
            .render_option({
                let option_h = ui.target(36.0);
                move |o| {
                    let mut r = row()
                        .w_full()
                        .h(option_h)
                        .px(10.0)
                        .gap(12.0)
                        .center_y()
                        .justify_between()
                        .radius(radius::OPTION)
                        .child(
                            text(o.label.to_owned())
                                .font(if o.selected {
                                    ty::OPTION_SELECTED
                                } else {
                                    ty::OPTION
                                })
                                .color(c.ink)
                                .a11y_hidden(),
                        );
                    if o.highlighted {
                        r = r.fill(c.marker_tint);
                    }
                    if o.selected {
                        r = r.child(
                            rune::el()
                                .size(8.0, 8.0)
                                .radius(4.0)
                                .fill(c.pip)
                                .a11y_hidden(),
                        );
                    }
                    r
                }
            })
            .open_state(state, move |s: &mut S| lens(s))
            .on_choose(on_choose)
            .build(layer)
    }
}
