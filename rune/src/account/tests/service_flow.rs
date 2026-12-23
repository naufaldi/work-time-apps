//! The accounts service end to end on isolated computers: Clerk's browser sign-in (fake
//! Clerk), the account's own profile, moving signed-out work in, sync with the real
//! `sync-service/`, sign-out, deleting this computer's copy, deleting the account, and export.
//! Expected words come from the screen copy and product rules.

use std::sync::atomic::Ordering;

use work_time_core::export::ExportFormat;
use work_time_core::profile::{account_profile, database, local_profile};

use super::support::{Computer, computer, fixture, reopened, temp_base, until, wall};
use crate::account::auth::{AuthMode, AuthStatus, TokenStore};
use crate::account::service::{AccountUpdate, Outcome, Request};
use crate::account::sync::{SyncStatus, store};

fn sign_in(c: &Computer) {
    assert_eq!(
        c.accounts.handle(&Request::SignIn(AuthMode::SignIn)),
        Outcome::Done
    );
    until("signed in", || {
        c.accounts.session().view().status == AuthStatus::SignedIn
    });
}

#[test]
fn signing_in_opens_the_accounts_own_profile_and_offers_to_move_signed_out_work_in() {
    let f = fixture();
    let a = computer(temp_base("signin"), Some(&f.issuer), Some(&f.sync));
    a.add("Signed-out draft");

    sign_in(&a);
    let url = a.browser.0.lock().unwrap()[0].clone();
    assert!(url.contains("code_challenge_method=S256") && url.contains("state="));
    let view = a.accounts.view();
    assert_eq!(
        view.auth.account.as_ref().and_then(|x| x.email.as_deref()),
        Some("ana@example.com")
    );
    assert!(a.titles().is_empty(), "the account's profile starts empty");
    assert!(a.keychain.load("user_ana").unwrap().is_some());
    assert!(a.base.join("session.json").exists());
    assert_eq!(
        a.gate.switches.lock().unwrap().last(),
        Some(&account_profile(&a.base, "user_ana"))
    );

    a.accounts.step();
    let offer = a
        .accounts
        .view()
        .sync
        .merge_offer
        .expect("signed-out work is offered");
    assert_eq!(offer.tasks, 1);
    assert_eq!(
        a.accounts.handle(&Request::Merge { accept: true }),
        Outcome::Done
    );
    assert_eq!(a.titles(), vec!["Signed-out draft".to_string()]);
    a.accounts.step();
    let sync = a.accounts.view().sync;
    assert_eq!((sync.state, sync.pending), (SyncStatus::Synced, 0));
    assert!(sync.merge_offer.is_none(), "offered once");

    // The same person on another computer gets the moved work.
    let b = computer(temp_base("signin-b"), Some(&f.issuer), Some(&f.sync));
    sign_in(&b);
    b.accounts.step();
    assert_eq!(b.titles(), vec!["Signed-out draft".to_string()]);

    // Reopening the app keeps the account signed in on its profile.
    drop(a.accounts);
    let (s, dir) = crate::account::session::Session::load(
        a.base.clone(),
        crate::account::auth::AuthConfig::parse(Some(f.issuer.clone()), Some("c".into()), None),
        Box::new(super::support::Keychain(a.keychain.clone())),
        Box::new(|_| Ok(())),
    );
    assert_eq!(s.view().status, AuthStatus::SignedIn);
    assert_eq!(dir, account_profile(&a.base, "user_ana"));
}

