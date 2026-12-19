//! The History page: heading, week controls, the Mon–Sun strip and the picked day's panel.
//! A 980pt ledger column on ruled paper.

use rune::{Beat, Easing, El, Family, ScrollSpec, Sequence, TextStyle, Transition, Tx};
use rune::{col, el, row, text};
use rune_headless::{self as hl, Acts, TabItem, Tabs};
use work_time_core::model::{CategoryTotal, DayHistory, HistoryEntry, HistoryWeek};
use wt_ui::tokens::{motion, radius, rgb, rgba, shadow};
use wt_ui::typography as ty;
use wt_ui::{ChipDot, Ui, chip, clock};

use super::copy::*;
use super::{Host, edit, pick_day, selected};

/// The break green of bars and dots (`--break-a`).
const BREAK_A: u32 = 0x3FAE9B;
/// A category bar's empty track.
const BAR_TRACK: u32 = 0xEFE8DA;

pub(super) const PREV: &str = "history/prev-week";
pub(super) const NEXT: &str = "history/next-week";
pub(super) const TODAY: &str = "history/today";
pub(super) const LOADING: &str = "history/loading";

pub(super) fn day_key(day: &str) -> String {
    format!("history/day/{day}")
}

pub(super) fn edit_key(id: &str) -> String {
    format!("history/entry/{id}/edit")
}

fn ui_text(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).family(Family::Named(ty::UI_FAMILY))
}

fn headline(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).family(Family::Named(ty::HEADLINE_FAMILY))
}

fn numeral(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).family(Family::Named(ty::CLOCK_FAMILY))
}

/// Upper-case small label (`dt`, captions): 11.5pt, 750, 0.08em.
fn caps(ui: &Ui, words: &str, color: rune::Color) -> El {
    let _ = ui;
    text(words.to_uppercase())
        .font(ui_text(11.5, 750.0).tracking(0.08 * 11.5))
        .color(color)
        .a11y_hidden()
}

/// A raised paper card (`.hist-card`): surface, a 1.5pt line ring and the paper lip.
fn card(ui: &Ui) -> El {
    col()
        .min_w(0.0)
        .radius(18.0)
        .fill(ui.c.surface)
        .border(1.5, ui.c.line)
        .box_shadow(shadow::lip(0.08))
}

