//! What a person sees and does with Calendar in the native window, driven headless: Today's
//! Up next strip, its Google Calendar panel and Scene's meeting line, over the real
//! [`Calendar`] against the local Google stand-in (never Google itself). Expected words come
//! from main's `src/views/Calendar.tsx`, `src/lib/calendar.ts` and the Calendar spec rules
//! (P16 read-only, P19 what counts, P20 belongs to the account, US-133 Scene hint).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use chrono::{Local, TimeZone};
use rune::{Color, Cx, El, Env, Runtime, col, row};
use url::Url;

use super::oauth::TokenStore;
use super::tests::{Fake, H, Shared, config, event, fake, profile, tempdir};
use super::{Calendar, CalendarState, Host, on_window_focus, store};

const MIN: i64 = 60_000;

struct App {
    cal: CalendarState,
    clock: Arc<AtomicI64>,
}

impl Host for App {
    fn calendar(&self) -> &CalendarState {
        &self.cal
    }
    fn calendar_mut(&mut self) -> &mut CalendarState {
        &mut self.cal
    }
    fn now_ms(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }
}

fn view(s: &App, cx: &mut Cx<App>) -> El {
    let ui = wt_ui::Ui::install(cx);
    let mut layer = Vec::new();
    let mut page = col().w_full().h_full().px(24.0).py(24.0);
    match super::up_next(s, &ui, &mut layer) {
        Some(super::UpNext::Quiet(trigger)) => {
            page = page.child(row().w_full().justify_end().child(trigger))
        }
        Some(super::UpNext::Strip(strip)) => page = page.child(strip),
        None => {}
    }
    if let Some(hint) = super::meeting_hint(s, Color::BLACK) {
        page = page.child(hint);
    }
    wt_ui::with_layer(page, layer)
}

/// 2026-12-17 `h`:`m` local time, a Thursday.
fn at(h: u32, m: u32) -> i64 {
    Local
        .with_ymd_and_hms(2026, 12, 17, h, m, 0)
        .earliest()
        .unwrap()
        .timestamp_millis()
}

struct World {
    f: Fake,
    store: Shared,
    clock: Arc<AtomicI64>,
    live: Calendar,
    _dir: tempdir::Dir,
    ana: PathBuf,
    budi: PathBuf,
}

fn world() -> World {
    let f = fake();
    let store = Shared::default();
    let clock = Arc::new(AtomicI64::new(at(9, 0)));
    let c = clock.clone();
    let live = Calendar::new(
        Ok(config(&f)),
        Box::new(store.clone()),
        Arc::new(move || c.load(Ordering::SeqCst)),
    );
    let (dir, ana) = profile("acct-user_ana-x");
    let budi = ana.parent().unwrap().join("acct-user_budi-y");
    std::fs::create_dir_all(&budi).unwrap();
    World {
        f,
        store,
        clock,
        live,
        _dir: dir,
        ana,
        budi,
    }
}

fn window(w: &World) -> Runtime<App> {
    let app = App {
        cal: CalendarState::new(w.live.clone()),
        clock: w.clock.clone(),
    };
    let mut rt = Runtime::new(app, view, (1000.0, 640.0), Env::new(false, 1.0));
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<App>) {
    super::sync(&mut rt.state.cal);
    rt.frame(1.0 / 60.0);
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

/// Waits (as the window's poll would) until a worker thread's change reaches the view.
fn until(rt: &mut Runtime<App>, what: &str, done: impl Fn(&App) -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        settle(rt);
        if done(&rt.state) {
            return;
        }
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn click(rt: &mut Runtime<App>, role: &str, name: &str) {
    rt.find_by_role(role, name)
        .unwrap_or_else(|e| panic!("no {role} {name:?} on screen: {e:?}"));
    rt.click_by_role(role, name);
    settle(rt);
}

/// Presses the control keyed `key`: the panel's Connect shares its name with the trigger, as
/// in main.
fn press(rt: &mut Runtime<App>, key: &str) {
    rt.click(key);
    settle(rt);
}

fn shown(rt: &Runtime<App>, role: &str, name: &str) -> bool {
    rt.find_by_role(role, name).is_ok_and(|e| !e.exiting)
}

fn texts(rt: &Runtime<App>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.opacity > 0.0)
        .filter_map(|e| e.text)
        .collect()
}

fn says(rt: &Runtime<App>, words: &str) -> bool {
    texts(rt).iter().any(|t| t == words)
}

fn says_part(rt: &Runtime<App>, part: &str) -> bool {
    texts(rt).iter().any(|t| t.contains(part))
}

fn focused_name(rt: &Runtime<App>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.focused)
        .and_then(|e| e.accessible_name.or(e.label).or(e.key))
}