#[test]
fn signing_out_asks_first_while_changes_wait_and_keeps_the_copy_apart() {
    let f = fixture();
    let a = computer(temp_base("signout"), Some(&f.issuer), Some(&f.sync));
    sign_in(&a);
    a.accounts.step();
    a.add("Ana's unsynced to-do");

    assert_eq!(
        a.accounts.handle(&Request::SignOut {
            confirmed_pending: None
        }),
        Outcome::Confirm { pending: 1 }
    );
    assert_eq!(a.accounts.session().view().status, AuthStatus::SignedIn);

    assert_eq!(
        a.accounts.handle(&Request::SignOut {
            confirmed_pending: Some(1)
        }),
        Outcome::Done
    );
    let view = a.accounts.view();
    assert_eq!(view.auth.status, AuthStatus::SignedOut);
    assert_eq!(
        view.auth.message.as_deref(),
        Some(
            "Signed out. This account's to-dos stay on this computer, separate from other accounts, for when you sign in again."
        )
    );
    assert!(a.titles().is_empty(), "back on the signed-out profile");
    assert_eq!(
        a.gate.switches.lock().unwrap().last(),
        Some(&local_profile(&a.base))
    );
    assert_eq!(a.keychain.load("user_ana").unwrap(), None);
    assert!(!a.base.join("session.json").exists());
    assert!(database(&account_profile(&a.base, "user_ana")).exists());
    assert_eq!(
        a.calendar.0.lock().unwrap().len(),
        1,
        "Calendar forgot first"
    );

    sign_in(&a);
    assert_eq!(a.titles(), vec!["Ana's unsynced to-do".to_string()]);
}

#[test]
fn deleting_this_computers_copy_is_confirmed_against_a_fresh_count() {
    let f = fixture();
    let a = computer(temp_base("delete-copy"), Some(&f.issuer), Some(&f.sync));
    sign_in(&a);
    a.accounts.step();
    a.add("First");
    let ask = |n: Option<i64>| {
        a.accounts.handle(&Request::DeleteCopy {
            confirmed_pending: n,
        })
    };
    assert_eq!(ask(None), Outcome::Confirm { pending: 1 });
    a.add("Second, after the question");
    assert_eq!(
        ask(Some(1)),
        Outcome::Confirm { pending: 2 },
        "a stale count deletes nothing and asks again"
    );
    let dir = account_profile(&a.base, "user_ana");
    assert!(database(&dir).exists());
    assert_eq!(a.accounts.session().view().status, AuthStatus::SignedIn);

    assert_eq!(ask(Some(2)), Outcome::Done);
    assert!(!dir.exists());
    let view = a.accounts.view();
    assert_eq!(view.auth.status, AuthStatus::SignedOut);
    assert_eq!(
        view.auth.message.as_deref(),
        Some("Signed out. This account's data was deleted from this computer.")
    );
    assert_eq!(a.keychain.load("user_ana").unwrap(), None);
}

#[test]
fn work_moved_in_after_the_deletion_was_confirmed_stops_it_and_stays() {
    let f = fixture();
    let a = computer(
        temp_base("delete-copy-merge"),
        Some(&f.issuer),
        Some(&f.sync),
    );
    a.add("Signed-out draft");
    sign_in(&a);
    a.accounts.step();
    assert!(a.accounts.view().sync.merge_offer.is_some());
    let ask = |n: Option<i64>| {
        a.accounts.handle(&Request::DeleteCopy {
            confirmed_pending: n,
        })
    };
    assert_eq!(ask(None), Outcome::Confirm { pending: 0 });

    // The person accepts the move just as the confirmed deletion starts.
    let other = a.accounts.clone();
    *a.gate.meanwhile.lock().unwrap() = Some(Box::new(move || {
        assert_eq!(
            other.handle(&Request::Merge { accept: true }),
            Outcome::Done
        );
    }));
    assert_eq!(
        ask(Some(0)),
        Outcome::Failed(
            "Something changed on this computer since you confirmed. Review and confirm again. Nothing was deleted."
                .into()
        )
    );
    assert!(database(&account_profile(&a.base, "user_ana")).exists());
    let view = a.accounts.view();
    assert_eq!(view.auth.status, AuthStatus::SignedIn);
    assert_eq!(view.sync.pending, 1, "the moved draft waits to sync");
    assert!(a.keychain.load("user_ana").unwrap().is_some());
}