pub(super) fn page<S: Host>(s: &S, ui: &Ui) -> El {
    let narrow = ui.width <= 620.0;
    let day = selected(s);
    let page = col()
        .key("history/page")
        .w_full()
        .max_w(980.0)
        .px(if narrow { 16.0 } else { 40.0 })
        .pt((ui.height * 0.05).clamp(24.0, 64.0))
        .pb(40.0)
        .child(
            row().w_full().center_y().justify_between().child(text("History")
                .key("history/title")
                .role("heading")
                .font(headline(36.0, 700.0).lh(36.0 * 1.14).tracking(-0.028 * 36.0))
                .color(ui.c.ink)
                .pb(10.0))
                .child(wt_ui::Button::new("history/activity","Weekly activity")
                    .quiet().compact().on_press(S::open_activity).build(ui)),
        )
        .child(
            text("Finished focus and breaks only · minutes count on the day they ran · a Pomodoro only at 25:00")
                .key("history/sub")
                .font(ui_text(14.5, 400.0).lh(14.5 * 1.4))
                .color(ui.c.soft)
                .wrap()
                .pb(20.0),
        )
        .child(week_nav::<S>(s, ui, &day, narrow))
        .child(strip::<S>(s, ui, &day, narrow));
    col()
        .key("history")
        .role("region")
        .label("History")
        .w_full()
        .h_full()
        .fill(ui.c.paper)
        .child(wt_ui::display::ruled_paper(ui, ui.height).absolute(0.0, 0.0))
        .child(
            col()
                .key("history/scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(row().w_full().justify_center().child(page)),
        )
}

/// A week control (`.wk-nav .ib` / `.ghost-btn`): pressable, named, and dimmed while disabled.
fn nav_button<S: Host>(
    ui: &Ui,
    key: &str,
    face: El,
    name: &str,
    disabled: bool,
    on_press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let mut acts = Acts::default();
    acts.press_tx(on_press);
    let face = face
        .key(key.to_owned())
        .hover_fill(ui.c.paper)
        .press_scale(0.96)
        .press_motion(motion::PRESS, motion::PRESS)
        .opacity(if disabled { 0.4 } else { 1.0 });
    hl::Button::new(face)
        .label(name.to_owned())
        .disabled(disabled)
        .with_acts(acts)
        .build()
}

fn week_nav<S: Host>(s: &S, ui: &Ui, day: &str, narrow: bool) -> El {
    let today = local_day(s.now_ms());
    let this_week = week_start_of(&today);
    let week = week_start_of(day);
    let side = ui.target(44.0);
    let arrow = |glyph: &str| {
        row()
            .size(side, side)
            .radius(side / 2.0)
            .fill(ui.c.surface)
            .border(1.5, ui.c.line2)
            .box_shadow(shadow::lip(0.12))
            .center()
            .child(
                text(glyph.to_owned())
                    .font(ui_text(20.0, 700.0))
                    .color(ui.c.ink)
                    .pb(2.0)
                    .a11y_hidden(),
            )
    };
    let prev_week = shift_day(&week, -7);
    let next_week = shift_day(&week, 7);
    let today_for_press = today.clone();
    row()
        .key("history/week")
        .role("navigation")
        .label("Week")
        .w_full()
        .gap(if narrow { 6.0 } else { 10.0 })
        .center_y()
        .pb(12.0)
        .child(nav_button::<S>(
            ui,
            PREV,
            arrow("‹"),
            "Previous week",
            false,
            move |s, tx| pick_day(s, prev_week.clone(), tx),
        ))
        .child(
            row()
                .key("history/week-range")
                .w(if narrow { 118.0 } else { 150.0 })
                .shrink()
                .min_w(0.0)
                .justify_center()
                .child(
                    text(week_range(&week))
                        .font(ui_text(15.0, 700.0))
                        .color(ui.c.ink)
                        .wrap(),
                ),
        )
        .child(nav_button::<S>(
            ui,
            NEXT,
            arrow("›"),
            "Next week",
            week >= this_week,
            move |s, tx| pick_day(s, next_week.clone(), tx),
        ))
        .child(el().grow(1.0))
        .child(nav_button::<S>(
            ui,
            TODAY,
            row()
                .h(side)
                .px(if narrow { 10.0 } else { 14.0 })
                .radius(radius::ROUND)
                .border(1.5, ui.c.line2)
                .center()
                .child(
                    text("Today")
                        .font(ty::BUTTON_SMALL)
                        .color(ui.c.ink)
                        .a11y_hidden(),
                ),
            "Today",
            day == today,
            move |s, tx| pick_day(s, today_for_press.clone(), tx),
        ))
}

/// The Mon–Sun strip: one Tab stop, arrows, Home and End pick a day.
fn strip<S: Host>(s: &S, ui: &Ui, day: &str, narrow: bool) -> El {
    let today = local_day(s.now_ms());
    let week_start = week_start_of(day);
    let h = s.history();
    let profile = &s.snapshot().profile;
    let week = h.week(profile).filter(|w| w.week_start == week_start);
    let days: Vec<String> = (0..7).map(|i| shift_day(&week_start, i)).collect();
    let selected_index = days.iter().position(|d| d == day).unwrap_or(0);
    let mut tabs = Tabs::new("history/strip")
        .label("Days of the week")
        .wrap(false)
        .selected(selected_index)
        .tablist(
            row()
                .key("history/days")
                .w_full()
                .gap(if narrow { 6.0 } else { 8.0 }),
        );
    for (i, d) in days.iter().enumerate() {
        let focus = week.and_then(|w| w.days.get(i)).map(|x| x.focus_ms);
        let p = day_parts(d);
        let on = i == selected_index;
        let is_today = *d == today;
        let mut date = col().items_center().child(
            clock(&p.date.to_string(), numeral(24.0, 600.0).lh(26.4), ui.c.ink).a11y_hidden(),
        );
        if is_today {
            date = date.child(
                el().size(5.0, 5.0)
                    .mt(2.0)
                    .radius(2.5)
                    .fill(ui.c.pip)
                    .a11y_hidden(),
            );
        } else {
            date = date.pb(7.0);
        }
        let mut face = col()
            .key(day_key(d))
            .grow(1.0)
            .min_w(0.0)
            .pt(10.0)
            .pb(9.0)
            .px(if narrow { 2.0 } else { 4.0 })
            .gap(2.0)
            .items_center()
            .radius(14.0)
            .fill(if on { ui.c.marker_tint } else { ui.c.surface })
            .border(1.5, if on { rgba(0xFFC83D, 0.9) } else { ui.c.line })
            .box_shadow(shadow::lip(if on { 0.12 } else { 0.08 }))
            .motion(motion::POP)
            .child(
                text(p.short.clone())
                    .font(ui_text(11.5, 750.0).tracking(0.08 * 11.5))
                    .color(if on { ui.c.ink } else { ui.c.soft })
                    .a11y_hidden(),
            )
            .child(date)
            .child(
                text(strip_total(focus))
                    .key(format!("history/day/{d}/total"))
                    .font(ui_text(12.5, 650.0).lh(if narrow { 15.0 } else { 16.0 }))
                    .color(if on { ui.c.ink } else { ui.c.soft })
                    .a11y_hidden(),
            );
        if !on {
            face = face.hover_fill(ui.c.surface.mix(ui.c.line, 0.15));
        }
        let mut item = TabItem::new(d.clone(), strip_label(d, focus, &today)).trigger(face);
        if on {
            item = item.panel(panel(s, ui, d));
        }
        tabs = tabs.tab(item);
    }
    let tabs = tabs.on_select_tx(|s: &mut S, _: usize, id: &str, tx: &mut Tx| {
        pick_day(s, id.to_owned(), tx);
    });
    let (list, panel) = tabs.build_parts();
    let mut out = col().w_full().child(
        col()
            .w_full()
            .pb(18.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], ui.c.line)
            .child(list),
    );
    if let Some(p) = panel {
        out = out.child(p.w_full());
    }
    out
}

