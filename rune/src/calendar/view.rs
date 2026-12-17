//! The strip and panel from main's `src/views/Calendar.tsx` (`UpNext`, `CalendarPanel`)
//! and Scene's meeting line, drawn with the Scene & Ledger tokens from `src/styles.css`
//! (`.upnext`, `.mtg`, `.panel`, `.meeting`).

use rune::{Color, El, Family, Span, TextStyle, col, el, rich, row, text};
use rune_headless::{self as hl, Acts, Placement, Popover};
use wt_ui::tokens::{radius, rgb, rgba};
use wt_ui::typography as ty;
use wt_ui::{Button, Ui};

use super::copy::{self, SHOWN, Tag};
use super::filter::Meeting;
use super::service::CalendarView;
use super::{
    CANCEL_KEY, CONNECT_KEY, Host, cancel, close_panel, connect, disconnect, toggle_panel,
};

const PANEL_KEY: &str = "calendar/panel";
const DOT: u32 = 0xA39780;
const STALE: u32 = 0x8A2A17;
const TAG_NOW_FILL: u32 = 0xE3F6EF;
const TAG_NOW_INK: u32 = 0x0F2A26;
const WARN_FILL: u32 = 0xFDE6DF;
const TRIGGER_HOVER: u32 = 0xE9E1CF;

fn font(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).family(Family::Named(ty::UI_FAMILY))
}

/// Google's event colour ("#7986cb"), or the strip's neutral dot.
fn dot_color(m: &Meeting) -> Color {
    m.color
        .as_deref()
        .and_then(|c| c.strip_prefix('#'))
        .filter(|h| h.len() == 6)
        .and_then(|h| u32::from_str_radix(h, 16).ok())
        .map(rgb)
        .unwrap_or(rgb(DOT))
}

fn dot(m: &Meeting, size: f32) -> El {
    el().w(size)
        .h(size)
        .radius(3.0)
        .fill(dot_color(m))
        .a11y_hidden()
}

fn meeting_row(ui: &Ui, m: &Meeting, now: i64) -> El {
    let line = copy::meeting_line(m);
    let mut r = row()
        .key(format!("calendar/mtg/{}-{}", m.id, m.start_ms))
        .role("listitem")
        .label(line.clone())
        .w_full()
        .min_h(30.0)
        .gap(10.0)
        .center_y()
        .child(dot(m, 9.0))
        .child(
            text(line.clone())
                .font(font(15.0, 600.0))
                .color(ui.c.ink)
                .truncate()
                .help_when_truncated(line)
                .shrink(),
        );
    if let Some(tag) = copy::meeting_tag(m, now) {
        let (fill, ink) = match tag {
            Tag::Now => (Some(rgb(TAG_NOW_FILL)), rgb(TAG_NOW_INK)),
            Tag::Tomorrow => (None, ui.c.soft),
        };
        let mut pill = row()
            .key(format!("calendar/mtg/{}-{}/tag", m.id, m.start_ms))
            .px(8.0)
            .py(1.0)
            .radius(radius::ROUND)
            .child(text(tag.text()).font(font(11.5, 700.0)).color(ink));
        pill = match fill {
            Some(f) => pill.fill(f),
            None => pill.border(1.5, ui.c.line2),
        };
        r = r.child(pill);
    }
    r
}

fn note(ui: &Ui, key: &str, words: impl Into<String>) -> El {
    text(words.into())
        .key(key.to_owned())
        .font(font(14.0, 500.0).lh(14.0 * 1.45))
        .color(ui.c.ink)
        .wrap_anywhere()
        .w_full()
}

fn boxed_message(ui: &Ui, key: &str, words: &str, warn: bool) -> El {
    el().key(key.to_owned())
        .w_full()
        .py(9.0)
        .px(11.0)
        .radius(10.0)
        .fill(if warn {
            rgb(WARN_FILL)
        } else {
            ui.c.marker_tint
        })
        .role("status")
        .label(words.to_owned())
        .child(
            text(words.to_owned())
                .font(font(13.5, 600.0).lh(13.5 * 1.4))
                .color(if warn { rgb(STALE) } else { ui.c.ink })
                .wrap()
                .w_full()
                .a11y_hidden(),
        )
}

fn acts_row(child: El) -> El {
    row().w_full().pt(2.0).gap(8.0).justify_end().child(child)
}

