//! The Account chip and its panel: sign in or register in the browser, the sync line, moving
//! signed-out work in, sign-out, deleting this computer's copy, deleting the account, and
//! exporting.
//!
//! The panel keeps only what the person is in the middle of (which confirmation is open, the
//! typed "delete", a busy export) in [`AccountUi`]. Every change goes to the accounts service
//! as a [`Request`] through [`Host::send`]; what changed comes back through [`receive`].

use rune::{
    Cx, El, Family, LiveRegion, ScrollSpec, TextDecoration, TextEdit, TextStyle, Tx, col, el, row,
    text,
};
use rune_headless::{self as hl, Acts, Placement, Popover};
use work_time_core::export::ExportFormat;
use wt_ui::tokens::{radius, rgb, shadow};
use wt_ui::typography as ty;
use wt_ui::{Button, TextField, Ui};

use super::auth::{AuthMode, AuthStatus};
use super::copy::{self, Tone};
use super::service::{AccountUpdate, AccountView, Outcome, Request};
use super::sync::SyncStatus;

pub const TRIGGER: &str = "account/trigger";
pub const PANEL: &str = "account/panel";
const TYPED: &str = "account/delete-typed";

/// What the root gives the Account panel.
pub trait Host: 'static {
    fn account(&self) -> &AccountUi;
    fn account_mut(&mut self) -> &mut AccountUi;
    /// The open snapshot's phase name (`Snapshot::phase`), once the engine is ready.
    fn phase(&self) -> Option<&str>;
    /// The widest the chip in the bar may be; a longer address is cut short.
    fn chip_width(&self, _: &Ui) -> f32 {
        260.0
    }
    /// The panel's last lines: this copy's version and its updates, when it has any.
    fn about(&self, _: &Ui) -> Option<El> {
        None
    }
    /// Hands a request to the accounts service ([`super::Accounts::run`]).
    fn send(&mut self, request: Request);
}