/// The picked day: its heading, then its data, the error that stopped it, or the loading slot.
fn panel<S: Host>(s: &S, ui: &Ui, day: &str) -> El {
    let h = s.history();
    let profile = &s.snapshot().profile;
    let today = local_day(s.now_ms());
    let mut out = col().key("history/panel").w_full().child(
        text(long_day(day))
            .key("history/date")
            .role("heading")
            .font(headline(19.0, 700.0).tracking(-0.01 * 19.0))
            .color(ui.c.ink)
            .pt(22.0)
            .pb(12.0),
    );
    if let Some(error) = &h.error {
        out = out.child(
            text(format!("Couldn’t load this day. {error}"))
                .key("history/error")
                .role("alert")
                .font(ui_text(14.0, 600.0))
                .color(ui.c.error)
                .wrap()
                .pb(12.0),
        );
    }
    if let Some(week) = h.showing(profile, day) {
        out = out.child(shown::<S>(ui, week, day == today));
    } else if h.error.is_none() {
        out = out.child(loading(ui, h.is_slow()));
    }
    out
}

fn shown<S: Host>(ui: &Ui, week: &HistoryWeek, is_today: bool) -> El {
    let d = &week.selected;
    let wide = ui.width > 900.0;
    let totals = totals(ui, d);
    let timeline = timeline::<S>(ui, d);
    let grid = if wide {
        row()
            .key("history/grid")
            .w_full()
            .gap(18.0)
            .items_start()
            .child(totals.w(340.0).shrink())
            .child(timeline.grow(1.0))
    } else {
        col()
            .key("history/grid")
            .w_full()
            .gap(18.0)
            .child(totals.w_full())
            .child(timeline.w_full())
    };
    col()
        .w_full()
        .child(sentence_line(ui, d, is_today))
        .child(summary(ui, d))
        .child(grid)
}

/// "You focused 25min today." with the amount marked, or "Nothing counted today yet.".
fn sentence_line(ui: &Ui, d: &DayHistory, is_today: bool) -> El {
    let style = headline(22.0, 700.0)
        .lh(22.0 * 1.14)
        .tracking(-0.028 * 22.0);
    let words = sentence(d, is_today);
    let (label, line) = match &words {
        Sentence::Nothing(w) => (
            w.clone(),
            row().child(text(w.clone()).font(style).color(ui.c.soft).wrap()),
        ),
        Sentence::Focused { amount, when } => (
            format!("You focused {amount} {when}"),
            row()
                .flex_wrap()
                .items_baseline()
                .gap(6.0)
                .child(text("You focused").font(style).color(ui.c.soft))
                .child(
                    row()
                        .key("history/sentence-mark")
                        .px(22.0 * 0.2)
                        .corners([0.32 * 22.0, 0.5 * 22.0, 0.4 * 22.0, 0.55 * 22.0])
                        .fill(ui.c.marker)
                        .child(text(amount.clone()).font(style).color(ui.c.ink)),
                )
                .child(text(when.clone()).font(style).color(ui.c.soft)),
        ),
    };
    col()
        .key("history/sentence")
        .role("heading")
        .label(label)
        .w_full()
        .pb(18.0)
        .child(line.a11y_hidden())
}