#[test]
fn a_late_browser_failure_from_a_cancelled_sign_in_leaves_the_new_one_waiting() {
    let f = fixture();
    let a = computer(temp_base("late-browser"), Some(&f.issuer), Some(&f.sync));
    a.browser.1.store(true, Ordering::SeqCst);
    a.accounts.handle(&Request::SignIn(AuthMode::SignIn));
    until("the browser opened", || {
        a.browser.0.lock().unwrap().len() == 1
    });
    let first = a.accounts.session().generation();
    a.accounts.handle(&Request::Cancel);
    a.accounts.handle(&Request::SignIn(AuthMode::Register));
    until("the browser opened again", || {
        a.browser.0.lock().unwrap().len() == 2
    });

    a.accounts.browser_failed(first, "no default browser");
    let view = a.accounts.view();
    assert_eq!(
        view.auth.status,
        AuthStatus::Pending,
        "the new sign-in still waits"
    );
    assert_eq!(view.auth.mode, Some(AuthMode::Register));

    let second = a.accounts.session().generation();
    a.accounts.browser_failed(second, "no default browser");
    let view = a.accounts.view();
    assert_eq!(view.auth.status, AuthStatus::SignedOut);
    assert!(
        view.auth
            .message
            .as_deref()
            .is_some_and(|m| m.contains("couldn't open the browser (no default browser)"))
    );
    assert!(
        !a.accounts.session().is_current(second),
        "the failed flow is over"
    );

    // Finishing that page in the browser anyway signs nothing in.
    let url = a.browser.0.lock().unwrap()[1].clone();
    let _ = ureq::get(&url).call();
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert_eq!(a.accounts.session().view().status, AuthStatus::SignedOut);
    assert_eq!(a.keychain.load("user_ana").unwrap(), None);
    assert!(a.gate.switches.lock().unwrap().is_empty());
}

#[test]
fn a_browser_failure_after_the_sign_in_finished_changes_nothing() {
    let f = fixture();
    let a = computer(temp_base("browser-after"), Some(&f.issuer), Some(&f.sync));
    sign_in(&a);
    let flow = a.accounts.session().generation();
    a.accounts.browser_failed(flow, "no default browser");
    assert_eq!(a.accounts.session().view().status, AuthStatus::SignedIn);
    assert!(a.accounts.session().is_current(flow));
}

#[test]
fn deleting_the_account_removes_it_from_the_service_and_this_computer() {
    let f = fixture();
    let a = computer(temp_base("delete-a"), Some(&f.issuer), Some(&f.sync));
    sign_in(&a);
    a.add("Synced plan");
    a.accounts.step();
    let b = computer(temp_base("delete-b"), Some(&f.issuer), Some(&f.sync));
    sign_in(&b);
    b.accounts.step();
    assert_eq!(b.titles(), vec!["Synced plan".to_string()]);

    let ask = |n: Option<i64>| {
        b.accounts.handle(&Request::DeleteAccount {
            confirmed_pending: n,
        })
    };
    assert_eq!(ask(None), Outcome::Confirm { pending: 0 });
    b.add("Added while confirming");
    assert_eq!(
        ask(Some(0)),
        Outcome::Failed(
            "Something changed on this computer since you confirmed. Review and confirm again. Nothing was deleted."
                .into()
        )
    );
    a.accounts.handle(&Request::SyncNow);
    a.accounts.step();
    assert_ne!(a.accounts.view().sync.state, SyncStatus::Deleted);

    b.accounts.handle(&Request::SyncNow);
    b.accounts.step();
    assert_eq!(ask(Some(0)), Outcome::Done);
    let view = b.accounts.view();
    assert_eq!(view.auth.status, AuthStatus::SignedOut);
    assert!(
        view.auth
            .message
            .as_deref()
            .unwrap()
            .starts_with("Your account's data was deleted from the sync service and this computer, and you're signed out.")
    );
    assert!(!account_profile(&b.base, "user_ana").exists());

    // The other computer learns the account is gone and keeps its copy.
    a.accounts.handle(&Request::SyncNow);
    a.accounts.step();
    assert_eq!(a.accounts.view().sync.state, SyncStatus::Deleted);
    assert_eq!(a.titles(), vec!["Synced plan".to_string()]);
}

#[test]
fn the_account_cant_change_during_a_focus() {
    let f = fixture();
    let a = computer(temp_base("focus"), Some(&f.issuer), Some(&f.sync));
    a.gate
        .engine
        .lock()
        .unwrap()
        .start_focus(wall(), None)
        .unwrap();
    assert_eq!(
        a.accounts.handle(&Request::SignIn(AuthMode::Register)),
        Outcome::Failed("Finish or stop the focus first, then switch accounts.".into())
    );
    assert_eq!(a.accounts.session().view().status, AuthStatus::SignedOut);
    assert!(a.browser.0.lock().unwrap().is_empty());
}

