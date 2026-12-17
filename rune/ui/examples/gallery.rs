//! The Scene & Ledger gallery: every token and component in one window, on synthetic data.
//!
//! `cargo run --example gallery` opens it. Headless proof (debug builds):
//! `target/debug/examples/gallery --snap ledger.png --settle --size 1280x1400`, with
//! `--scene select-open`, `--scene dialog`, `--scene focus`, `--size 390x1800` for narrow,
//! and `--tree tree.json` for the element and accessibility tree.

#![forbid(unsafe_code)]

use rune::{AppSpec, Cx, El, ScrollSpec, TextEdit, Tx, col, el, row, text};
use wt_ui::tokens::{Mood, Sky, hex, rgb};
use wt_ui::typography as ty;
use wt_ui::{
    Breakpoint, Button, ChipDot, Choice, ConfirmDialog, DoneCheckbox, PickList, Segment,
    SelectState, Switch, Tactile, TactileButton, TextField, Toast, Ui, ViewSwitch, add_button,
    chip, effort_chip, icon_button, icons, kbd, marker, pips, section_label, toasts, with_layer,
};

struct Gallery {
    view: usize,
    done: [bool; 3],
    notify: bool,
    water: bool,
    running: bool,
    task: TextEdit,
    effort: String,
    effort_menu: SelectState,
    error: Option<String>,
    tasks: Vec<String>,
    dialog: bool,
    toasts: Vec<(u32, String)>,
    next_toast: u32,
    mood: Mood,
}

impl Default for Gallery {
    fn default() -> Self {
        Gallery {
            view: 0,
            done: [true, false, false],
            notify: true,
            water: false,
            running: true,
            task: TextEdit::new(""),
            effort: "2".into(),
            effort_menu: SelectState::new(),
            error: None,
            tasks: vec![
                "Draft the quarterly letter".into(),
                "Reply to design review".into(),
            ],
            dialog: false,
            toasts: Vec::new(),
            next_toast: 0,
            mood: Mood::Focus,
        }
    }
}

fn toast(s: &mut Gallery, message: &str) {
    s.next_toast += 1;
    s.toasts.push((s.next_toast, message.to_owned()));
    if s.toasts.len() > 2 {
        s.toasts.remove(0);
    }
}

fn add_task(s: &mut Gallery, _: &mut Tx) {
    let title = s.task.text.trim().to_owned();
    if title.is_empty() {
        s.error = Some("Type a to-do first, then add it.".into());
        return;
    }
    s.tasks.push(title);
    s.task.clear();
    s.error = None;
    toast(s, "Added to Today · timer untouched");
}

fn heading(ui: &Ui, title: &str, note: &str) -> El {
    col()
        .gap(4.0)
        .child(section_label(ui, title))
        .child(text(note.to_owned()).font(ty::LEAD).color(ui.c.soft).wrap())
}

fn card(ui: &Ui, key: &str, children: Vec<El>) -> El {
    let mut c = col()
        .key(key.to_owned())
        .w_full()
        .padding(24.0)
        .gap(18.0)
        .radius(wt_ui::tokens::radius::PANEL)
        .fill(ui.c.surface.alpha(0.72))
        .border(1.5, ui.c.line);
    for ch in children {
        c = c.child(ch);
    }
    c
}

fn swatch(ui: &Ui, name: &str, hexv: u32) -> El {
    col()
        .gap(6.0)
        .w(112.0)
        .child(
            el().h(44.0)
                .w_full()
                .radius(12.0)
                .fill(rgb(hexv))
                .border(1.0, ui.c.line),
        )
        .child(text(name.to_owned()).font(ty::SMALL).color(ui.c.ink))
        .child(
            text(format!("#{hexv:06X}"))
                .font(ty::SMALL)
                .color(ui.c.soft),
        )
}

fn wrap_row(children: Vec<El>) -> El {
    let mut r = row().w_full().flex_wrap().gap(14.0).center_y();
    for ch in children {
        r = r.child(ch);
    }
    r
}