fn panel_body<S: Host>(ui: &Ui, view: &CalendarView, error: Option<&str>) -> El {
    let mut p = wt_ui::panel(ui).gap(0.0).child(
        text(copy::PANEL_TITLE)
            .key("calendar/panel-title")
            .role("heading")
            .font(
                TextStyle::new(19.0, 700.0)
                    .family(Family::Named(ty::HEADLINE_FAMILY))
                    .tracking(-0.015 * 19.0),
            )
            .color(ui.c.ink)
            .pb(4.0),
    );
    p = p.child(
        text(copy::PANEL_DESCRIPTION)
            .key("calendar/panel-description")
            .font(font(13.5, 500.0).lh(13.5 * 1.4))
            .color(ui.c.soft)
            .wrap()
            .w_full()
            .pb(12.0),
    );
    let unavailable = view.status == "unavailable";
    if !(unavailable && view.message.is_some()) {
        p = p.child(note(ui, "calendar/panel-status", copy::strip_status(view)).pb(14.0));
    }
    if let Some(m) = view.message.as_deref().filter(|_| view.status != "pending") {
        p = p.child(el().w_full().pb(12.0).child(boxed_message(
            ui,
            "calendar/panel-message",
            m,
            unavailable,
        )));
    }
    if let Some(e) = error {
        p = p.child(el().w_full().pb(12.0).child(boxed_message(
            ui,
            "calendar/panel-error",
            e,
            false,
        )));
    }
    let body = match view.status {
        "pending" => col()
            .w_full()
            .child(note(ui, "calendar/panel-note", copy::PENDING_NOTE).pb(14.0))
            .child(acts_row(
                Button::new(CANCEL_KEY, "Cancel")
                    .quiet()
                    .on_press_tx(cancel::<S>)
                    .build(ui),
            )),
        "connected" => {
            let words = copy::connected_note(view.email.as_deref());
            let who = view.email.as_deref().unwrap_or("your Google account");
            let start = "Showing meetings from ".len();
            col()
                .w_full()
                .child(
                    rich(
                        words.clone(),
                        vec![Span::new(start, start + who.len()).weight(700.0)],
                    )
                    .key("calendar/panel-note")
                    .label(words)
                    .font(font(14.0, 500.0).lh(14.0 * 1.45))
                    .color(ui.c.ink)
                    .wrap_anywhere()
                    .w_full()
                    .pb(14.0),
                )
                .child(acts_row(
                    Button::new("calendar/disconnect", "Disconnect")
                        .quiet()
                        .on_press_tx(disconnect::<S>)
                        .build(ui),
                ))
        }
        "signedOut" => col()
            .w_full()
            .child(note(ui, "calendar/panel-note", copy::SIGNED_OUT_NOTE)),
        _ => col()
            .w_full()
            .child(note(ui, "calendar/panel-note", copy::OFFER_NOTE).pb(14.0))
            .child(acts_row(
                Button::new(CONNECT_KEY, copy::CONNECT)
                    .disabled(unavailable)
                    .on_press_tx(connect::<S>)
                    .build(ui),
            )),
    };
    p.child(body)
}

fn trigger<S: Host>(ui: &Ui, view: &CalendarView, quiet: bool, open: bool) -> El {
    let offer = view.status == "notConnected";
    let (words, name) = if offer {
        ("Connect Calendar", copy::CONNECT)
    } else {
        ("Calendar", "Google Calendar settings")
    };
    let face = row()
        .key("calendar/trigger")
        .h(ui.target(30.0))
        .px(12.0)
        .radius(radius::ROUND)
        .fill(if quiet && !open {
            Color::TRANSPARENT
        } else {
            ui.c.quiet
        })
        .hover_fill(rgb(TRIGGER_HOVER))
        .center()
        .child(
            text(words)
                .font(font(13.0, 700.0))
                .color(if quiet { ui.c.soft } else { ui.c.ink })
                .a11y_hidden(),
        );
    let mut acts = Acts::default();
    acts.press_tx(toggle_panel::<S>);
    hl::Button::new(face).label(name).with_acts(acts).build()
}

/// Where Today places Calendar, as main's `.ledger-tools` does.
pub enum UpNext {
    /// Nothing to show yet but the panel's trigger (`.upnext.quiet`): a bare control at the
    /// end of the tools row, after "Start focus without a task".
    Quiet(El),
    /// The full-width strip (status, meetings or a message), on its own line under the tools
    /// row.
    Strip(El),
}