/// Which question the panel is asking, with the unsynced count the person is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Idle,
    /// Sign out while changes wait to upload.
    Leave { pending: i64 },
    /// Delete this computer's copy and sign out.
    DeleteCopy { pending: i64 },
    /// Delete the account everywhere, after typing "delete".
    DeleteAccount { pending: i64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Note {
    text: String,
    ok: bool,
}

/// What the person is in the middle of in the panel.
#[derive(Default)]
pub struct AccountUi {
    /// The service's latest view. `None` until the first one lands: no chip yet.
    pub view: Option<AccountView>,
    pub open: bool,
    pub stage: Stage,
    pub typed: TextEdit,
    deleting: bool,
    exporting: Option<ExportFormat>,
    export_note: Option<Note>,
    /// A refused request, in words, until the next request.
    error: Option<String>,
    /// The clock the last sync's age counts from.
    now_ms: i64,
}

impl AccountUi {
    /// The last refused request's words.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

/// Applies what the accounts service published.
pub fn receive(ui: &mut AccountUi, update: AccountUpdate) {
    let (request, outcome) = match update {
        AccountUpdate::View(v) => {
            if v.auth.status != AuthStatus::SignedIn && v.auth.status != AuthStatus::NeedsSignIn {
                ui.stage = Stage::Idle;
            }
            ui.view = Some(v);
            return;
        }
        AccountUpdate::Reply { request, outcome } => (request, outcome),
    };
    if let Request::Export(_) = request {
        ui.exporting = None;
        ui.export_note = match outcome {
            Outcome::Exported(saved) => Some(Note {
                text: format!("Saved {} in {}.", saved.file_name, saved.folder),
                ok: true,
            }),
            Outcome::Failed(text) => Some(Note { text, ok: false }),
            _ => None,
        };
        return;
    }
    if let Request::DeleteAccount { .. } = request {
        ui.deleting = false;
    }
    match outcome {
        Outcome::Confirm { pending } => {
            ui.error = None;
            ui.stage = match request {
                Request::SignOut { .. } => Stage::Leave { pending },
                Request::DeleteCopy { .. } => Stage::DeleteCopy { pending },
                Request::DeleteAccount { confirmed_pending } => {
                    if confirmed_pending.is_none() {
                        ui.typed = TextEdit::new("");
                    }
                    Stage::DeleteAccount { pending }
                }
                _ => ui.stage,
            };
        }
        Outcome::Done => {
            if matches!(
                request,
                Request::SignOut { .. }
                    | Request::DeleteCopy { .. }
                    | Request::DeleteAccount { .. }
                    | Request::SyncNow
            ) {
                ui.stage = Stage::Idle;
            }
        }
        Outcome::Failed(text) => ui.error = Some(text),
        Outcome::Exported(_) => {}
    }
}

/// Follows the clock. True when the open panel's last-sync age reads differently.
pub fn tick(ui: &mut AccountUi, now_ms: i64) -> bool {
    let age = |ui: &AccountUi| {
        ui.view
            .as_ref()
            .and_then(|v| copy::last_synced(&v.sync, ui.now_ms))
    };
    let before = age(ui);
    ui.now_ms = now_ms;
    ui.open && age(ui) != before
}

fn send<S: Host>(s: &mut S, request: Request) {
    let a = s.account_mut();
    a.error = None;
    match &request {
        Request::Export(format) => {
            a.exporting = Some(*format);
            a.export_note = None;
        }
        Request::DeleteAccount {
            confirmed_pending: Some(_),
        } => a.deleting = true,
        _ => {}
    }
    s.send(request);
}

pub fn close<S: Host>(s: &mut S) {
    let a = s.account_mut();
    a.open = false;
    a.stage = Stage::Idle;
    a.typed = TextEdit::new("");
    a.export_note = None;
    a.error = None;
}

fn dot_color(ui: &Ui, tone: Tone) -> rune::Color {
    match tone {
        Tone::On => ui.c.switch_on,
        Tone::Wait => ui.c.marker,
        Tone::Warn => ui.c.pip,
        Tone::Off => ui.c.faint,
    }
}

fn dot(ui: &Ui, tone: Tone) -> El {
    el().size(8.0, 8.0)
        .radius(4.0)
        .fill(dot_color(ui, tone))
        .a11y_hidden()
}

const NOTE: TextStyle = TextStyle::new(14.0, 500.0)
    .family(Family::Named(ty::UI_FAMILY))
    .lh(14.0 * 1.45);
const SMALL: TextStyle = TextStyle::new(13.5, 500.0)
    .family(Family::Named(ty::UI_FAMILY))
    .lh(13.5 * 1.4);
const STRONG: TextStyle = TextStyle::new(13.5, 600.0)
    .family(Family::Named(ty::UI_FAMILY))
    .lh(13.5 * 1.4);
const TITLE: TextStyle = TextStyle::new(19.0, 700.0)
    .family(Family::Named(ty::HEADLINE_FAMILY))
    .tracking(-0.015 * 19.0);
const HEAD: TextStyle = TextStyle::new(13.5, 700.0).family(Family::Named(ty::UI_FAMILY));
const LINK: TextStyle = TextStyle::new(13.0, 600.0).family(Family::Named(ty::UI_FAMILY));

fn note(ui: &Ui, key: &str, words: String) -> El {
    text(words)
        .key(key.to_owned())
        .font(NOTE)
        .color(ui.c.ink)
        .wrap_anywhere()
        .w_full()
}

/// A panel message: red for an alert, marker tint for a status.
fn callout(ui: &Ui, key: &str, words: String, warn: bool, announce: bool, weight: f32) -> El {
    let style = TextStyle::new(13.5, weight)
        .family(Family::Named(ty::UI_FAMILY))
        .lh(13.5 * 1.4);
    let mut t = text(words.clone())
        .font(style)
        .color(if warn { ui.c.link } else { ui.c.ink })
        .wrap_anywhere()
        .w_full()
        .a11y_hidden();
    t = t.min_w(0.0);
    let mut box_ = col()
        .key(key.to_owned())
        .w_full()
        .px(11.0)
        .py(9.0)
        .radius(10.0)
        .fill(if warn {
            rgb(0xFDE6DF)
        } else {
            ui.c.marker_tint
        })
        .label(words)
        .child(t);
    if announce {
        box_ = box_
            .role(if warn { "alert" } else { "status" })
            .live_region(if warn {
                LiveRegion::Assertive
            } else {
                LiveRegion::Polite
            });
    } else {
        box_ = box_.role("note");
    }
    box_
}

/// An underlined red text button.
fn link<S: 'static>(
    ui: &Ui,
    key: &str,
    words: &str,
    disabled: bool,
    on_press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let face = col()
        .key(key.to_owned())
        .py(4.0)
        .min_h(ui.target(28.0))
        .justify_center()
        .opacity(if disabled { 0.45 } else { 1.0 })
        .child(
            text(words.to_owned())
                .font(LINK)
                .color(ui.c.link)
                .text_decoration(TextDecoration::underline(0..words.len()))
                .a11y_hidden(),
        );
    let mut acts = Acts::default();
    acts.press_tx(on_press);
    hl::Button::new(face)
        .label(words.to_owned())
        .disabled(disabled)
        .with_acts(acts)
        .build()
}

fn acts_row(children: Vec<El>) -> El {
    row()
        .w_full()
        .gap(8.0)
        .justify_end()
        .flex_wrap()
        .children(children)
}

/// The chip in the bar, and the panel in `layer` while open. `None` until the service's first
/// view lands.
pub fn view<S: Host>(s: &S, cx: &mut Cx<S>, layer: &mut Vec<El>) -> Option<El> {
    let ui = Ui::install(cx);
    let a = s.account();
    let v = a.view.as_ref()?;
    let chip = copy::chip(&v.auth, &v.sync);
    let trigger = row()
        .key(TRIGGER)
        .h(ui.target(34.0))
        .pl(11.0)
        .pr(14.0)
        .gap(8.0)
        .center_y()
        .max_w(s.chip_width(&ui))
        .radius(radius::ROUND)
        .fill(ui.c.surface)
        .border(1.5, ui.c.line2)
        .box_shadow(shadow::lip(0.1))
        .child(dot(&ui, chip.tone))
        .child(
            text(chip.text.clone())
                .font(ty::CHIP)
                .color(ui.c.ink)
                .truncate()
                .min_w(0.0)
                .a11y_hidden(),
        );
    let mut acts = Acts::default();
    acts.press(|s: &mut S| {
        if s.account().open {
            close(s);
        } else {
            s.account_mut().open = true;
        }
    });
    let trigger = hl::Button::new(ui.paper_button(trigger))
        .label(format!("Account: {}", chip.text))
        .with_acts(acts)
        .build();
    let title = if v.auth.status == AuthStatus::SignedIn {
        "Account"
    } else {
        "Sign in or register"
    };
    let open = a.open;
    let anchor = Popover::new(PANEL)
        .trigger(trigger)
        .open(open)
        .placement(Placement::BottomEnd)
        .gap(8.0)
        .margin(12.0)
        .label(title)
        .on_close(|s: &mut S| close(s))
        .content_with(|| panel(s, &ui, v, title))
        .build(layer);
    Some(anchor)
}

fn panel<S: Host>(s: &S, ui: &Ui, v: &AccountView, title: &str) -> El {
    let mut body = vec![
        text(title.to_owned())
            .key("account/title")
            .font(TITLE)
            .color(ui.c.ink)
            .role("heading"),
    ];
    if v.auth.status != AuthStatus::SignedIn {
        body.push(
            text(copy::PANEL_DESCRIPTION)
                .font(SMALL)
                .color(ui.c.soft)
                .wrap_anywhere()
                .w_full(),
        );
    }
    let a = s.account();
    if let (Some(m), false) = (
        &v.auth.message,
        matches!(v.auth.status, AuthStatus::SignedIn | AuthStatus::Pending),
    ) {
        let warn = v.auth.status == AuthStatus::Unconfigured;
        body.push(callout(ui, "account/message", m.clone(), warn, true, 600.0));
    }
    let blocker = s.phase().and_then(copy::switch_blocker);
    body.extend(match v.auth.status {
        AuthStatus::SignedIn => signed_in::<S>(ui, v, a, blocker),
        AuthStatus::Pending => pending::<S>(ui, v),
        _ => signed_out::<S>(ui, v, a, blocker),
    });
    body.extend(s.about(ui));
    // As tall as the window allows, scrolling inside past that.
    wt_ui::overlay::panel(ui)
        .px(0.0)
        .max_h((ui.height - 72.0).max(160.0))
        .child(
            col()
                .key("account/panel-body")
                .w_full()
                .px(18.0)
                .gap(12.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children(body),
        )
}

fn pending<S: Host>(ui: &Ui, v: &AccountView) -> Vec<El> {
    vec![
        note(
            ui,
            "account/note",
            copy::pending_note(v.auth.mode == Some(AuthMode::Register)),
        ),
        acts_row(vec![
            Button::new("account/cancel", "Cancel")
                .quiet()
                .compact()
                .on_press(|s: &mut S| send(s, Request::Cancel))
                .build(ui),
        ]),
    ]
}

fn signed_out<S: Host>(ui: &Ui, v: &AccountView, a: &AccountUi, blocker: Option<&str>) -> Vec<El> {
    let needs = v.auth.status == AuthStatus::NeedsSignIn;
    let unavailable = v.auth.status == AuthStatus::Unconfigured;
    let who = copy::who(&v.auth);
    let mut out = vec![note(
        ui,
        "account/note",
        if needs {
            copy::ended_note(&who)
        } else {
            copy::SIGNED_OUT_NOTE.into()
        },
    )];
    if let (Some(b), false) = (blocker, unavailable) {
        out.push(callout(ui, "account/blocker", b.into(), true, false, 600.0));
    }
    if let Some(e) = &a.error {
        out.push(callout(ui, "account/error", e.clone(), true, true, 600.0));
    }
    if let (true, Stage::DeleteCopy { pending }) = (needs, a.stage) {
        out.extend(delete_copy_confirm::<S>(ui, v, pending));
    } else {
        let start_disabled = unavailable || blocker.is_some();
        let first = if needs {
            sign_out_button::<S>(ui, blocker.is_some())
        } else {
            Button::new("account/register", "Register")
                .quiet()
                .compact()
                .disabled(start_disabled)
                .on_press(|s: &mut S| send(s, Request::SignIn(AuthMode::Register)))
                .build(ui)
        };
        out.push(acts_row(vec![
            first,
            Button::new(
                "account/sign-in",
                if needs { "Sign in again" } else { "Sign in" },
            )
            .compact()
            .disabled(start_disabled)
            .on_press(|s: &mut S| send(s, Request::SignIn(AuthMode::SignIn)))
            .build(ui),
        ]));
        if needs {
            out.push(
                row()
                    .w_full()
                    .justify_end()
                    .child(delete_copy_link::<S>(ui, blocker.is_some())),
            );
        }
    }
    out.push(export::<S>(ui, a));
    out
}

fn sign_out_button<S: Host>(ui: &Ui, blocked: bool) -> El {
    Button::new("account/sign-out", "Sign out")
        .quiet()
        .compact()
        .disabled(blocked)
        .on_press(|s: &mut S| {
            send(
                s,
                Request::SignOut {
                    confirmed_pending: None,
                },
            )
        })
        .build(ui)
}

fn delete_copy_link<S: Host>(ui: &Ui, blocked: bool) -> El {
    link(
        ui,
        "account/delete-copy",
        "Delete this computer's copy…",
        blocked,
        |s: &mut S, _| {
            send(
                s,
                Request::DeleteCopy {
                    confirmed_pending: None,
                },
            )
        },
    )
}

fn delete_copy_confirm<S: Host>(ui: &Ui, v: &AccountView, pending: i64) -> Vec<El> {
    let mut sync = v.sync.clone();
    sync.pending = pending;
    vec![
        callout(
            ui,
            "account/delete-copy-warning",
            copy::delete_warning(&sync, &copy::who(&v.auth)),
            true,
            true,
            600.0,
        ),
        acts_row(vec![
            Button::new("account/delete-copy-keep", "Keep it")
                .quiet()
                .compact()
                .on_press(|s: &mut S| s.account_mut().stage = Stage::Idle)
                .build(ui),
            Button::new("account/delete-copy-go", "Delete and sign out")
                .danger()
                .compact()
                .on_press(move |s: &mut S| {
                    send(
                        s,
                        Request::DeleteCopy {
                            confirmed_pending: Some(pending),
                        },
                    )
                })
                .build(ui),
        ]),
    ]
}

fn signed_in<S: Host>(ui: &Ui, v: &AccountView, a: &AccountUi, blocker: Option<&str>) -> Vec<El> {
    let who = copy::who(&v.auth);
    let sync = &v.sync;
    let syncing = !matches!(sync.state, SyncStatus::Off | SyncStatus::Unconfigured);
    let deleted = sync.state == SyncStatus::Deleted;
    let can_remove = syncing && !deleted && sync.state != SyncStatus::NeedsSignIn;
    let removing =
        matches!(a.stage, Stage::DeleteAccount { .. }) && blocker.is_none() && can_remove;
    let mut out = Vec::new();
    if !removing {
        let message = if syncing {
            copy::signed_in_note(&who)
        } else {
            format!(
                "Signed in as {who}. Work stays on this computer, separate from other accounts."
            )
        };
        out.push(note(ui, "account/note", message));
    }
    if let Some(l) = copy::sync_label(sync) {
        let mut line = row()
            .key("account/sync")
            .w_full()
            .gap(8.0)
            .center_y()
            .role("status")
            .label(l.text.clone())
            .child(dot(ui, l.tone))
            .child(
                text(l.text.clone())
                    .font(STRONG)
                    .color(ui.c.soft)
                    .grow(1.0)
                    .min_w(0.0)
                    .a11y_hidden(),
            );
        if !matches!(
            sync.state,
            SyncStatus::Unconfigured | SyncStatus::NeedsSignIn | SyncStatus::Deleted
        ) {
            line = line.child(link(
                ui,
                "account/sync-now",
                "Sync now",
                false,
                |s: &mut S, _| send(s, Request::SyncNow),
            ));
        }
        // Outside the status row, so a screen reader isn't told about every passing minute.
        let detail = |key: &str, words: String| {
            text(words)
                .key(key.to_owned())
                .font(SMALL)
                .color(ui.c.soft)
                .wrap_anywhere()
                .w_full()
                .pl(16.0)
        };
        let mut block = col().w_full().gap(2.0).child(line);
        if let Some(age) = copy::last_synced(sync, a.now_ms) {
            block = block.child(detail("account/last-synced", age));
        }
        if let Some(when) = copy::sync_schedule(sync) {
            block = block.child(detail("account/sync-schedule", when.into()));
        }
        out.push(block);
    }
    if let Some(m) = &v.auth.message {
        out.push(callout(ui, "account/message", m.clone(), true, true, 600.0));
    }
    if let (Some(m), true) = (
        &sync.message,
        matches!(sync.state, SyncStatus::Offline | SyncStatus::Error) || deleted,
    ) {
        out.push(callout(
            ui,
            "account/sync-message",
            m.clone(),
            deleted,
            false,
            600.0,
        ));
    }
    if let (Some(offer), true) = (&sync.merge_offer, syncing) {
        out.push(callout(
            ui,
            "account/merge",
            copy::merge_prompt(offer, &who),
            false,
            false,
            500.0,
        ));
        out.push(acts_row(vec![
            Button::new("account/merge-keep", "Keep separate")
                .quiet()
                .compact()
                .on_press(|s: &mut S| send(s, Request::Merge { accept: false }))
                .build(ui),
            Button::new("account/merge-move", "Move into account")
                .compact()
                .on_press(|s: &mut S| send(s, Request::Merge { accept: true }))
                .build(ui),
        ]));
    }
    if let Some(b) = blocker {
        out.push(callout(ui, "account/blocker", b.into(), true, false, 600.0));
    }
    let error = a.error.clone();
    match a.stage {
        Stage::Leave { pending } if blocker.is_none() => {
            out.extend(leave_confirm::<S>(ui, &who, pending, deleted));
            out.extend(error.clone().map(|e| refusal(ui, e)));
        }
        Stage::DeleteCopy { pending } if blocker.is_none() => {
            out.extend(delete_copy_confirm::<S>(ui, v, pending));
            out.extend(error.clone().map(|e| refusal(ui, e)));
        }
        Stage::DeleteAccount { pending } if removing => {
            out.extend(delete_account_confirm::<S>(ui, a, &who, pending))
        }
        _ => out.push(acts_row(vec![sign_out_button::<S>(ui, blocker.is_some())])),
    }
    out.push(export::<S>(ui, a));
    if a.stage == Stage::Idle || (!removing && matches!(a.stage, Stage::DeleteAccount { .. })) {
        if let Some(e) = error {
            out.push(refusal(ui, e));
        }
        let mut links = row()
            .key("account/danger")
            .w_full()
            .gap(12.0)
            .pt(4.0)
            .justify_between()
            .child(delete_copy_link::<S>(ui, blocker.is_some()));
        if can_remove {
            links = links.child(link(
                ui,
                "account/delete-account",
                "Delete account…",
                blocker.is_some(),
                |s: &mut S, _| {
                    send(
                        s,
                        Request::DeleteAccount {
                            confirmed_pending: None,
                        },
                    )
                },
            ));
        }
        out.push(links);
    }
    out
}

fn refusal(ui: &Ui, text: String) -> El {
    callout(ui, "account/error", text, true, true, 600.0)
}

fn leave_confirm<S: Host>(ui: &Ui, who: &str, pending: i64, deleted: bool) -> Vec<El> {
    let anyway = Button::new("account/sign-out-anyway", "Sign out anyway")
        .quiet()
        .compact()
        .on_press(move |s: &mut S| {
            s.account_mut().stage = Stage::Idle;
            send(
                s,
                Request::SignOut {
                    confirmed_pending: Some(pending),
                },
            )
        })
        .build(ui);
    if deleted {
        return vec![
            callout(
                ui,
                "account/leave-warning",
                copy::leave_deleted_warning(pending),
                true,
                true,
                600.0,
            ),
            acts_row(vec![anyway]),
        ];
    }
    vec![
        callout(
            ui,
            "account/leave-warning",
            copy::leave_warning(pending, who),
            true,
            true,
            600.0,
        ),
        acts_row(vec![
            anyway,
            Button::new("account/leave-sync", "Sync now")
                .compact()
                .on_press(|s: &mut S| {
                    s.account_mut().stage = Stage::Idle;
                    send(s, Request::SyncNow)
                })
                .build(ui),
        ]),
    ]
}

fn delete_account_confirm<S: Host>(ui: &Ui, a: &AccountUi, who: &str, pending: i64) -> Vec<El> {
    let confirmed = a.typed.text.trim().eq_ignore_ascii_case("delete");
    let busy = a.deleting;
    let submit = move |s: &mut S| {
        let a = s.account();
        if !a.typed.text.trim().eq_ignore_ascii_case("delete") || a.deleting {
            return;
        }
        send(
            s,
            Request::DeleteAccount {
                confirmed_pending: Some(pending),
            },
        )
    };
    let field = TextField::new(TYPED, "Type delete to confirm", |s: &mut S| {
        &mut s.account_mut().typed
    })
    .show_label()
    .on_submit(move |s: &mut S, _| submit(s))
    .build(ui, &a.typed);
    let mut out = vec![
        callout(
            ui,
            "account/delete-account-warning",
            copy::account_delete_warning(Some(pending), who),
            true,
            true,
            500.0,
        ),
        field,
    ];
    if let Some(e) = &a.error {
        out.push(callout(ui, "account/error", e.clone(), true, true, 600.0));
    }
    out.push(acts_row(vec![
        Button::new("account/delete-account-keep", "Keep account")
            .quiet()
            .compact()
            .disabled(busy)
            .on_press(|s: &mut S| {
                let a = s.account_mut();
                a.stage = Stage::Idle;
                a.typed = TextEdit::new("");
            })
            .build(ui),
        Button::new(
            "account/delete-account-go",
            if busy {
                "Deleting…"
            } else {
                "Delete account"
            },
        )
        .danger()
        .compact()
        .disabled(!confirmed || busy)
        .on_press(submit)
        .build(ui),
    ]));
    out
}

/// US-121: saves the open profile's finished work to Downloads, signed in or out.
fn export<S: Host>(ui: &Ui, a: &AccountUi) -> El {
    let busy = a.exporting;
    let button = |key: &'static str, format: ExportFormat, idle: &'static str| {
        Button::new(
            key,
            if busy == Some(format) {
                "Saving…"
            } else {
                idle
            },
        )
        .quiet()
        .compact()
        .disabled(busy.is_some())
        .on_press(move |s: &mut S| send(s, Request::Export(format)))
        .build(ui)
    };
    let mut section = col()
        .key("account/export")
        .role("region")
        .label("Export your data")
        .w_full()
        .gap(6.0)
        .mt(4.0)
        .pt(14.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], ui.c.line)
        .child(text("Your data").font(HEAD).color(ui.c.ink))
        .child(
            text(copy::DATA_NOTE)
                .font(SMALL)
                .color(ui.c.soft)
                .wrap_anywhere()
                .w_full(),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(button(
                    "account/export-json",
                    ExportFormat::Json,
                    "Export JSON",
                ))
                .child(button(
                    "account/export-csv",
                    ExportFormat::Csv,
                    "Export CSV",
                )),
        );
    if let Some(n) = &a.export_note {
        section = section.child(callout(
            ui,
            "account/export-note",
            n.text.clone(),
            !n.ok,
            true,
            500.0,
        ));
    }
    section
}