fn status(rt: &Runtime<App>) -> &'static str {
    rt.state.cal.view().map(|v| v.status).unwrap_or("none")
}

/// Plays the browser: opens the consent URL the app asked to open and follows the stand-in's
/// redirect back to the app's loopback listener.
fn browser(url: &str) {
    let url = url.to_owned();
    std::thread::spawn(move || {
        let _ = ureq::get(&url).call();
    });
}

fn api_calls(f: &Fake) -> Vec<String> {
    f.g.lock()
        .unwrap()
        .log
        .iter()
        .filter(|l| l.contains("/calendar/"))
        .cloned()
        .collect()
}

/// Signs in as Ana and connects her Google Calendar through the panel, the way a person does.
fn connect_through_panel(rt: &mut Runtime<App>, w: &World) {
    click(rt, "button", "Connect Google Calendar");
    press(rt, "calendar/connect");
    let urls = rt.take_url_requests();
    assert_eq!(urls.len(), 1, "one browser window opens");
    browser(&urls[0]);
    let ana = w.ana.clone();
    until(rt, "meetings after connecting", move |s| {
        s.cal.live().profile().as_deref() == Some(ana.as_path())
            && s.cal
                .view()
                .is_some_and(|v| v.status == "connected" && v.fetched_at_ms.is_some())
    });
}

fn standup_and_review(w: &World) {
    w.f.g.lock().unwrap().events = vec![
        event(
            "m1",
            "Standup",
            at(10, 0),
            at(10, 15),
            serde_json::json!({}),
        ),
        event(
            "m2",
            "Design review",
            at(14, 0),
            at(14, 30),
            serde_json::json!({"colorId": "7"}),
        ),
    ];
}

#[test]
fn signed_out_there_is_nothing_to_connect_and_google_is_never_called() {
    let w = world();
    let mut rt = window(&w);
    assert_eq!(status(&rt), "signedOut");
    assert!(!says(&rt, "UP NEXT"));
    click(&mut rt, "button", "Google Calendar settings");
    assert!(says(&rt, super::copy::SIGNED_OUT_NOTE));
    assert!(says(&rt, "Sign in to connect Google Calendar"));
    assert!(!shown(&rt, "button", "Connect Google Calendar"));
    on_window_focus(&mut rt.state, true);
    std::thread::sleep(Duration::from_millis(200));
    assert!(w.f.g.lock().unwrap().log.is_empty(), "no call to Google");
}

#[test]
fn a_build_without_a_client_id_says_so_and_cannot_connect() {
    let e = super::CalendarConfig::parse(None, None, None, false).unwrap_err();
    let clock = Arc::new(AtomicI64::new(at(9, 0)));
    let c = clock.clone();
    let live = Calendar::new(
        Err(e),
        Box::new(Shared::default()),
        Arc::new(move || c.load(Ordering::SeqCst)),
    );
    let (_d, p) = profile("acct-user_ana-x");
    live.set_profile(Some(p));
    let app = App {
        cal: CalendarState::new(live),
        clock,
    };
    let mut rt = Runtime::new(app, view, (1000.0, 640.0), Env::new(false, 1.0));
    settle(&mut rt);
    click(&mut rt, "button", "Google Calendar settings");
    assert!(says(
        &rt,
        "Calendar isn't set up in this build yet. It needs a Google OAuth client id."
    ));
    let connect = rt
        .find_by_role("button", "Connect Google Calendar")
        .unwrap();
    assert!(connect.disabled, "Connect is shown but can't be pressed");
}

