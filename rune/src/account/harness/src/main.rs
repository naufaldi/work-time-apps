//! A window with the Work Time bar and only the Account chip and panel, on synthetic account
//! views, so every panel state renders headless before the root wires it in:
//! `account-demo --snap out.png --scene signed-in --settle --size 1100x720`.

#![forbid(unsafe_code)]

use rune::{AppSpec, Cx, El, TextEdit, Tx, col, el, row, text};
use work_time_account_harness::account::auth::{Account, AuthMode, AuthStatus, AuthView};
use work_time_account_harness::account::sync::store::LocalData;
use work_time_account_harness::account::sync::{SyncStatus, SyncView};

use work_time_account_harness::account::{
    AccountUi, AccountUpdate, AccountView, Host, Outcome, Request, receive, view,
};
use work_time_core::export::{ExportFormat, SavedExport};
use wt_ui::{Ui, typography};

struct Demo {
    account: AccountUi,
    phase: &'static str,
}

impl Host for Demo {
    fn account(&self) -> &AccountUi {
        &self.account
    }
    fn account_mut(&mut self) -> &mut AccountUi {
        &mut self.account
    }
    fn phase(&self) -> Option<&str> {
        Some(self.phase)
    }
    fn send(&mut self, _: Request) {}
}

fn ana() -> Option<Account> {
    Some(Account {
        id: "user_ana".into(),
        email: Some("ana@example.com".into()),
        name: None,
    })
}

fn sync(state: SyncStatus, pending: i64) -> SyncView {
    SyncView {
        state,
        pending,
        last_synced_at: None,
        message: None,
        merge_offer: None,
    }
}

fn auth(status: AuthStatus, message: Option<&str>) -> AuthView {
    AuthView {
        status,
        mode: None,
        account: if matches!(status, AuthStatus::SignedIn | AuthStatus::NeedsSignIn) {
            ana()
        } else {
            None
        },
        message: message.map(Into::into),
    }
}

fn with(auth: AuthView, sync: SyncView, open: bool) -> Demo {
    let mut account = AccountUi::default();
    receive(
        &mut account,
        AccountUpdate::View(AccountView { auth, sync }),
    );
    account.open = open;
    Demo {
        account,
        phase: "idle",
    }
}

fn signed_out() -> Demo {
    with(
        auth(AuthStatus::SignedOut, None),
        sync(SyncStatus::Off, 0),
        true,
    )
}

fn scene(s: &mut Demo, d: Demo) {
    *s = d;
}

fn reply(s: &mut Demo, request: Request, outcome: Outcome) {
    receive(&mut s.account, AccountUpdate::Reply { request, outcome });
}

fn bar(s: &Demo, cx: &mut Cx<Demo>) -> El {
    let ui = Ui::install(cx);
    let mut layer = Vec::new();
    let chip = view(s, cx, &mut layer).unwrap_or_else(el);
    let header = row()
        .key("bar")
        .w_full()
        .h(56.0)
        .px(18.0)
        .gap(14.0)
        .items_center()
        .child(
            row()
                .items_center()
                .gap(8.0)
                .child(el().size(12.0, 12.0).radius(6.0).fill(ui.c.pip))
                .child(text("Work Time").font(typography::BRAND).color(ui.c.ink)),
        )
        .child(el().grow(1.0))
        .child(chip);
    let page = col()
        .key("app")
        .w_full()
        .h_full()
        .fill(ui.c.paper)
        .child(header);
    wt_ui::with_layer(page, layer)
}

fn poll(_: &mut Demo, _: f64, _: &mut Tx) -> bool {
    false
}