/// The day's combined work and hydration counts.
fn summary(ui: &Ui, d: &DayHistory) -> El {
    let stacked = ui.width <= 560.0;
    let items = [
        ("pomodoros", "Pomodoros", d.pomodoros),
        ("tasks", "Tasks completed", d.tasks_completed),
        ("water", "Drinks logged", d.drinks_logged),
    ];
    let mut list = if stacked {
        col().w_full()
    } else {
        row().w_full()
    };
    for (i, (metric, name, value)) in items.iter().enumerate() {
        let value_el = clock(
            &value.to_string(),
            numeral(if stacked { 24.0 } else { 30.0 }, 600.0),
            ui.c.ink,
        )
        .a11y_hidden();
        let item = if stacked {
            let mut r = row()
                .w_full()
                .py(9.0)
                .gap(12.0)
                .items_baseline()
                .justify_between()
                .child(caps(ui, name, ui.c.soft))
                .child(value_el);
            if i > 0 {
                r = r.border_sides([1.0, 0.0, 0.0, 0.0], ui.c.line);
            }
            r
        } else {
            let mut c = col()
                .grow(1.0)
                .min_w(0.0)
                .pl(if i == 0 { 0.0 } else { 18.0 })
                .pr(18.0)
                .gap(3.0)
                .child(caps(ui, name, ui.c.soft))
                .child(value_el);
            if i > 0 {
                c = c.border_sides([0.0, 0.0, 0.0, 1.0], ui.c.line);
            }
            c
        };
        list = list.child(
            item.key(format!("history/summary/{metric}"))
                .role("group")
                .label(format!("{name}: {value}")),
        );
    }
    card(ui)
        .key("history/summary")
        .role("group")
        .label("Daily summary")
        .w_full()
        .mb(if stacked { 14.0 } else { 18.0 })
        .pt(if stacked { 14.0 } else { 16.0 })
        .px(if stacked { 14.0 } else { 20.0 })
        .pb(if stacked { 9.0 } else { 15.0 })
        .child(
            text("DAILY SUMMARY")
                .font(ui_text(if stacked { 11.0 } else { 11.5 }, 750.0).tracking(0.08 * 11.5))
                .color(ui.c.soft)
                .pb(if stacked { 5.0 } else { 11.0 })
                .a11y_hidden(),
        )
        .child(list)
}

fn total(ui: &Ui, key: &str, name: &str, value: String) -> El {
    col()
        .key(format!("history/total/{key}"))
        .role("group")
        .label(format!("{name}: {value}"))
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(caps(ui, name, ui.c.faint))
        .child(clock(&value, numeral(26.0, 600.0), ui.c.ink).a11y_hidden())
}

/// Total focus, break, Pomodoros and partial time, then each category's share of the day.
fn totals(ui: &Ui, d: &DayHistory) -> El {
    let all = d.focus_ms + d.break_ms;
    let mut cats = col()
        .key("history/categories")
        .role("table")
        .label("By category")
        .w_full()
        .child(
            text("BY CATEGORY")
                .font(ui_text(11.5, 750.0).tracking(0.08 * 11.5))
                .color(ui.c.faint)
                .pb(6.0)
                .a11y_hidden(),
        )
        .child(
            row()
                .w_full()
                .pb(6.0)
                .child(head(ui, "Category").w_frac(0.55))
                .child(head(ui, "Share").grow(1.0).justify_end())
                .child(head(ui, "Time").grow(1.0).justify_end())
                .a11y_hidden(),
        );
    for c in &d.categories {
        cats = cats.child(category_row(ui, c, all));
    }
    card(ui)
        .key("history/totals")
        .role("group")
        .label("Totals")
        .padding(18.0)
        .child(
            col()
                .w_full()
                .gap(14.0)
                .pb(18.0)
                .child(
                    row()
                        .w_full()
                        .gap(12.0)
                        .child(total(ui, "focus", "Total focus", duration(d.focus_ms)))
                        .child(total(ui, "break", "Total break", duration(d.break_ms))),
                )
                .child(
                    row()
                        .w_full()
                        .gap(12.0)
                        .child(total(ui, "pomodoros", "Pomodoros", d.pomodoros.to_string()))
                        .child(total(ui, "partial", "Partial", duration(d.partial_ms))),
                ),
        )
        .child(cats)
}