#[test]
fn connecting_through_the_panel_lists_upcoming_meetings_read_only_and_disconnect_forgets_them() {
    let w = world();
    standup_and_review(&w);
    let mut rt = window(&w);
    rt.state.cal.set_profile(Some(w.ana.clone()));
    settle(&mut rt);
    assert_eq!(status(&rt), "notConnected");
    assert!(
        shown(&rt, "button", "Connect Google Calendar"),
        "the trigger offers it"
    );

    click(&mut rt, "button", "Connect Google Calendar");
    assert!(says(&rt, super::copy::OFFER_NOTE));
    press(&mut rt, "calendar/connect");
    assert_eq!(status(&rt), "pending");
    assert!(says(&rt, "Waiting for Google in your browser\u{2026}"));
    assert!(says(&rt, super::copy::PENDING_NOTE));
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Cancel"),
        "focus stays in the panel"
    );
    let urls = rt.take_url_requests();
    assert_eq!(urls.len(), 1);
    let q: std::collections::HashMap<String, String> = Url::parse(&urls[0])
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect();
    assert_eq!(
        q["scope"],
        "openid email https://www.googleapis.com/auth/calendar.events.owned.readonly"
    );
    assert_eq!(q["code_challenge_method"], "S256");

    browser(&urls[0]);
    until(&mut rt, "meetings", |s| {
        s.cal.view().is_some_and(|v| v.fetched_at_ms.is_some())
    });
    assert!(says(&rt, "UP NEXT"));
    assert!(says(&rt, "10:00\u{2013}10:15 \u{b7} Standup"));
    assert!(says(&rt, "14:00\u{2013}14:30 \u{b7} Design review"));
    assert!(says(&rt, "Google Calendar \u{b7} read-only"));
    assert!(says(
        &rt,
        "Showing meetings from ana.work@example.com, read-only. Work Time checks every 5 minutes and when you come back to it, and never changes your calendar."
    ));
    let key = store::token_key(&w.ana);
    assert!(
        w.store.load(&key).unwrap().is_some(),
        "the grant is kept in the credential store"
    );
    let shown_words = texts(&rt).join("\n");
    assert!(
        !shown_words.contains("ya29") && !shown_words.contains("1//rt"),
        "no token on screen"
    );
    let calls = api_calls(&w.f);
    assert!(
        !calls.is_empty() && calls.iter().all(|l| l.starts_with("GET ")),
        "{calls:?}"
    );

    click(&mut rt, "button", "Disconnect");
    assert_eq!(status(&rt), "notConnected");
    assert!(!says(&rt, "UP NEXT") && !says_part(&rt, "Standup"));
    assert!(says_part(
        &rt,
        "Disconnected. Work Time stopped reading your calendar"
    ));
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Connect Google Calendar")
    );
    assert!(
        w.store.load(&key).unwrap().is_none(),
        "the grant left the credential store"
    );
    assert!(store::read_cache(&w.ana).is_none() && store::read_connection(&w.ana).is_none());
}

#[test]
fn cancelling_while_the_browser_is_open_keeps_nothing_even_if_google_answers_later() {
    let w = world();
    let mut rt = window(&w);
    rt.state.cal.set_profile(Some(w.ana.clone()));
    settle(&mut rt);
    click(&mut rt, "button", "Connect Google Calendar");
    press(&mut rt, "calendar/connect");
    let urls = rt.take_url_requests();
    click(&mut rt, "button", "Cancel");
    assert_eq!(status(&rt), "notConnected");
    assert!(says(&rt, "Calendar connection cancelled."));
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Connect Google Calendar")
    );
    browser(&urls[0]);
    std::thread::sleep(Duration::from_millis(600));
    settle(&mut rt);
    assert_eq!(status(&rt), "notConnected");
    assert!(w.store.load(&store::token_key(&w.ana)).unwrap().is_none());
}