fn view(s: &Gallery, cx: &mut Cx<Gallery>) -> El {
    let ui = Ui::install(cx);
    let c = ui.c;
    let narrow = ui.breakpoint <= Breakpoint::Narrow;
    let mut layer = Vec::new();
    let clock = s.running.then_some("15:59");

    let bar = ViewSwitch::new("views", "View")
        .segment(Segment::new("today", "Today").hint("T"))
        .segment(Segment::new("scene", "Scene").clock(clock))
        .segment(Segment::new("history", "History"))
        .segment(Segment::new("water", "Water"))
        .selected(s.view)
        .build(&ui, cx, |s: &mut Gallery, i| s.view = i);

    let type_card = card(&ui, "type", vec![
        heading(&ui, "Type", "Bricolage Grotesque for headlines and rows, Fredoka for every clock and call to action, Figtree for UI text."),
        row().flex_wrap().center_y().gap(10.0)
            .child(text("You’re on").font(ty::SENTENCE).color(c.ink))
            .child(marker(&ui, "task", false))
            .child(text("with").font(ty::SENTENCE).color(c.ink))
            .child(marker(&ui, "15:59", true))
            .child(text("to go.").font(ty::SENTENCE).color(c.ink)),
        text("Two focus rounds left before lunch. Add anything that comes up; the timer keeps going.").font(ty::LEAD).color(c.soft).wrap(),
        text("Draft the quarterly letter").font(ty::ROW_TITLE).color(c.ink),
        row().gap(18.0).center_y().flex_wrap()
            .child(text("25:00").font(ty::CLOCK_SMALL).color(c.ink))
            .child(text("Figtree 14 · controls").font(ty::CONTROL).color(c.ink))
            .child(text("Figtree 13 · meta").font(ty::SMALL).color(c.soft))
            .child(text("faint caption").font(ty::SMALL).color(c.faint)),
    ]);

    let palette = card(
        &ui,
        "palette",
        vec![
            heading(
                &ui,
                "Palette",
                "Paper and ink for Today; marker yellow only for the current subject; one sky per mood on the Scene.",
            ),
            wrap_row(vec![
                swatch(&ui, "paper", hex::PAPER),
                swatch(&ui, "surface", hex::SURFACE),
                swatch(&ui, "line", hex::LINE),
                swatch(&ui, "line2", hex::LINE2),
                swatch(&ui, "ink", hex::INK),
                swatch(&ui, "soft", hex::SOFT),
                swatch(&ui, "faint", hex::FAINT),
                swatch(&ui, "marker", hex::MARKER),
                swatch(&ui, "marker tint", hex::MARKER_TINT),
                swatch(&ui, "pip", hex::PIP),
                swatch(&ui, "pill", hex::PILL),
                swatch(&ui, "pill dot", hex::PILL_DOT),
            ]),
            wrap_row(
                [Mood::Idle, Mood::Focus, Mood::Break]
                    .into_iter()
                    .map(|m| {
                        let sky = Sky::of(m);
                        col()
                            .w(160.0)
                            .h(96.0)
                            .radius(16.0)
                            .fill(sky.bottom)
                            .gradient(sky.top, sky.bottom)
                            .padding(12.0)
                            .justify_end()
                            .child(text(format!("{m:?}")).font(ty::CONTROL).color(sky.ink))
                    })
                    .collect(),
            ),
        ],
    );

    let tactile = card(
        &ui,
        "tactile",
        vec![
            heading(
                &ui,
                "Tactile buttons",
                "The dark pill with the yellow dot, at its three sizes. Each sinks into its lip while pressed.",
            ),
            wrap_row(vec![
                TactileButton::new(
                    "pill",
                    Tactile::Scene,
                    if s.running { "Pause" } else { "Start focus" },
                )
                .glyph(if s.running {
                    &icons::PAUSE
                } else {
                    &icons::PLAY
                })
                .hint("Space")
                .on_press(|s: &mut Gallery| s.running = !s.running)
                .build(&ui),
                TactileButton::new("go", Tactile::Go, "Scene")
                    .on_press(|s: &mut Gallery| s.view = 1)
                    .build(&ui),
                TactileButton::new(
                    "play",
                    Tactile::Play,
                    "Start focus on Reply to design review",
                )
                .on_press(|s: &mut Gallery| s.running = true)
                .build(&ui),
                TactileButton::new(
                    "play-off",
                    Tactile::Play,
                    "Start focus (a run is already going)",
                )
                .disabled(true)
                .build(&ui),
            ]),
        ],
    );

    let buttons = card(
        &ui,
        "buttons",
        vec![
            heading(
                &ui,
                "Buttons",
                "One solid action per group; quiet and ghost for the rest; danger only to confirm a loss.",
            ),
            wrap_row(vec![
                Button::new("solid", "Save changes")
                    .on_press(|s: &mut Gallery| toast(s, "Saved"))
                    .build(&ui),
                Button::new("quiet", "Not now").quiet().build(&ui),
                Button::new("ghost", "This week").ghost().build(&ui),
                Button::new("danger", "Delete history")
                    .danger()
                    .on_press(|s: &mut Gallery| s.dialog = true)
                    .build(&ui),
                Button::new("disabled", "Sync now")
                    .disabled(true)
                    .build(&ui),
                icon_button(
                    &ui,
                    "bell",
                    &icons::BELL,
                    "Notifications",
                    |s: &mut Gallery| toast(s, "Notifications are on"),
                ),
                icon_button(
                    &ui,
                    "mini",
                    &icons::MINI,
                    "Open mini timer",
                    |_: &mut Gallery| {},
                ),
                row()
                    .gap(6.0)
                    .center_y()
                    .child(kbd(&ui, "T"))
                    .child(text("Today").font(ty::SMALL).color(c.soft))
                    .child(kbd(&ui, "Esc"))
                    .child(text("Back").font(ty::SMALL).color(c.soft)),
            ]),
        ],
    );

    let titles = [
        "Morning pages",
        "Draft the quarterly letter",
        "Reply to design review",
    ];
    let mut rows = col().w_full();
    for (i, t) in titles.iter().enumerate() {
        let done = s.done[i];
        let active = i == 1 && s.running;
        let mut r = row()
            .key(format!("row-{i}"))
            .w_full()
            .gap(16.0)
            .padding(14.0)
            .center_y()
            .child(
                DoneCheckbox::new(format!("done-{i}"), format!("Done: {t}"), done)
                    .on_toggle(move |s: &mut Gallery| s.done[i] = !s.done[i])
                    .build(&ui),
            )
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(5.0)
                    .child(
                        text(t.to_string())
                            .font(ty::ROW_TITLE)
                            .color(if done { c.faint } else { c.ink })
                            .truncate(),
                    )
                    .child(
                        row()
                            .gap(10.0)
                            .center_y()
                            .child(pips(&ui, i as u32 + 1, 3))
                            .child(effort_chip(&ui, i as u32 + 1, 3)),
                    ),
            );
        r = if active {
            r.fill(c.marker_tint)
                .radius(18.0)
                .border(1.5, c.marker.alpha(0.6))
                .shadow(10.0, 24.0, rgb(0x785A14).alpha(0.12))
                .child(
                    text("15:59")
                        .font(ty::CLOCK_ROW)
                        .color(Sky::of(Mood::Focus).hill_a)
                        .hidden(narrow),
                )
                .child(TactileButton::new(format!("go-{i}"), Tactile::Go, "Scene").build(&ui))
        } else {
            r.child(
                TactileButton::new(
                    format!("play-{i}"),
                    Tactile::Play,
                    format!("Start focus on {t}"),
                )
                .build(&ui),
            )
        };
        rows = rows.child(r).child(el().h(1.0).w_full().fill(c.line));
    }
    let toggles = card(
        &ui,
        "toggles",
        vec![
            heading(
                &ui,
                "Toggles and rows",
                "The done box, setting switches and the active row's marker tint.",
            ),
            rows,
            col()
                .w_full()
                .max_w(420.0)
                .gap(2.0)
                .child(
                    Switch::new("notify", "Desktop notifications", s.notify)
                        .on_toggle(|s: &mut Gallery| s.notify = !s.notify)
                        .build(&ui),
                )
                .child(
                    Switch::new("water", "Water reminders", s.water)
                        .on_toggle(|s: &mut Gallery| s.water = !s.water)
                        .build(&ui),
                )
                .child(
                    Switch::new("sync", "Sync across devices", false)
                        .disabled(true)
                        .build(&ui),
                ),
        ],
    );

    let effort = PickList::new("effort", "Effort", |s: &mut Gallery| &mut s.effort_menu)
        .choice(Choice::new("1", "1 🍅 · 25 min"))
        .choice(Choice::new("2", "2 🍅 · 50 min"))
        .choice(Choice::new("3", "3 🍅 · 75 min"))
        .choice(Choice::new("4", "4 🍅 · 100 min"))
        .current(Some(s.effort.clone()))
        .build(&ui, &s.effort_menu, &mut layer, |s: &mut Gallery, id, _| {
            s.effort = id.to_owned()
        });
    let field = TextField::new("quick-add", "Add a to-do", |s: &mut Gallery| &mut s.task)
        .placeholder("Add a to-do…")
        .on_submit(add_task)
        .trailing(effort)
        .trailing(add_button(
            &ui,
            "add",
            !s.task.text.trim().is_empty(),
            add_task,
        ))
        .error(s.error.clone())
        .build(&ui, &s.task);
    let mut added = row().flex_wrap().gap(8.0);
    for t in &s.tasks {
        added = added.child(chip(&ui, t, Some(ChipDot::Focus)));
    }
    added = added
        .child(chip(&ui, "Break", Some(ChipDot::Break)))
        .child(chip(
            &ui,
            "A category name long enough to be cut short at the chip's edge",
            None,
        ));
    let forms = card(
        &ui,
        "forms",
        vec![
            heading(
                &ui,
                "Forms",
                "The quick-add slip with its effort select; Return adds; a blank add explains itself.",
            ),
            field,
            added,
        ],
    );

    let sky = Sky::of(s.mood);
    let scene_bar = ViewSwitch::new("views-sky", "View on Scene")
        .segment(Segment::new("today", "Today"))
        .segment(Segment::new("scene", "Scene").clock(clock))
        .selected(1)
        .on_sky(sky.ink)
        .build(&ui, cx, |_: &mut Gallery, _| {});
    let mut moods = row().gap(8.0);
    for (i, m) in [Mood::Idle, Mood::Focus, Mood::Break]
        .into_iter()
        .enumerate()
    {
        moods = moods.child(
            Button::new(format!("mood-{i}"), format!("{m:?}"))
                .ghost()
                .on_press(move |s: &mut Gallery| s.mood = m)
                .build(&ui),
        );
    }
    let scene = col()
        .key("scene")
        .w_full()
        .h(360.0)
        .radius(22.0)
        .clip_rounded(22.0)
        .fill(sky.bottom)
        .gradient(sky.top, sky.bottom)
        .motion(wt_ui::tokens::motion::SURFACE)
        .padding(20.0)
        .gap(16.0)
        .items_center()
        .child(scene_bar)
        .child(
            text(if s.mood == Mood::Focus {
                "FOCUS · Draft the quarterly letter"
            } else {
                "Ready when you are"
            })
            .font(ty::SECTION)
            .color(sky.ink),
        )
        .child(text("15:59").font(ty::scene_timer(400.0)).color(sky.ink))
        .child(
            TactileButton::new(
                "scene-pill",
                Tactile::Scene,
                if s.running { "Pause" } else { "Resume" },
            )
            .glyph(if s.running {
                &icons::PAUSE
            } else {
                &icons::PLAY
            })
            .hint("Space")
            .on_press(|s: &mut Gallery| s.running = !s.running)
            .build(&ui),
        );
    let scene_card = card(
        &ui,
        "scene-card",
        vec![
            heading(
                &ui,
                "Scene",
                "Only the Scene paints a sky; the view switch turns translucent on it.",
            ),
            moods,
            scene,
        ],
    );

    let overlays = card(
        &ui,
        "overlays",
        vec![
            heading(
                &ui,
                "Overlays",
                "Confirm dialogs start on Cancel and close on Escape; toasts announce politely.",
            ),
            wrap_row(vec![
                Button::new("open-dialog", "Discard this focus")
                    .danger()
                    .on_press(|s: &mut Gallery| s.dialog = true)
                    .build(&ui),
                Button::new("toast", "Show a toast")
                    .quiet()
                    .on_press(|s: &mut Gallery| toast(s, "Added to Today · timer untouched"))
                    .build(&ui),
            ]),
        ],
    );

    ConfirmDialog::new(
        "discard",
        "Discard this focus?",
        "The 9 minutes you’ve done so far won’t count toward today.",
        "Discard",
    )
    .destructive()
    .cancel_label("Keep it")
    .return_focus_to("open-dialog")
    .build(
        &ui,
        s.dialog,
        &mut layer,
        |s: &mut Gallery| s.dialog = false,
        |s: &mut Gallery| {
            s.dialog = false;
            s.running = false;
            toast(s, "Focus discarded");
        },
    );

    let keys: Vec<String> = s.toasts.iter().map(|(id, _)| id.to_string()).collect();
    let items: Vec<Toast<'_>> = s
        .toasts
        .iter()
        .zip(&keys)
        .map(|((_, m), k)| Toast {
            key: k,
            message: m,
            action: Some("Undo"),
        })
        .collect();
    layer.push(toasts(
        &ui,
        &items,
        if narrow { 24.0 } else { 48.0 },
        |s: &mut Gallery, key: &str, _| {
            s.toasts.retain(|(id, _)| id.to_string() != key);
        },
    ));

    let header = row()
        .w_full()
        .gap(14.0)
        .center_y()
        .flex_wrap()
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(el().size(12.0, 12.0).radius(6.0).fill(c.pip))
                .child(
                    text("Work Time · Scene & Ledger")
                        .font(ty::BRAND)
                        .color(c.ink),
                ),
        )
        .child(el().grow(1.0))
        .child(bar);

    let page = col()
        .key("page")
        .w_full()
        .max_w(920.0)
        .self_center()
        .px(if narrow { 16.0 } else { 40.0 })
        .pt(28.0)
        .pb(80.0)
        .gap(22.0)
        .child(header)
        .child(type_card)
        .child(tactile)
        .child(buttons)
        .child(toggles)
        .child(forms)
        .child(scene_card)
        .child(palette)
        .child(overlays);
    let base = col().key("root").w_full().h_full().fill(c.paper).child(
        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(page),
    );
    with_layer(base, layer)
}

fn main() {
    rune::run(AppSpec::<Gallery> {
        scenes: &[
            ("ledger", |_| {}),
            ("select-open", |s| {
                s.effort_menu = SelectState::with_open(true)
            }),
            ("dialog", |s| s.dialog = true),
            ("error", |s| {
                s.error = Some("Type a to-do first, then add it.".into())
            }),
            ("toast", |s| {
                s.toasts
                    .push((1, "Added to Today · timer untouched".into()));
            }),
            ("idle", |s| {
                s.running = false;
                s.mood = Mood::Idle;
            }),
        ],
        fonts: wt_ui::typography::FONTS,
        families: wt_ui::typography::FAMILIES,
        min_size: Some((360.0, 480.0)),
        ..AppSpec::new(
            "Scene & Ledger gallery",
            (1280.0, 900.0),
            Gallery::default,
            view,
        )
    });
}