fn head(ui: &Ui, words: &str) -> El {
    row().child(
        text(words.to_owned())
            .font(ui_text(12.0, 650.0))
            .color(ui.c.faint),
    )
}

fn category_row(ui: &Ui, c: &CategoryTotal, all: i64) -> El {
    let frac = if all > 0 {
        (c.ms as f32 / all as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let bar_color = if c.kind == "break" {
        rgb(BREAK_A)
    } else {
        ui.c.pip
    };
    let share_words = share(c.ms, all);
    let time = duration(c.ms);
    row()
        .key(format!("history/category/{}/{}", c.kind, c.name))
        .role("row")
        .label(format!("{}: {share_words}, {time}", c.name))
        .w_full()
        .pt(10.0)
        .pb(8.0)
        .items_start()
        .border_sides([1.0, 0.0, 0.0, 0.0], ui.c.line)
        .child(
            col()
                .w_frac(0.55)
                .min_w(0.0)
                .pr(12.0)
                .child(
                    text(c.name.clone())
                        .font(ui_text(14.0, 700.0))
                        .color(ui.c.ink)
                        .truncate()
                        .help_when_truncated(c.name.clone())
                        .a11y_hidden(),
                )
                .child(
                    el().w_full()
                        .h(5.0)
                        .mt(6.0)
                        .radius(3.0)
                        .fill(rgb(BAR_TRACK))
                        .clip_rounded(3.0)
                        .a11y_hidden()
                        .child(el().w_frac(frac).h(5.0).fill(bar_color)),
                ),
        )
        .child(
            row().grow(1.0).justify_end().child(
                text(share_words)
                    .font(ui_text(14.0, 650.0))
                    .color(ui.c.soft)
                    .a11y_hidden(),
            ),
        )
        .child(
            row().grow(1.0).justify_end().child(
                text(time)
                    .font(ui_text(14.0, 650.0))
                    .color(ui.c.ink)
                    .a11y_hidden(),
            ),
        )
}

fn timeline<S: Host>(ui: &Ui, d: &DayHistory) -> El {
    let mut c = card(ui)
        .key("history/timeline")
        .role("group")
        .label("Timeline")
        .padding(18.0);
    if d.entries.is_empty() {
        return c.child(
            text("No finished focus or breaks on this day.")
                .key("history/timeline-empty")
                .font(ui_text(15.0, 500.0))
                .color(ui.c.soft)
                .py(4.0),
        );
    }
    let mut list = col()
        .key("history/entries")
        .role("list")
        .label("Timeline")
        .w_full();
    let n = d.entries.len();
    for (i, x) in d.entries.iter().enumerate() {
        list = list.child(entry::<S>(ui, x, i + 1 == n));
    }
    c = c.child(list);
    c
}

/// The bar beside an entry: solid focus red, dashed red for a partial focus, green for a break.
fn entry_bar(ui: &Ui, x: &HistoryEntry) -> El {
    let partial = x.outcome == Some("partial");
    let color = if x.kind == "break" {
        rgb(BREAK_A)
    } else {
        ui.c.pip
    };
    let mut bar = col()
        .w(6.0)
        .self_stretch()
        .radius(3.0)
        .clip_rounded(3.0)
        .a11y_hidden();
    if partial {
        bar = bar.gap(3.0);
        for _ in 0..12 {
            bar = bar.child(el().w_full().h(5.0).fill(color));
        }
    } else {
        bar = bar.fill(color);
    }
    bar
}

fn entry<S: Host>(ui: &Ui, x: &HistoryEntry, last: bool) -> El {
    let title = entry_title(x);
    let mut side = col()
        .items_end()
        .gap(3.0)
        .child(
            chip(
                ui,
                &x.category,
                Some(if x.kind == "break" {
                    ChipDot::Break
                } else {
                    ChipDot::Focus
                }),
            )
            .a11y_hidden(),
        )
        .child(clock(&duration(x.counted_ms), numeral(16.0, 600.0), ui.c.ink).a11y_hidden())
        .child(
            text(entry_meta(x))
                .font(ui_text(12.0, 600.0))
                .color(ui.c.faint)
                .a11y_hidden(),
        );
    if x.kind == "focus" {
        side = side.child(edit_button::<S>(ui, x, &title));
    }
    let mut r = row()
        .key(format!("history/entry/{}/{}", x.kind, x.id))
        .role("listitem")
        .label(entry_label(x))
        .w_full()
        .py(12.0)
        .px(2.0)
        .gap(14.0)
        .center_y()
        .child(entry_bar(ui, x))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(
                    text(title.clone())
                        .font(headline(16.0, 650.0))
                        .color(ui.c.ink)
                        .truncate()
                        .help_when_truncated(title.clone())
                        .a11y_hidden(),
                )
                .child(
                    row()
                        .pt(2.0)
                        .child(clock(
                            &span(x.start_ms, x.end_ms),
                            numeral(15.0, 500.0),
                            ui.c.soft,
                        ))
                        .a11y_hidden(),
                ),
        )
        .child(side);
    if !last {
        r = r.border_sides([0.0, 0.0, 1.0, 0.0], ui.c.line);
    }
    r
}

/// The entry's Edit (`.ghost-btn.tl-edit`, 30pt tall), named for what it edits.
fn edit_button<S: Host>(ui: &Ui, x: &HistoryEntry, title: &str) -> El {
    let face = row()
        .key(edit_key(&x.id))
        .h(ui.target(30.0))
        .px(12.0)
        .mt(4.0)
        .radius(radius::ROUND)
        .border(1.5, ui.c.line2)
        .hover_fill(ui.c.ink.alpha(0.04))
        .press_fill(ui.c.ink.alpha(0.08))
        .center()
        .child(
            text("Edit")
                .font(ui_text(13.0, 700.0))
                .color(ui.c.ink)
                .a11y_hidden(),
        );
    edit::opener::<S>(face, &x.id, title)
}

// ---------------------------------------------------------------- loading art

/// Ledger rows inking in while a slow day loads. The slot keeps its height at once; the art and
/// its announcement wait until the load is slow.
fn loading(ui: &Ui, slow: bool) -> El {
    let mut slot = col()
        .key(LOADING)
        .role("status")
        .w_full()
        .min_h(88.0)
        .pt(12.0);
    if slow {
        slot = slot.label("Loading this day…").child(loading_art(ui));
    }
    slot
}

const LOOP_S: f64 = 1.6;

/// One ink stroke writing in from the left, holding, then fading.
const fn write(width: f32) -> [Beat; 4] {
    [
        Beat::new(0.0).translate(-width, 0.0),
        Beat::new(LOOP_S * 0.35)
            .translate(0.0, 0.0)
            .easing(Easing::cubic(0.65, 0.0, 0.35, 1.0)),
        Beat::new(LOOP_S * 0.78)
            .translate(0.0, 0.0)
            .easing(Easing::EASE),
        Beat::new(LOOP_S)
            .translate(0.0, 0.0)
            .opacity(0.0)
            .easing(Easing::EASE_OUT),
    ]
}

static MARK: [Beat; 4] = write(62.0);
static INK: [[Beat; 4]; 3] = [write(56.0), write(42.0), write(64.0)];

/// A clipped stroke at `[x, y, w, h]`, writing in on `beats` after `delay` seconds.
fn stroke(
    ui: &Ui,
    [x, y, w, h]: [f32; 4],
    color: rune::Color,
    beats: &'static [Beat],
    delay: f64,
) -> El {
    let mut ink = el().size(w, h).radius(h / 2.0).fill(color);
    if !ui.reduced_motion {
        ink = ink.sequence(Sequence::new(beats).repeating().delay(delay));
    }
    el().absolute(x, y)
        .size(w, h)
        .clip_rounded(h / 2.0)
        .child(ink)
}

fn loading_art(ui: &Ui) -> El {
    let c = &ui.c;
    let mut art = el()
        .key("history/loading-art")
        .size(96.0, 56.0)
        .a11y_hidden()
        .transition(Transition::opacity())
        .transition_motion(motion::SURFACE, motion::SURFACE)
        .child(stroke(
            ui,
            [16.0, 4.0, 62.0, 12.0],
            c.marker_tint,
            &MARK,
            0.0,
        ));
    let ends = [74.0, 60.0, 82.0];
    for (i, y) in [10.0_f32, 28.0, 46.0].into_iter().enumerate() {
        art = art
            .child(
                el().absolute(2.5, y - 3.5)
                    .size(7.0, 7.0)
                    .radius(3.5)
                    .border(1.5, c.line2),
            )
            .child(el().absolute(16.0, y + 5.5).size(78.0, 1.0).fill(c.line))
            .child(stroke(
                ui,
                [18.0, y - 1.5, ends[i] - 18.0, 3.0],
                c.faint,
                &INK[i],
                0.12 * i as f64,
            ));
    }
    art
}