#[test]
fn a_cancelled_sign_in_stores_nothing_and_opens_nothing() {
    let f = fixture();
    let a = computer(temp_base("cancel"), Some(&f.issuer), Some(&f.sync));
    a.browser.1.store(true, Ordering::SeqCst);
    a.accounts.handle(&Request::SignIn(AuthMode::SignIn));
    until("the browser opened", || {
        !a.browser.0.lock().unwrap().is_empty()
    });
    assert_eq!(a.accounts.session().view().status, AuthStatus::Pending);
    a.accounts.handle(&Request::Cancel);
    let view = a.accounts.view();
    assert_eq!(view.auth.status, AuthStatus::SignedOut);
    assert_eq!(view.auth.message.as_deref(), Some("Sign-in cancelled."));
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(a.accounts.session().view().status, AuthStatus::SignedOut);
    assert!(a.gate.switches.lock().unwrap().is_empty());
    assert_eq!(a.keychain.load("user_ana").unwrap(), None);
}

#[test]
fn without_sign_in_or_sync_set_up_it_says_so_and_export_still_saves() {
    let a = computer(temp_base("unconfigured"), None, None);
    a.add("Local only");
    let view = a.accounts.view();
    assert_eq!(view.auth.status, AuthStatus::Unconfigured);
    assert_eq!(
        view.auth.message.as_deref(),
        Some(
            "Sign-in isn't set up in this build yet. It needs a Clerk instance (issuer URL and OAuth client id)."
        )
    );
    assert_eq!(view.sync.state, SyncStatus::Off);
    assert_eq!(
        a.accounts.handle(&Request::SignIn(AuthMode::SignIn)),
        Outcome::Done
    );
    assert!(a.browser.0.lock().unwrap().is_empty());

    let Outcome::Exported(saved) = a.accounts.handle(&Request::Export(ExportFormat::Json)) else {
        panic!("export saved");
    };
    assert_eq!(saved.folder, a.base.join("Downloads").display().to_string());
    let json = std::fs::read_to_string(a.base.join("Downloads").join(&saved.file_name)).unwrap();
    assert!(json.contains("Local only"));
    assert!(!json.contains("token"), "no sign-in details");
}

#[test]
fn a_request_run_off_the_window_answers_with_the_new_view_then_the_reply() {
    let a = computer(temp_base("run"), None, None);
    a.accounts.run(Request::Export(ExportFormat::Csv));
    until("the reply", || a.updates.lock().unwrap().len() >= 2);
    let u = a.updates.lock().unwrap().clone();
    assert!(matches!(u[0], AccountUpdate::View(_)));
    assert!(matches!(
        &u[1],
        AccountUpdate::Reply {
            request: Request::Export(ExportFormat::Csv),
            outcome: Outcome::Exported(_)
        }
    ));
}

const MIN: i64 = 60_000;

/// The clock reads `at`, then the sync worker takes one step after a press of Sync now.
fn sync_now_at(c: &Computer, at: i64) {
    c.gate.clock.store(at, Ordering::SeqCst);
    c.accounts.handle(&Request::SyncNow);
    c.accounts.step();
}

fn last_sync(c: &Computer) -> Option<i64> {
    c.accounts.view().sync.last_synced_at
}

#[test]
fn the_last_sync_time_moves_only_when_the_server_answers() {
    let f = fixture();
    let start = wall();
    let a = computer(temp_base("last-sync"), Some(&f.issuer), Some(&f.sync));
    sign_in(&a);
    assert_eq!(last_sync(&a), None, "nothing has reached the server yet");

    sync_now_at(&a, start);
    assert_eq!(last_sync(&a), Some(start));
    sync_now_at(&a, start + MIN);
    assert_eq!(last_sync(&a), Some(start + MIN), "Sync now updates it");

    // An edit that turns out to have nothing to upload, before the next check is due.
    let db = store::open(&database(&account_profile(&a.base, "user_ana"))).unwrap();
    db.execute(
        "INSERT INTO sync_dirty VALUES ('session', 'never-finished', 'core', ?1)",
        [start],
    )
    .unwrap();
    a.gate.clock.store(start + MIN + 10_000, Ordering::SeqCst);
    a.accounts.step();
    assert_eq!(a.accounts.view().sync.pending, 0, "the queue emptied");
    assert_eq!(
        last_sync(&a),
        Some(start + MIN),
        "no server contact, no new time"
    );

    // The server goes away with work waiting: the failure shows and the time stays.
    drop(f);
    a.add("Written offline");
    sync_now_at(&a, start + 5 * MIN);
    let sync = a.accounts.view().sync;
    assert_eq!((sync.state, sync.pending), (SyncStatus::Offline, 1));
    assert_eq!(sync.last_synced_at, Some(start + MIN));
}