/// Today's "Up next": upcoming meetings from Google Calendar, shown and never counted, with
/// the Google Calendar panel. `None` until the first view is read. Overlays (the open panel)
/// go on `layer`.
pub fn up_next<S: Host>(s: &S, ui: &Ui, layer: &mut Vec<El>) -> Option<UpNext> {
    let state = s.calendar();
    let view = state.view.as_ref()?;
    let now = s.now_ms();
    let meetings: Vec<&Meeting> = if view.status == "connected" {
        copy::upcoming(view, now)
    } else {
        Vec::new()
    };
    let shown = &meetings[..meetings.len().min(SHOWN)];
    let more = meetings.len() - shown.len();
    let note = match view.status {
        "notConnected" | "connected" | "signedOut" => view.message.as_deref(),
        _ => None,
    };
    let has_meetings = !shown.is_empty() && view.fetched_at_ms.is_some();
    let show_status = has_meetings || view.stale || view.status == "pending";
    let status = copy::strip_status(view);
    let quiet = !show_status && note.is_none();

    let mut head = row()
        .key("calendar/head")
        .w_full()
        .min_h(32.0)
        .gap(12.0)
        .center_y();
    if has_meetings {
        head = head.child(
            text("UP NEXT")
                .key("calendar/label")
                .role("heading")
                .label("Up next")
                .font(ty::SECTION)
                .color(ui.c.faint),
        );
    }
    head = head.child(if show_status {
        text(status.clone())
            .key("calendar/status")
            .font(if view.stale {
                font(13.5, 650.0)
            } else {
                font(13.5, 500.0)
            })
            .color(if view.stale { rgb(STALE) } else { ui.c.soft })
            .wrap_anywhere()
            .grow(1.0)
            .shrink()
    } else {
        el()
    });
    let panel = Popover::new(PANEL_KEY)
        .trigger(trigger::<S>(ui, view, quiet, state.panel_open))
        .open(state.panel_open)
        .placement(Placement::BottomEnd)
        .gap(8.0)
        .label(copy::PANEL_TITLE)
        .description(copy::PANEL_DESCRIPTION)
        .on_close_tx(close_panel::<S>)
        .content_with(|| panel_body::<S>(ui, view, state.error.as_deref()))
        .build(layer);
    if quiet {
        return Some(UpNext::Quiet(
            row()
                .key("calendar/up-next")
                .role("region")
                .label("Calendar")
                .description(status)
                .child(panel),
        ));
    }
    head = head.child(panel);

    let mut strip = col()
        .key("calendar/up-next")
        .role("region")
        .label("Calendar")
        .w_full()
        .pt(10.0)
        .pr(12.0)
        .pb(10.0)
        .pl(16.0)
        .radius(16.0)
        .fill(rgba(0xFFFDF8, 0.72))
        .border(1.5, ui.c.line)
        .child(head);
    if !show_status {
        strip = strip.description(status);
    }
    if has_meetings {
        let mut list = col()
            .key("calendar/meetings")
            .role("list")
            .label("Upcoming meetings")
            .w_full()
            .pt(6.0)
            .pb(2.0)
            .gap(2.0);
        for m in shown {
            list = list.child(meeting_row(ui, m, now));
        }
        if more > 0 {
            list = list.child(
                text(format!("+{more} more later"))
                    .key("calendar/more")
                    .role("listitem")
                    .font(font(13.5, 500.0))
                    .color(ui.c.faint)
                    .pt(4.0)
                    .pb(2.0),
            );
        }
        strip = strip.child(list);
    }
    if let Some(n) = note {
        strip = strip.child(
            el().key("calendar/note")
                .w_full()
                .mt(6.0)
                .mb(2.0)
                .py(8.0)
                .px(10.0)
                .radius(10.0)
                .fill(ui.c.quiet)
                .role("status")
                .label(n.to_owned())
                .child(
                    text(n.to_owned())
                        .font(font(13.5, 500.0).lh(13.5 * 1.4))
                        .color(ui.c.ink)
                        .wrap()
                        .w_full()
                        .a11y_hidden(),
                ),
        );
    }
    Some(UpNext::Strip(strip))
}

/// Scene's quiet line for the next meeting (US-133): "Meeting at 14:00" beside Google's
/// colour, in the Scene's `ink`. Only while this account's Calendar is connected and current.
pub fn meeting_hint<S: Host>(s: &S, ink: Color) -> Option<El> {
    let view = s.calendar().view.as_ref()?;
    let m = copy::next_meeting(view, s.now_ms())?;
    let words = copy::meeting_hint(m);
    Some(
        row()
            .key("calendar/meeting-hint")
            .role("note")
            .label(words.clone())
            .gap(8.0)
            .py(3.0)
            .px(11.0)
            .radius(radius::ROUND)
            .fill(Color::WHITE.alpha(0.4))
            .center_y()
            .child(dot(m, 8.0))
            .child(text(words).font(font(15.0, 650.0)).color(ink).a11y_hidden()),
    )
}