#[test]
fn declining_in_the_browser_says_so_and_keeps_nothing() {
    let w = world();
    w.f.g.lock().unwrap().deny = true;
    let mut rt = window(&w);
    rt.state.cal.set_profile(Some(w.ana.clone()));
    settle(&mut rt);
    click(&mut rt, "button", "Connect Google Calendar");
    press(&mut rt, "calendar/connect");
    let urls = rt.take_url_requests();
    browser(&urls[0]);
    until(&mut rt, "the decline", |s| {
        s.cal.view().is_some_and(|v| v.status == "notConnected")
    });
    assert!(says(
        &rt,
        "Calendar access was declined in the browser. Tasks and focus work as before."
    ));
    assert!(w.store.load(&store::token_key(&w.ana)).unwrap().is_none());
}

#[test]
fn the_strip_shows_four_meetings_tags_now_and_tomorrow_and_drops_ended_ones() {
    let w = world();
    w.f.g.lock().unwrap().events = vec![
        event("a", "Standup", at(8, 50), at(9, 10), serde_json::json!({})),
        event("b", "Pairing", at(10, 0), at(11, 0), serde_json::json!({})),
        event(
            "c",
            "Lunch talk",
            at(12, 0),
            at(13, 0),
            serde_json::json!({}),
        ),
        event(
            "d",
            "Design review",
            at(14, 0),
            at(14, 30),
            serde_json::json!({}),
        ),
        event("e", "Retro", at(16, 0), at(17, 0), serde_json::json!({})),
        event(
            "f",
            "Planning",
            at(9, 0) + 24 * H,
            at(10, 0) + 24 * H,
            serde_json::json!({}),
        ),
    ];
    let mut rt = window(&w);
    rt.state.cal.set_profile(Some(w.ana.clone()));
    settle(&mut rt);
    connect_through_panel(&mut rt, &w);
    rt.state.cal.panel_open = false;
    settle(&mut rt);
    assert!(says(&rt, "08:50\u{2013}09:10 \u{b7} Standup"));
    assert!(says(&rt, "now"));
    assert!(says(&rt, "+2 more later"));
    assert!(!says_part(&rt, "Retro"), "only four are listed");

    w.clock.store(at(15, 0), Ordering::SeqCst);
    settle(&mut rt);
    assert!(
        !says_part(&rt, "Standup") && !says_part(&rt, "Design review"),
        "ended meetings drop off"
    );
    assert!(says(&rt, "16:00\u{2013}17:00 \u{b7} Retro"));
    assert!(says(&rt, "09:00\u{2013}10:00 \u{b7} Planning"));
    assert!(says(&rt, "Tomorrow"));
    assert!(!says_part(&rt, "more later"));
}

#[test]
fn scene_hints_the_next_meeting_only_while_the_list_is_current() {
    let w = world();
    standup_and_review(&w);
    let mut rt = window(&w);
    assert!(!says_part(&rt, "Meeting at"), "nothing signed out");
    rt.state.cal.set_profile(Some(w.ana.clone()));
    settle(&mut rt);
    connect_through_panel(&mut rt, &w);
    assert!(says(&rt, "Meeting at 10:00"));

    w.clock.store(at(10, 20), Ordering::SeqCst);
    settle(&mut rt);
    assert!(
        says(&rt, "Meeting at 14:00"),
        "the next one that hasn't ended"
    );

    w.f.g.lock().unwrap().offline = true;
    w.clock.store(at(10, 21), Ordering::SeqCst);
    on_window_focus(&mut rt.state, true);
    until(&mut rt, "the stale mark", |s| {
        s.cal.view().is_some_and(|v| v.stale)
    });
    assert!(
        says(&rt, "as of 09:00"),
        "the list stays, marked with when it was read"
    );
    assert!(says(&rt, "14:00\u{2013}14:30 \u{b7} Design review"));
    assert!(
        !says_part(&rt, "Meeting at"),
        "an offline list is not hinted on Scene"
    );
    assert!(
        w.store.load(&store::token_key(&w.ana)).unwrap().is_some(),
        "offline is never a revoke"
    );
}

