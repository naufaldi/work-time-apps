//! The Account chip and panel as a person uses them, driven headless by role and label. The
//! last test wires the panel to the real accounts service, fake Clerk and the real sync
//! service.

use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime, col, el, row};

use super::support::{computer, fixture, temp_base, until};
use crate::account::auth::{Account, AuthMode, AuthStatus, AuthView};
use crate::account::service::{AccountUpdate, AccountView, Accounts, Outcome, Request};
use crate::account::sync::{SyncStatus, SyncView};
use crate::account::view::{AccountUi, Host, Stage, receive, view as account_view};

struct App {
    account: AccountUi,
    phase: &'static str,
    sent: Vec<Request>,
    service: Option<Accounts>,
}

impl Host for App {
    fn account(&self) -> &AccountUi {
        &self.account
    }
    fn account_mut(&mut self) -> &mut AccountUi {
        &mut self.account
    }
    fn phase(&self) -> Option<&str> {
        Some(self.phase)
    }
    fn send(&mut self, request: Request) {
        if let Some(s) = &self.service {
            s.run(request.clone());
        }
        self.sent.push(request);
    }
}

fn view(s: &App, cx: &mut Cx<App>) -> El {
    let mut layer = Vec::new();
    let chip = account_view(s, cx, &mut layer).unwrap_or_else(el);
    let bar = row()
        .key("bar")
        .w_full()
        .h(56.0)
        .px(18.0)
        .justify_end()
        .items_center()
        .child(chip);
    wt_ui::with_layer(col().w_full().h_full().child(bar), layer)
}

fn ana() -> Option<Account> {
    Some(Account {
        id: "user_ana".into(),
        email: Some("ana@example.com".into()),
        name: None,
    })
}

fn state(status: AuthStatus, sync: SyncStatus, pending: i64) -> AccountView {
    AccountView {
        auth: AuthView {
            status,
            mode: None,
            account: matches!(status, AuthStatus::SignedIn | AuthStatus::NeedsSignIn)
                .then(ana)
                .flatten(),
            message: None,
        },
        sync: SyncView {
            state: sync,
            pending,
            last_synced_at: None,
            message: None,
            merge_offer: None,
        },
    }
}

fn window(v: AccountView) -> Runtime<App> {
    let mut account = AccountUi::default();
    receive(&mut account, AccountUpdate::View(v));
    let app = App {
        account,
        phase: "idle",
        sent: Vec::new(),
        service: None,
    };
    let mut rt = Runtime::new(app, view, (1100.0, 720.0), Env::new(false, 1.0));
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<App>) {
    rt.step_headless(1.0 / 60.0);
    rt.settle_all();
    rt.step_headless(1.0 / 60.0);
    rt.step_headless(1.0 / 60.0);
}

fn click(rt: &mut Runtime<App>, role: &str, name: &str) {
    rt.find_by_role(role, name)
        .unwrap_or_else(|e| panic!("no {role} {name:?} on screen: {e:?}"));
    rt.click_by_role(role, name);
    settle(rt);
}

fn shown(rt: &Runtime<App>, role: &str, name: &str) -> bool {
    rt.find_by_role(role, name).is_ok_and(|e| !e.exiting)
}

fn disabled(rt: &Runtime<App>, name: &str) -> bool {
    rt.find_by_role("button", name)
        .unwrap_or_else(|e| panic!("no button {name:?}: {e:?}"))
        .disabled
}

fn says(rt: &Runtime<App>, words: &str) -> bool {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.opacity > 0.0)
        .any(|e| e.text.as_deref() == Some(words) || e.label.as_deref() == Some(words))
}

fn key(rt: &mut Runtime<App>, k: Key) {
    rt.key(KeyEvent {
        key: k,
        mods: Mods::default(),
    });
    settle(rt);
}

fn type_text(rt: &mut Runtime<App>, s: &str) {
    for ch in s.chars() {
        rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Mods::default(),
        });
        rt.step_headless(1.0 / 60.0);
    }
    settle(rt);
}

fn reply(rt: &mut Runtime<App>, request: Request, outcome: Outcome) {
    receive(
        &mut rt.state.account,
        AccountUpdate::Reply { request, outcome },
    );
    settle(rt);
}