fn main() {
    rune::run(AppSpec {
        fonts: typography::FONTS,
        families: typography::FAMILIES,
        poll: Some(poll),
        scenes: &[
            ("closed", |s| {
                scene(s, signed_out());
                s.account.open = false;
            }),
            ("signed-out", |s| scene(s, signed_out())),
            ("unconfigured", |s| {
                scene(
                    s,
                    with(
                        auth(
                            AuthStatus::Unconfigured,
                            Some(
                                "Sign-in isn't set up in this build yet. It needs a Clerk instance (issuer URL and OAuth client id).",
                            ),
                        ),
                        sync(SyncStatus::Off, 0),
                        true,
                    ),
                )
            }),
            ("focus-blocked", |s| {
                scene(s, signed_out());
                s.phase = "focus";
            }),
            ("pending", |s| {
                let mut a = auth(
                    AuthStatus::Pending,
                    Some("Finish in your browser. This window updates when you're done."),
                );
                a.mode = Some(AuthMode::Register);
                scene(s, with(a, sync(SyncStatus::Off, 0), true));
            }),
            ("signed-in", |s| {
                scene(
                    s,
                    with(
                        auth(AuthStatus::SignedIn, None),
                        sync(SyncStatus::Synced, 0),
                        true,
                    ),
                )
            }),
            ("chip-syncing", |s| {
                scene(
                    s,
                    with(
                        auth(AuthStatus::SignedIn, None),
                        sync(SyncStatus::Syncing, 3),
                        false,
                    ),
                )
            }),
            ("merge", |s| {
                let mut y = sync(SyncStatus::Syncing, 0);
                y.merge_offer = Some(LocalData {
                    tasks: 3,
                    sessions: 2,
                    drinks: 1,
                });
                scene(s, with(auth(AuthStatus::SignedIn, None), y, true));
            }),
            ("offline", |s| {
                let mut y = sync(SyncStatus::Offline, 2);
                y.message = Some("Can't reach the sync service. Your work is saved here and uploads when you're back online.".into());
                scene(s, with(auth(AuthStatus::SignedIn, None), y, true));
            }),
            ("leave", |s| {
                scene(
                    s,
                    with(
                        auth(AuthStatus::SignedIn, None),
                        sync(SyncStatus::Syncing, 2),
                        true,
                    ),
                );
                reply(
                    s,
                    Request::SignOut {
                        confirmed_pending: None,
                    },
                    Outcome::Confirm { pending: 2 },
                );
            }),
            ("delete-copy", |s| {
                scene(
                    s,
                    with(
                        auth(AuthStatus::SignedIn, None),
                        sync(SyncStatus::Synced, 1),
                        true,
                    ),
                );
                reply(
                    s,
                    Request::DeleteCopy {
                        confirmed_pending: None,
                    },
                    Outcome::Confirm { pending: 1 },
                );
            }),
            ("delete-account", |s| {
                scene(
                    s,
                    with(
                        auth(AuthStatus::SignedIn, None),
                        sync(SyncStatus::Synced, 0),
                        true,
                    ),
                );
                reply(
                    s,
                    Request::DeleteAccount {
                        confirmed_pending: None,
                    },
                    Outcome::Confirm { pending: 0 },
                );
                s.account.typed = TextEdit::new("delete");
            }),
            ("deleted", |s| {
                let mut y = sync(SyncStatus::Deleted, 1);
                y.message = Some("This account was deleted, so sync is off. Work on this computer stays here: export JSON first if you want to keep it, or delete this computer's copy.".into());
                scene(s, with(auth(AuthStatus::SignedIn, None), y, true));
            }),
            ("needs-sign-in", |s| {
                scene(
                    s,
                    with(
                        auth(
                            AuthStatus::NeedsSignIn,
                            Some(
                                "Your sign-in ended. Sync is paused and your work stays on this computer.",
                            ),
                        ),
                        sync(SyncStatus::NeedsSignIn, 0),
                        true,
                    ),
                )
            }),
            ("exported", |s| {
                scene(s, signed_out());
                reply(
                    s,
                    Request::Export(ExportFormat::Json),
                    Outcome::Exported(SavedExport {
                        file_name: "work-time-2026-12-17.json".into(),
                        folder: "/home/ana/Downloads".into(),
                    }),
                );
            }),
            ("signed-out-after", |s| {
                scene(
                    s,
                    with(
                        auth(
                            AuthStatus::SignedOut,
                            Some("Signed out. This account's data was deleted from this computer."),
                        ),
                        sync(SyncStatus::Off, 0),
                        true,
                    ),
                )
            }),
        ],
        ..AppSpec::new("Work Time · Account", (1100.0, 720.0), signed_out, bar)
    });
}