#[test]
fn access_removed_in_google_disconnects_only_calendar_and_says_why() {
    let w = world();
    standup_and_review(&w);
    let mut rt = window(&w);
    rt.state.cal.set_profile(Some(w.ana.clone()));
    settle(&mut rt);
    connect_through_panel(&mut rt, &w);
    rt.state.cal.panel_open = false;
    w.f.g.lock().unwrap().revoked_grant = true;
    w.clock.store(at(9, 6), Ordering::SeqCst);
    let before = rt.state.cal.live().revision();
    w.live.refresh(false);
    assert!(w.live.revision() > before);
    settle(&mut rt);
    assert_eq!(status(&rt), "notConnected");
    assert!(says(
        &rt,
        "Calendar access was removed in your Google Account, so Work Time stopped reading it. Connect again to see meetings."
    ));
    assert!(!says_part(&rt, "Standup"));
    assert!(w.store.load(&store::token_key(&w.ana)).unwrap().is_none());
}

#[test]
fn another_account_never_sees_the_previous_accounts_meetings() {
    let w = world();
    standup_and_review(&w);
    let mut rt = window(&w);
    rt.state.cal.set_profile(Some(w.ana.clone()));
    settle(&mut rt);
    connect_through_panel(&mut rt, &w);
    assert!(says_part(&rt, "Standup") && says(&rt, "Meeting at 10:00"));
    rt.state.cal.set_profile(Some(w.budi.clone()));
    settle(&mut rt);
    assert_eq!(status(&rt), "notConnected");
    assert!(!says_part(&rt, "Standup") && !says_part(&rt, "Meeting at"));
    assert!(!says_part(&rt, "ana.work"));
    rt.state.cal.set_profile(None);
    settle(&mut rt);
    assert_eq!(status(&rt), "signedOut");
    assert!(!says_part(&rt, "Standup"));
}

#[test]
fn coming_back_to_the_window_refreshes_at_most_every_30_seconds() {
    let w = world();
    standup_and_review(&w);
    let mut rt = window(&w);
    rt.state.cal.set_profile(Some(w.ana.clone()));
    settle(&mut rt);
    connect_through_panel(&mut rt, &w);
    let reads = || api_calls(&w.f).len();
    let first = reads();
    w.f.g.lock().unwrap().events.remove(0);
    w.clock.store(at(9, 0) + 10_000, Ordering::SeqCst);
    on_window_focus(&mut rt.state, true);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(reads(), first, "a focus within 30 s doesn't read again");
    w.clock.store(at(9, 0) + 31_000, Ordering::SeqCst);
    on_window_focus(&mut rt.state, true);
    until(&mut rt, "the refreshed list", |s| {
        s.cal.view().is_some_and(|v| v.meetings.len() == 1)
    });
    assert!(!says_part(&rt, "Standup"));
    assert!(says(&rt, "14:00\u{2013}14:30 \u{b7} Design review"));
}

#[test]
fn a_change_on_a_worker_thread_wakes_the_window() {
    let w = world();
    standup_and_review(&w);
    let wakes = Arc::new(AtomicU32::new(0));
    let n = wakes.clone();
    w.live.set_waker(Arc::new(move || {
        n.fetch_add(1, Ordering::SeqCst);
    }));
    let mut rt = window(&w);
    rt.state.cal.set_profile(Some(w.ana.clone()));
    let after_profile = wakes.load(Ordering::SeqCst);
    assert!(after_profile >= 1);
    settle(&mut rt);
    connect_through_panel(&mut rt, &w);
    assert!(
        wakes.load(Ordering::SeqCst) >= after_profile + 2,
        "connect and fetch each wake it"
    );
}