#[test]
fn signed_out_the_chip_opens_sign_in_or_register_in_the_browser() {
    let mut rt = window(state(AuthStatus::SignedOut, SyncStatus::Off, 0));
    assert!(shown(&rt, "button", "Account: Sign in"));
    assert!(!says(&rt, "Sign in or register"), "the panel starts closed");
    click(&mut rt, "button", "Account: Sign in");
    assert!(says(&rt, "Sign in or register"));
    assert!(says(
        &rt,
        "Clerk's sign-in page opens in your browser. Work Time never asks for your password."
    ));
    assert!(says(
        &rt,
        "Optional. Without an account, everything stays on this computer."
    ));
    click(&mut rt, "button", "Register");
    click(&mut rt, "button", "Sign in");
    assert_eq!(
        rt.state.sent,
        vec![
            Request::SignIn(AuthMode::Register),
            Request::SignIn(AuthMode::SignIn)
        ]
    );
}

#[test]
fn escape_closes_the_panel_and_focus_returns_to_the_chip() {
    let mut rt = window(state(AuthStatus::SignedOut, SyncStatus::Off, 0));
    click(&mut rt, "button", "Account: Sign in");
    assert!(says(&rt, "Sign in or register"));
    key(&mut rt, Key::Escape);
    assert!(!says(&rt, "Sign in or register"));
    let focused = rt.elements().into_iter().find(|e| e.focused);
    assert_eq!(
        focused.and_then(|e| e.accessible_name),
        Some("Account: Sign in".into())
    );
}

#[test]
fn during_a_focus_the_account_cant_change() {
    let mut rt = window(state(AuthStatus::SignedOut, SyncStatus::Off, 0));
    rt.state.phase = "focus";
    click(&mut rt, "button", "Account: Sign in");
    assert!(says(
        &rt,
        "Finish or stop the focus first, then switch accounts."
    ));
    assert!(disabled(&rt, "Sign in") && disabled(&rt, "Register"));
    rt.click_by_role("button", "Sign in");
    settle(&mut rt);
    assert!(rt.state.sent.is_empty());
}

#[test]
fn signed_in_the_panel_shows_sync_and_sign_out_asks_while_changes_wait() {
    let mut rt = window(state(AuthStatus::SignedIn, SyncStatus::Syncing, 2));
    assert!(shown(&rt, "button", "Account: ana@example.com"));
    click(&mut rt, "button", "Account: ana@example.com");
    assert!(says(&rt, "Account"));
    assert!(says(&rt, "Syncing · 2 pending"));
    click(&mut rt, "button", "Sign out");
    assert_eq!(
        rt.state.sent,
        vec![Request::SignOut {
            confirmed_pending: None
        }]
    );
    reply(
        &mut rt,
        Request::SignOut {
            confirmed_pending: None,
        },
        Outcome::Confirm { pending: 2 },
    );
    assert!(says(
        &rt,
        "2 changes not yet synced. They stay on this computer and upload the next time you sign in as ana@example.com."
    ));
    click(&mut rt, "button", "Sign out anyway");
    assert_eq!(
        rt.state.sent.last(),
        Some(&Request::SignOut {
            confirmed_pending: Some(2)
        })
    );
}

#[test]
fn deleting_the_account_needs_the_typed_word_and_shows_a_refusal() {
    let mut rt = window(state(AuthStatus::SignedIn, SyncStatus::Synced, 0));
    click(&mut rt, "button", "Account: ana@example.com");
    click(&mut rt, "button", "Delete account…");
    let ask = Request::DeleteAccount {
        confirmed_pending: None,
    };
    assert_eq!(rt.state.sent, vec![ask.clone()]);
    reply(&mut rt, ask, Outcome::Confirm { pending: 0 });
    assert_eq!(rt.state.account.stage, Stage::DeleteAccount { pending: 0 });
    assert!(says(
        &rt,
        "Deletes ana@example.com's to-dos, focus history, breaks and water logs from Work Time's sync service and this computer, then signs you out. Other computers stop syncing. This can't be undone; your Clerk sign-in stays."
    ));
    assert!(disabled(&rt, "Delete account"), "nothing typed yet");
    click(&mut rt, "textbox", "Type delete to confirm");
    type_text(&mut rt, "delete");
    assert!(!disabled(&rt, "Delete account"));
    click(&mut rt, "button", "Delete account");
    let go = Request::DeleteAccount {
        confirmed_pending: Some(0),
    };
    assert_eq!(rt.state.sent.last(), Some(&go));
    assert!(shown(&rt, "button", "Deleting…"));
    let refused = "Something changed on this computer since you confirmed. Review and confirm again. Nothing was deleted.";
    reply(&mut rt, go, Outcome::Failed(refused.into()));
    assert!(says(&rt, refused));
    assert!(shown(&rt, "button", "Delete account"), "ready to try again");
}