#[test]
fn the_last_sync_time_survives_reopening_the_app_offline() {
    let f = fixture();
    let start = wall();
    let a = computer(
        temp_base("last-sync-reopen"),
        Some(&f.issuer),
        Some(&f.sync),
    );
    sign_in(&a);
    sync_now_at(&a, start);
    let (issuer, sync) = (f.issuer.clone(), f.sync.clone());
    drop(f);

    let a = reopened(a, &issuer, &sync);
    sync_now_at(&a, start + 30 * MIN);
    let view = a.accounts.view();
    assert_eq!(view.auth.status, AuthStatus::SignedIn);
    assert_eq!(view.sync.state, SyncStatus::Offline);
    assert_eq!(view.sync.last_synced_at, Some(start));
}

#[test]
fn another_account_never_shows_this_accounts_last_sync_time() {
    let f = fixture();
    let start = wall();
    let c = computer(
        temp_base("last-sync-switch"),
        Some(&f.issuer),
        Some(&f.sync),
    );
    sign_in(&c);
    sync_now_at(&c, start);

    // Ben signs in before the sync worker has caught up with the switch.
    f.next_person("user_ben", "ben@example.com");
    c.accounts.sign_out(false).unwrap();
    sign_in(&c);
    let ben = c.accounts.view();
    assert_eq!(
        ben.auth.account.and_then(|a| a.email).as_deref(),
        Some("ben@example.com")
    );
    assert_eq!(ben.sync.last_synced_at, None);
    assert_ne!(ben.sync.state, SyncStatus::Synced);
    sync_now_at(&c, start + 10 * MIN);
    assert_eq!(last_sync(&c), Some(start + 10 * MIN));

    // Back to Ana with the server gone: her own time, not Ben's.
    f.next_person("user_ana", "ana@example.com");
    c.accounts.sign_out(false).unwrap();
    sign_in(&c);
    drop(f);
    sync_now_at(&c, start + 20 * MIN);
    assert_eq!(last_sync(&c), Some(start));
}

#[test]
fn a_profile_that_belongs_to_another_account_never_lends_its_last_sync_time() {
    let f = fixture();
    let start = wall();
    let c = computer(temp_base("last-sync-owner"), Some(&f.issuer), Some(&f.sync));
    sign_in(&c);
    sync_now_at(&c, start);
    f.next_person("user_ben", "ben@example.com");
    c.accounts.sign_out(false).unwrap();

    // Ana's copy ends up where Ben's belongs, as after a mistaken restore from a backup.
    let ben = account_profile(&c.base, "user_ben");
    std::fs::create_dir_all(&ben).unwrap();
    for file in std::fs::read_dir(account_profile(&c.base, "user_ana")).unwrap() {
        let file = file.unwrap();
        std::fs::copy(file.path(), ben.join(file.file_name())).unwrap();
    }
    sign_in(&c);
    sync_now_at(&c, start + MIN);
    let sync = c.accounts.view().sync;
    assert_eq!(sync.state, SyncStatus::Error);
    assert_eq!(sync.last_synced_at, None);
}

#[test]
fn a_sync_still_counts_when_its_time_cant_be_saved() {
    let f = fixture();
    let start = wall();
    let a = computer(
        temp_base("last-sync-unsaved"),
        Some(&f.issuer),
        Some(&f.sync),
    );
    sign_in(&a);
    let db = store::open(&database(&account_profile(&a.base, "user_ana"))).unwrap();
    db.execute_batch(
        "CREATE TRIGGER refuse BEFORE INSERT ON meta WHEN new.key = 'last_synced_at'
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )
    .unwrap();
    sync_now_at(&a, start);
    let sync = a.accounts.view().sync;
    assert_eq!(sync.state, SyncStatus::Synced);
    assert_eq!(sync.last_synced_at, Some(start));
}