#[test]
fn the_refresher_reads_every_five_minutes_and_stops_on_quit() {
    let w = world();
    standup_and_review(&w);
    let mut rt = window(&w);
    rt.state.cal.set_profile(Some(w.ana.clone()));
    settle(&mut rt);
    connect_through_panel(&mut rt, &w);
    let first = api_calls(&w.f).len();
    let refresher = w.live.start_refresher();
    w.clock.store(at(9, 0) + 4 * MIN, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(1300));
    assert_eq!(api_calls(&w.f).len(), first, "not before 5 minutes");
    w.clock.store(at(9, 0) + 5 * MIN, Ordering::SeqCst);
    let end = Instant::now() + Duration::from_secs(5);
    while api_calls(&w.f).len() == first {
        assert!(Instant::now() < end, "the 5-minute refresh never ran");
        std::thread::sleep(Duration::from_millis(50));
    }
    w.live.stop();
    refresher.join().unwrap();
}

#[test]
fn a_browser_that_cannot_open_ends_the_connect_and_a_late_answer_keeps_nothing() {
    let w = world();
    let mut rt = window(&w);
    rt.state.cal.set_profile(Some(w.ana.clone()));
    settle(&mut rt);
    let c = w.live.begin_connect().unwrap().expect("a connect starts");
    let url = c.browser_url().to_string();
    let (generation, profile) = w.live.finish_in_background(c);
    settle(&mut rt);
    assert_eq!(status(&rt), "pending");
    w.live
        .browser_failed(generation, &profile, "no browser on this computer".into());
    settle(&mut rt);
    assert_eq!(status(&rt), "notConnected");
    assert!(says(
        &rt,
        "Couldn't reach Google: couldn't open the browser (no browser on this computer)"
    ));
    browser(&url);
    std::thread::sleep(Duration::from_millis(600));
    settle(&mut rt);
    assert_eq!(status(&rt), "notConnected");
    assert!(w.store.load(&store::token_key(&w.ana)).unwrap().is_none());
}

#[test]
fn a_refresh_that_started_signed_out_never_cancels_the_next_accounts_connect() {
    let f = fake();
    let gate = Arc::new(std::sync::Barrier::new(2));
    let g = gate.clone();
    let live = Calendar::new(
        Ok(config(&f)),
        Box::new(Shared::default()),
        Arc::new(move || {
            if std::thread::current().name() == Some("gated-refresh") {
                g.wait();
            }
            at(9, 0)
        }),
    );
    let (_d, ana) = profile("acct-user_ana-x");
    let worker = {
        let live = live.clone();
        std::thread::Builder::new()
            .name("gated-refresh".into())
            .spawn(move || live.refresh(true))
            .unwrap()
    };
    std::thread::sleep(Duration::from_millis(100));
    let (done_tx, done) = std::sync::mpsc::channel();
    let user = {
        let live = live.clone();
        std::thread::spawn(move || {
            live.set_profile(Some(ana));
            let c = live.begin_connect().unwrap().expect("a connect starts");
            let _ = done_tx.send(());
            c
        })
    };
    let _ = done.recv_timeout(Duration::from_millis(300));
    gate.wait();
    worker.join().unwrap();
    let _connecting = user.join().unwrap();
    let v = live.view();
    assert_eq!(
        v.status, "pending",
        "the connect is still waiting for the browser"
    );
    assert!(v.message.is_none());
}

#[test]
fn the_window_knows_when_the_list_next_changes_without_new_data() {
    let w = world();
    standup_and_review(&w);
    let mut rt = window(&w);
    assert_eq!(
        super::next_change(&rt.state.cal, at(9, 0)),
        None,
        "nothing shown, nothing to redraw"
    );
    rt.state.cal.set_profile(Some(w.ana.clone()));
    settle(&mut rt);
    connect_through_panel(&mut rt, &w);
    assert_eq!(
        super::next_change(&rt.state.cal, at(9, 0)),
        Some(at(10, 0)),
        "Standup starts"
    );
    assert_eq!(
        super::next_change(&rt.state.cal, at(10, 5)),
        Some(at(10, 15)),
        "Standup ends"
    );
    assert_eq!(
        super::next_change(&rt.state.cal, at(14, 10)),
        Some(at(14, 30))
    );
    assert_eq!(
        super::next_change(&rt.state.cal, at(14, 40)),
        None,
        "everything has ended"
    );
}