#[test]
fn deleting_this_computers_copy_warns_with_the_fresh_count() {
    let mut rt = window(state(AuthStatus::SignedIn, SyncStatus::Synced, 0));
    click(&mut rt, "button", "Account: ana@example.com");
    click(&mut rt, "button", "Delete this computer's copy…");
    let ask = Request::DeleteCopy {
        confirmed_pending: None,
    };
    reply(&mut rt, ask, Outcome::Confirm { pending: 3 });
    assert!(says(
        &rt,
        "3 changes from this computer haven't synced yet and will be lost. Everything already synced stays in ana@example.com's account."
    ));
    click(&mut rt, "button", "Delete and sign out");
    assert_eq!(
        rt.state.sent.last(),
        Some(&Request::DeleteCopy {
            confirmed_pending: Some(3)
        })
    );
    click(&mut rt, "button", "Keep it");
    assert_eq!(rt.state.account.stage, Stage::Idle);
}

#[test]
fn a_refused_deletion_of_this_computers_copy_says_why_beside_the_question() {
    let mut rt = window(state(AuthStatus::SignedIn, SyncStatus::Synced, 0));
    click(&mut rt, "button", "Account: ana@example.com");
    click(&mut rt, "button", "Delete this computer's copy…");
    reply(
        &mut rt,
        Request::DeleteCopy {
            confirmed_pending: None,
        },
        Outcome::Confirm { pending: 0 },
    );
    click(&mut rt, "button", "Delete and sign out");
    let refused = "Couldn't check for unsynced changes. Nothing was deleted.";
    reply(
        &mut rt,
        Request::DeleteCopy {
            confirmed_pending: Some(0),
        },
        Outcome::Failed(refused.into()),
    );
    assert!(says(&rt, refused), "the refusal is shown");
    assert!(
        shown(&rt, "button", "Delete and sign out"),
        "the question stays open"
    );
}

#[test]
fn desktop_registration_without_sync_keeps_work_local_and_allows_sign_out() {
    let f = fixture();
    let c = computer(temp_base("local-registration"), Some(&f.issuer), None);
    let mut rt = window(c.accounts.view());
    rt.state.service = Some(c.accounts.clone());
    click(&mut rt, "button", "Account: Sign in");
    click(&mut rt, "button", "Register");
    until("registration returns to the local account", || {
        c.accounts.step();
        for u in c.updates.lock().unwrap().drain(..) {
            receive(&mut rt.state.account, u);
        }
        settle(&mut rt);
        says(&rt, "Sync isn't set up")
    });
    assert!(says(
        &rt,
        "Signed in as ana@example.com. Work stays on this computer, separate from other accounts."
    ));
    assert!(!shown(&rt, "button", "Sync now"));
    click(&mut rt, "button", "Sign out");
    until("back to local use", || {
        c.accounts.view().auth.status == AuthStatus::SignedOut
    });
}

#[test]
fn signing_in_through_the_panel_reaches_the_account_on_the_real_service() {
    let f = fixture();
    let c = computer(temp_base("panel"), Some(&f.issuer), Some(&f.sync));
    let updates = c.updates.clone();
    let mut rt = window(c.accounts.view());
    rt.state.service = Some(c.accounts.clone());
    click(&mut rt, "button", "Account: Sign in");
    click(&mut rt, "button", "Sign in");
    until("the open panel turns into the signed-in account", || {
        for u in updates.lock().unwrap().drain(..) {
            receive(&mut rt.state.account, u);
        }
        settle(&mut rt);
        says(&rt, "Account") && says(&rt, "ana@example.com")
    });
    key(&mut rt, Key::Escape);
    assert!(shown(&rt, "button", "Account: ana@example.com"));
    click(&mut rt, "button", "Account: ana@example.com");
    c.add("Synced from the panel");
    c.accounts.step();
    for u in updates.lock().unwrap().drain(..) {
        receive(&mut rt.state.account, u);
    }
    settle(&mut rt);
    click(&mut rt, "button", "Sync now");
    until("synced", || {
        c.accounts.step();
        for u in updates.lock().unwrap().drain(..) {
            receive(&mut rt.state.account, u);
        }
        settle(&mut rt);
        says(&rt, "Synced")
    });
}
