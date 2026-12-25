//! Read-only Google Calendar meetings against a local stand-in for Google. The expected
//! outcomes come from the spec rules (P16, P19, P20, US-130), not from this implementation.
//! The keep-data sign-out cleanup case moves with sign-out to NAU-427.

use std::cell::Cell;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use url::Url;

use super::config::{CALENDAR_SCOPE, CalendarConfig, SCOPES};
use super::filter::{self, RawEvent};
use super::google;
use super::oauth::{MemoryStore, TokenStore, Tokens, pkce_challenge};
use super::service::{CalendarService, FetchOutcome};
use super::{CalendarError, store};
use crate::harness::consent_at_once;

const CLIENT: &str = "gcal_client_test";
pub(super) const H: i64 = 3_600_000;

#[derive(Default)]
pub(super) struct Google {
    pub(super) codes: HashMap<String, (String, String)>,
    pub(super) deny: bool,
    pub(super) scope: Option<String>,
    pub(super) access: String,
    pub(super) revoked_grant: bool,
    pub(super) offline: bool,
    pub(super) events: Vec<serde_json::Value>,
    pub(super) log: Vec<String>,
    pub(super) revoked: Vec<String>,
    pub(super) refreshes: u32,
    pub(super) paged: bool,
}

pub(super) struct Fake {
    pub(super) base: String,
    pub(super) g: Arc<Mutex<Google>>,
}

fn id_token(iss: &str, nonce: &str) -> String {
    let claims = serde_json::json!({
        "iss": iss, "sub": "g_1001", "aud": CLIENT, "exp": 4_102_444_800i64,
        "nonce": nonce, "email": "ana.work@example.com"
    });
    format!("e30.{}.sig", URL_SAFE_NO_PAD.encode(claims.to_string()))
}

pub(super) fn fake() -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let g = Arc::new(Mutex::new(Google {
        access: "ya29.first".into(),
        ..Google::default()
    }));
    let (iss, st) = (base.clone(), g.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let (mut len, mut bearer) = (0, String::new());
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                if h == "\r\n" || h.is_empty() {
                    break;
                }
                let lower = h.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                if lower.starts_with("authorization:") {
                    bearer = h["authorization:".len()..]
                        .trim()
                        .trim_start_matches("Bearer ")
                        .to_string();
                }
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            let form: HashMap<String, String> =
                url::form_urlencoded::parse(&body).into_owned().collect();
            let mut parts = line.split_whitespace();
            let method = parts.next().unwrap_or("").to_string();
            let target = parts.next().unwrap_or("/").to_string();
            let url = Url::parse(&format!("http://x{target}")).unwrap();
            let q: HashMap<String, String> = url.query_pairs().into_owned().collect();
            let mut g = st.lock().unwrap();
            g.log.push(format!("{method} {}", url.path()));
            let (status, json, location) = match url.path() {
                "/o/oauth2/v2/auth" => {
                    let redirect = q["redirect_uri"].clone();
                    let loc = if g.deny {
                        format!("{redirect}?error=access_denied&state={}", q["state"])
                    } else {
                        g.codes.insert(
                            "code_1".into(),
                            (q["code_challenge"].clone(), q["nonce"].clone()),
                        );
                        format!("{redirect}?code=code_1&state={}", q["state"])
                    };
                    (302, serde_json::json!({}), Some(loc))
                }
                "/token"
                    if form.get("grant_type").map(String::as_str) == Some("authorization_code") =>
                {
                    match g
                        .codes
                        .remove(form.get("code").map(String::as_str).unwrap_or(""))
                    {
                        Some((challenge, nonce))
                            if pkce_challenge(&form["code_verifier"]) == challenge
                                && form["client_id"] == CLIENT =>
                        {
                            let scope = g.scope.clone().unwrap_or_else(|| SCOPES.to_string());
                            (
                                200,
                                serde_json::json!({
                                    "access_token": g.access, "refresh_token": "1//rt", "expires_in": 3599,
                                    "scope": scope, "id_token": id_token(&iss, &nonce)
                                }),
                                None,
                            )
                        }
                        _ => (400, serde_json::json!({"error": "invalid_grant"}), None),
                    }
                }
                "/token" => {
                    if g.offline {
                        (503, serde_json::json!({}), None)
                    } else if g.revoked_grant {
                        (400, serde_json::json!({"error": "invalid_grant"}), None)
                    } else {
                        g.refreshes += 1;
                        g.access = format!("ya29.renewed{}", g.refreshes);
                        (
                            200,
                            serde_json::json!({"access_token": g.access, "expires_in": 3599, "scope": SCOPES}),
                            None,
                        )
                    }
                }
                "/revoke" => {
                    let t = form.get("token").cloned().unwrap_or_default();
                    g.revoked.push(t);
                    (200, serde_json::json!({}), None)
                }
                "/calendar/v3/calendars/primary/events" => {
                    if g.offline {
                        (503, serde_json::json!({}), None)
                    } else if g.revoked_grant || bearer != g.access {
                        (401, serde_json::json!({"error": {"code": 401}}), None)
                    } else {
                        let next = (g.paged && !q.contains_key("pageToken")).then_some("p2");
                        (
                            200,
                            serde_json::json!({"items": g.events, "nextPageToken": next}),
                            None,
                        )
                    }
                }
                _ => (404, serde_json::json!({}), None),
            };
            drop(g);
            let body = json.to_string();
            let loc = location
                .map(|l| format!("Location: {l}\r\n"))
                .unwrap_or_default();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\n{loc}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    Fake { base, g }
}

pub(super) fn config(f: &Fake) -> CalendarConfig {
    CalendarConfig::parse(Some(CLIENT.into()), None, Some(f.base.clone()), true).unwrap()
}

fn rfc(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn me() -> serde_json::Value {
    serde_json::json!({"email": "ana.work@example.com", "self": true, "responseStatus": "accepted"})
}

fn other() -> serde_json::Value {
    serde_json::json!({"email": "budi@example.com", "responseStatus": "accepted"})
}

pub(super) fn event(
    id: &str,
    title: &str,
    start: i64,
    end: i64,
    extra: serde_json::Value,
) -> serde_json::Value {
    let mut e = serde_json::json!({
        "id": id, "summary": title, "status": "confirmed", "eventType": "default",
        "start": {"dateTime": rfc(start)}, "end": {"dateTime": rfc(end)},
        "attendees": [me(), other()]
    });
    if let (Some(e), Some(x)) = (e.as_object_mut(), extra.as_object()) {
        for (k, v) in x {
            e.insert(k.clone(), v.clone());
        }
    }
    e
}

fn raw(v: &serde_json::Value) -> RawEvent {
    serde_json::from_value(v.clone()).unwrap()
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub(super) fn profile(name: &str) -> (tempdir::Dir, PathBuf) {
    let d = tempdir::Dir::new();
    let p = d.0.join("profiles").join(name);
    std::fs::create_dir_all(&p).unwrap();
    (d, p)
}

pub(super) mod tempdir {
    pub struct Dir(pub std::path::PathBuf);
    impl Dir {
        pub fn new() -> Self {
            let p = std::env::temp_dir()
                .join(format!("wt-cal-{}", super::super::oauth::random_token(9)));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// A store whose contents the test can inspect after handing it to the service.
#[derive(Clone, Default)]
pub(super) struct Shared(Arc<MemoryStore>);
impl TokenStore for Shared {
    fn save(&self, k: &str, t: &Tokens) -> Result<(), String> {
        self.0.save(k, t)
    }
    fn load(&self, k: &str) -> Result<Option<Tokens>, String> {
        self.0.load(k)
    }
    fn delete(&self, k: &str) -> Result<(), String> {
        self.0.delete(k)
    }
}

/// Plays the browser of a person who takes a moment: opens the authorize URL and follows
/// Google's redirect to the loopback while the app is already waiting.
fn browser(url: &Url) {
    let url = url.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        let _ = ureq::get(&url).call();
    });
}

const NEVER: &dyn Fn() -> bool = &|| false;

/// Connects with consent already given, for tests about what happens afterwards.
fn connect(svc: &CalendarService, cfg: &CalendarConfig, p: &Path) -> Result<(), CalendarError> {
    connect_with(svc, cfg, p, |url| consent_at_once(url.as_str()))
}

fn connect_with(
    svc: &CalendarService,
    cfg: &CalendarConfig,
    p: &Path,
    browser: impl Fn(&Url),
) -> Result<(), CalendarError> {
    let generation = svc.begin_connect(Some(p)).unwrap().unwrap();
    let pending = google::begin(cfg, None).unwrap();
    browser(&pending.browser_url);
    let result = pending
        .wait(NEVER, Duration::from_secs(5))
        .and_then(|code| google::exchange(cfg, &pending, &code, now()));
    svc.finish_connect(p, generation, result, now())
}

fn fetch(svc: &CalendarService, cfg: &CalendarConfig, p: &Path, t: i64) -> bool {
    let ticket = svc.begin_fetch(Some(p), t, true).expect("a fetch is due");
    let outcome = CalendarService::run_fetch(cfg, &ticket, t, &|| true);
    svc.complete_fetch(ticket, outcome, t)
}

fn setup() -> (Fake, CalendarConfig, Shared, CalendarService) {
    let f = fake();
    let cfg = config(&f);
    let store = Shared::default();
    let svc = CalendarService::new(Ok(cfg.clone()), Box::new(store.clone()));
    (f, cfg, store, svc)
}

#[test]
fn without_a_client_id_calendar_is_unavailable_and_cannot_connect() {
    let e = CalendarConfig::parse(None, None, None, true).unwrap_err();
    assert!(matches!(e, CalendarError::Unconfigured(_)));
    let svc = CalendarService::new(Err(e), Box::new(MemoryStore::default()));
    let (_d, p) = profile("local");
    let v = svc.view(Some(&p), now());
    assert_eq!(v.status, "unavailable");
    assert!(v.message.unwrap().contains("isn't set up"));
    assert!(svc.begin_connect(Some(&p)).is_err());
    assert!(svc.begin_fetch(Some(&p), now(), true).is_none());
}

#[test]
fn release_builds_only_talk_to_google_and_the_stand_in_must_be_local() {
    let release = CalendarConfig::parse(
        Some("c".into()),
        None,
        Some("http://127.0.0.1:9".into()),
        false,
    )
    .unwrap();
    assert_eq!(
        release.endpoints.token.as_str(),
        "https://oauth2.googleapis.com/token"
    );
    assert_eq!(
        release.endpoints.api.as_str(),
        "https://www.googleapis.com/calendar/v3/"
    );
    assert!(
        CalendarConfig::parse(
            Some("c".into()),
            None,
            Some("https://evil.example".into()),
            true
        )
        .is_err()
    );
    assert!(
        CalendarConfig::parse(
            Some("c".into()),
            None,
            Some("http://10.0.0.2:80".into()),
            true
        )
        .is_err()
    );
}

#[test]
fn connect_asks_only_for_a_read_only_calendar_scope_with_pkce() {
    let (_f, cfg, _s, _svc) = setup();
    let pending = google::begin(&cfg, None).unwrap();
    let q: HashMap<String, String> = pending.browser_url.query_pairs().into_owned().collect();
    let scopes: Vec<&str> = q["scope"].split(' ').collect();
    assert_eq!(scopes, ["openid", "email", CALENDAR_SCOPE]);
    assert!(
        scopes
            .iter()
            .all(|s| !s.contains("calendar") || s.ends_with(".readonly"))
    );
    assert_eq!(q["code_challenge_method"], "S256");
    assert_eq!(q["client_id"], CLIENT);
    assert!(q["redirect_uri"].starts_with("http://127.0.0.1:"));
    assert!(!q["state"].is_empty() && !q["nonce"].is_empty());
}

#[test]
fn p19_keeps_only_real_meetings() {
    let t = now();
    let s = t + H;
    let e = |id: &str, extra: serde_json::Value| raw(&event(id, id, s, s + H / 2, extra));
    let events = vec![
        e("meeting", serde_json::json!({})),
        e(
            "video-solo",
            serde_json::json!({"attendees": [me()], "hangoutLink": "https://meet.google.com/abc"}),
        ),
        e("focus", serde_json::json!({"eventType": "focusTime"})),
        e("ooo", serde_json::json!({"eventType": "outOfOffice"})),
        e("wl", serde_json::json!({"eventType": "workingLocation"})),
        e("solo", serde_json::json!({"attendees": [me()]})),
        e("no-attendees", serde_json::json!({"attendees": []})),
        e(
            "room-only",
            serde_json::json!({"attendees": [me(), {"email": "room@resource.calendar.google.com", "resource": true}]}),
        ),
        e("cancelled", serde_json::json!({"status": "cancelled"})),
        e(
            "declined",
            serde_json::json!({"attendees": [{"email": "a@x", "self": true, "responseStatus": "declined"}, other()]}),
        ),
        e(
            "all-day",
            serde_json::json!({"start": {"date": "2026-12-15"}, "end": {"date": "2026-12-16"}}),
        ),
        raw(&event(
            "ended",
            "ended",
            t - H,
            t - 1,
            serde_json::json!({}),
        )),
        raw(&serde_json::json!({"id": "broken"})),
    ];
    let kept: Vec<String> = filter::meetings(&events, t)
        .into_iter()
        .map(|m| m.meeting.id)
        .collect();
    assert_eq!(kept, ["meeting", "video-solo"]);
}

#[test]
fn connecting_stores_the_grant_and_shows_the_picked_google_email_without_tokens() {
    let (f, cfg, store, svc) = setup();
    let (_d, p) = profile("acct-user_ana-x");
    connect_with(&svc, &cfg, &p, browser).unwrap();
    let v = svc.view(Some(&p), now());
    assert_eq!(v.status, "connected");
    assert_eq!(v.email.as_deref(), Some("ana.work@example.com"));
    let json = serde_json::to_string(&v).unwrap();
    assert!(
        !json.contains("ya29") && !json.contains("1//rt"),
        "no token in the view"
    );
    assert!(store.load(&store::token_key(&p)).unwrap().is_some());
    assert!(
        !f.g.lock()
            .unwrap()
            .log
            .iter()
            .any(|l| l.contains("/calendar/")),
        "no read before a refresh"
    );
}

#[test]
fn declining_in_the_browser_stores_nothing() {
    let (f, cfg, store, svc) = setup();
    f.g.lock().unwrap().deny = true;
    let (_d, p) = profile("local");
    assert_eq!(
        connect_with(&svc, &cfg, &p, browser),
        Err(CalendarError::Denied)
    );
    let v = svc.view(Some(&p), now());
    assert_eq!(v.status, "notConnected");
    assert!(v.message.unwrap().contains("declined"));
    assert!(store.load(&store::token_key(&p)).unwrap().is_none());
}

#[test]
fn a_consent_without_the_calendar_permission_is_refused_and_revoked() {
    let (f, cfg, store, svc) = setup();
    f.g.lock().unwrap().scope = Some("openid email".into());
    let (_d, p) = profile("local");
    assert_eq!(
        connect_with(&svc, &cfg, &p, browser),
        Err(CalendarError::NotGranted)
    );
    assert_eq!(svc.view(Some(&p), now()).status, "notConnected");
    assert!(store.load(&store::token_key(&p)).unwrap().is_none());
    assert_eq!(f.g.lock().unwrap().revoked.len(), 1);
}

#[test]
fn a_fetch_shows_upcoming_meetings_and_only_ever_reads() {
    let (f, cfg, _s, svc) = setup();
    let (_d, p) = profile("local");
    connect(&svc, &cfg, &p).unwrap();
    let t = now();
    f.g.lock().unwrap().events = vec![
        event(
            "m2",
            "Design review",
            t + 3 * H,
            t + 3 * H + H / 2,
            serde_json::json!({"colorId": "7"}),
        ),
        event("m1", "Standup", t + H, t + H + H / 4, serde_json::json!({})),
        event(
            "f",
            "Focus",
            t + 2 * H,
            t + 3 * H,
            serde_json::json!({"eventType": "focusTime"}),
        ),
    ];
    assert!(fetch(&svc, &cfg, &p, t));
    let v = svc.view(Some(&p), t);
    let titles: Vec<&str> = v.meetings.iter().map(|m| m.title.as_str()).collect();
    assert_eq!(titles, ["Standup", "Design review"]);
    assert_eq!(v.meetings[1].color.as_deref(), Some("#039be5"));
    assert_eq!(v.fetched_at_ms, Some(t));
    let g = f.g.lock().unwrap();
    let api: Vec<&String> = g.log.iter().filter(|l| l.contains("/calendar/")).collect();
    assert!(
        !api.is_empty() && api.iter().all(|l| l.starts_with("GET ")),
        "{api:?}"
    );
}

#[test]
fn a_cancelled_meeting_disappears_on_the_next_refresh() {
    let (f, cfg, _s, svc) = setup();
    let (_d, p) = profile("local");
    connect(&svc, &cfg, &p).unwrap();
    let t = now();
    f.g.lock().unwrap().events = vec![event(
        "m",
        "Design review",
        t + H,
        t + 2 * H,
        serde_json::json!({}),
    )];
    assert!(fetch(&svc, &cfg, &p, t));
    assert_eq!(svc.view(Some(&p), t).meetings.len(), 1);
    f.g.lock().unwrap().events = vec![event(
        "m",
        "Design review",
        t + H,
        t + 2 * H,
        serde_json::json!({"status": "cancelled"}),
    )];
    assert!(
        svc.begin_fetch(Some(&p), t + 1000, false).is_none(),
        "the periodic refresh waits 5 minutes"
    );
    assert!(fetch(&svc, &cfg, &p, t + 5 * 60_000));
    assert!(svc.view(Some(&p), t + 5 * 60_000).meetings.is_empty());
}

#[test]
fn a_fetch_that_returns_after_disconnect_writes_nothing() {
    let (f, cfg, store, svc) = setup();
    let (_d, p) = profile("local");
    connect(&svc, &cfg, &p).unwrap();
    let t = now();
    f.g.lock().unwrap().events = vec![event(
        "m",
        "Design review",
        t + H,
        t + 2 * H,
        serde_json::json!({}),
    )];
    let ticket = svc.begin_fetch(Some(&p), t, true).unwrap();
    let outcome = CalendarService::run_fetch(&cfg, &ticket, t, &|| true);
    assert!(matches!(&outcome, FetchOutcome::Fetched { meetings, .. } if meetings.len() == 1));
    svc.disconnect(&p).unwrap();
    assert!(
        !svc.complete_fetch(ticket, outcome, t),
        "the late result is dropped"
    );
    let v = svc.view(Some(&p), t);
    assert_eq!(v.status, "notConnected");
    assert!(v.meetings.is_empty());
    assert!(store::read_cache(&p).is_none(), "the cache stays empty");
    assert!(store.load(&store::token_key(&p)).unwrap().is_none());
    assert!(v.message.unwrap().contains("stopped reading"));
}

#[test]
fn a_fetch_from_a_replaced_connection_never_lands() {
    let (f, cfg, _s, svc) = setup();
    let (_d, p) = profile("local");
    connect(&svc, &cfg, &p).unwrap();
    let t = now();
    f.g.lock().unwrap().events = vec![event(
        "old",
        "Old grant's meeting",
        t + H,
        t + 2 * H,
        serde_json::json!({}),
    )];
    let ticket = svc.begin_fetch(Some(&p), t, true).unwrap();
    let outcome = CalendarService::run_fetch(&cfg, &ticket, t, &|| true);
    svc.disconnect(&p).unwrap();
    connect(&svc, &cfg, &p).unwrap();
    assert!(
        !svc.complete_fetch(ticket, outcome, t),
        "the old fetch is dropped"
    );
    assert!(store::read_cache(&p).is_none());
    assert!(svc.view(Some(&p), t).meetings.is_empty());
}

#[test]
fn a_fetch_started_for_one_profile_never_writes_into_another() {
    let (f, cfg, store, svc) = setup();
    let (_d, a) = profile("acct-user_ana-x");
    let b = a.parent().unwrap().join("acct-user_budi-y");
    std::fs::create_dir_all(&b).unwrap();
    connect(&svc, &cfg, &a).unwrap();
    let t = now();
    f.g.lock().unwrap().events = vec![event(
        "m",
        "Ana's 1:1",
        t + H,
        t + 2 * H,
        serde_json::json!({}),
    )];
    let ticket = svc.begin_fetch(Some(&a), t, true).unwrap();
    let outcome = CalendarService::run_fetch(&cfg, &ticket, t, &|| true);
    let vb = svc.view(Some(&b), t);
    assert_eq!(vb.status, "notConnected", "B never sees A's connection");
    assert!(
        !svc.complete_fetch(ticket, outcome, t),
        "A's fetch is dropped after the switch"
    );
    assert!(store::read_cache(&a).is_none() && store::read_cache(&b).is_none());
    assert_ne!(store::token_key(&a), store::token_key(&b));
    assert!(store.load(&store::token_key(&b)).unwrap().is_none());
    assert!(
        svc.begin_fetch(Some(&b), t, true).is_none(),
        "B has nothing to fetch"
    );
}

#[test]
fn a_late_connect_for_a_previous_profile_is_dropped() {
    let (_f, cfg, store, svc) = setup();
    let (_d, a) = profile("acct-user_ana-x");
    let b = a.parent().unwrap().join("local");
    std::fs::create_dir_all(&b).unwrap();
    let generation = svc.begin_connect(Some(&a)).unwrap().unwrap();
    let pending = google::begin(&cfg, None).unwrap();
    browser(&pending.browser_url);
    let code = pending.wait(NEVER, Duration::from_secs(5)).unwrap();
    let result = google::exchange(&cfg, &pending, &code, now());
    let _ = svc.view(Some(&b), now());
    assert_eq!(
        svc.finish_connect(&a, generation, result, now()),
        Err(CalendarError::Cancelled)
    );
    assert!(store.load(&store::token_key(&a)).unwrap().is_none());
    assert!(store::read_connection(&a).is_none());
}

#[test]
fn access_removed_in_the_google_account_disconnects_only_calendar() {
    let (f, cfg, store, svc) = setup();
    let (_d, p) = profile("local");
    connect(&svc, &cfg, &p).unwrap();
    let t = now();
    f.g.lock().unwrap().events = vec![event(
        "m",
        "Design review",
        t + H,
        t + 2 * H,
        serde_json::json!({}),
    )];
    assert!(fetch(&svc, &cfg, &p, t));
    f.g.lock().unwrap().revoked_grant = true;
    assert!(fetch(&svc, &cfg, &p, t + 60_000));
    let v = svc.view(Some(&p), t + 60_000);
    assert_eq!(v.status, "notConnected");
    assert!(v.meetings.is_empty());
    assert!(
        v.message
            .unwrap()
            .contains("removed in your Google Account")
    );
    assert!(store.load(&store::token_key(&p)).unwrap().is_none());
    assert!(store::read_cache(&p).is_none());
}

#[test]
fn offline_keeps_the_last_list_marked_stale_and_never_counts_as_revoked() {
    let (f, cfg, store, svc) = setup();
    let (_d, p) = profile("local");
    connect(&svc, &cfg, &p).unwrap();
    let t = now();
    f.g.lock().unwrap().events = vec![event(
        "m",
        "Design review",
        t + H,
        t + 2 * H,
        serde_json::json!({}),
    )];
    assert!(fetch(&svc, &cfg, &p, t));
    f.g.lock().unwrap().offline = true;
    assert!(!fetch(&svc, &cfg, &p, t + 60_000));
    let v = svc.view(Some(&p), t + 60_000);
    assert_eq!(v.status, "connected");
    assert!(v.stale);
    assert_eq!(v.fetched_at_ms, Some(t));
    assert_eq!(v.meetings.len(), 1);
    assert!(store.load(&store::token_key(&p)).unwrap().is_some());
    f.g.lock().unwrap().offline = false;
    assert!(fetch(&svc, &cfg, &p, t + 120_000));
    assert!(!svc.view(Some(&p), t + 120_000).stale);
}

#[test]
fn an_expired_access_token_is_renewed_and_kept() {
    let (f, cfg, store, svc) = setup();
    let (_d, p) = profile("local");
    connect(&svc, &cfg, &p).unwrap();
    let t = now() + 2 * H;
    f.g.lock().unwrap().events = vec![event("m", "Later", t + H, t + 2 * H, serde_json::json!({}))];
    assert!(fetch(&svc, &cfg, &p, t));
    assert_eq!(f.g.lock().unwrap().refreshes, 1);
    let saved = store.load(&store::token_key(&p)).unwrap().unwrap();
    assert_eq!(saved.access_token, "ya29.renewed1");
    assert_eq!(saved.refresh_token.as_deref(), Some("1//rt"));
    assert_eq!(svc.view(Some(&p), t).meetings.len(), 1);
}

#[test]
fn sign_out_forgets_the_profiles_calendar_and_returns_the_grant_to_revoke() {
    let (f, cfg, store, svc) = setup();
    let (_d, a) = profile("acct-user_ana-x");
    connect(&svc, &cfg, &a).unwrap();
    let t = now();
    f.g.lock().unwrap().events = vec![event(
        "m",
        "Design review",
        t + H,
        t + 2 * H,
        serde_json::json!({}),
    )];
    assert!(fetch(&svc, &cfg, &a, t));
    let (tokens, _seq) = svc.forget(&a).unwrap().unwrap();
    google::revoke(&cfg, &tokens).unwrap();
    assert_eq!(f.g.lock().unwrap().revoked, ["1//rt"]);
    assert!(store.load(&store::token_key(&a)).unwrap().is_none());
    assert!(store::read_cache(&a).is_none() && store::read_connection(&a).is_none());
    assert_eq!(
        svc.view(Some(&a), t).status,
        "notConnected",
        "signing back in never reuses it"
    );
    assert!(svc.forget(&a).unwrap().is_none());
}

#[test]
fn ended_meetings_drop_off_the_cached_list() {
    let (f, cfg, _s, svc) = setup();
    let (_d, p) = profile("local");
    connect(&svc, &cfg, &p).unwrap();
    let t = now();
    f.g.lock().unwrap().events = vec![
        event(
            "a",
            "Soon over",
            t + 60_000,
            t + 10 * 60_000,
            serde_json::json!({}),
        ),
        event("b", "Later", t + H, t + 2 * H, serde_json::json!({})),
    ];
    assert!(fetch(&svc, &cfg, &p, t));
    let later: Vec<String> = svc
        .view(Some(&p), t + 11 * 60_000)
        .meetings
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(later, ["b"]);
}

#[test]
fn connect_and_refresh_are_idempotent() {
    let (_f, _cfg, _s, svc) = setup();
    let (_d, p) = profile("local");
    assert!(svc.begin_connect(Some(&p)).unwrap().is_some());
    assert!(
        svc.begin_connect(Some(&p)).unwrap().is_none(),
        "a second Connect joins the first"
    );
    svc.cancel();
    let v = svc.view(Some(&p), now());
    assert_eq!(v.status, "notConnected");
    assert!(v.message.unwrap().contains("cancelled"));
    svc.disconnect(&p).unwrap();
    svc.disconnect(&p).unwrap();
}

#[test]
fn p19_rejects_malformed_qualifiers() {
    let t = now();
    let s = t + H;
    let e = |id: &str, extra: serde_json::Value| raw(&event(id, id, s, s + H / 2, extra));
    let mut no_type = event("no-type", "no-type", s, s + H / 2, serde_json::json!({}));
    no_type.as_object_mut().unwrap().remove("eventType");
    let mut no_status = event(
        "no-status",
        "no-status",
        s,
        s + H / 2,
        serde_json::json!({}),
    );
    no_status.as_object_mut().unwrap().remove("status");
    let events = vec![
        e("ok", serde_json::json!({})),
        raw(&no_type),
        raw(&no_status),
        e(
            "empty-link",
            serde_json::json!({"attendees": [me()], "hangoutLink": "  "}),
        ),
        e(
            "http-link",
            serde_json::json!({"attendees": [me()], "hangoutLink": "http://meet.example"}),
        ),
        e(
            "empty-uri",
            serde_json::json!({"attendees": [me()], "conferenceData": {"entryPoints": [{"entryPointType": "video", "uri": ""}]}}),
        ),
        e(
            "empty-attendee",
            serde_json::json!({"attendees": [me(), {}]}),
        ),
        e(
            "conference-ok",
            serde_json::json!({"attendees": [me()], "conferenceData": {"entryPoints": [{"entryPointType": "video", "uri": "https://zoom.example/j/1"}]}}),
        ),
    ];
    let kept: Vec<String> = filter::meetings(&events, t)
        .into_iter()
        .map(|m| m.meeting.id)
        .collect();
    assert_eq!(kept, ["ok", "conference-ok"]);
}

#[test]
fn reading_the_cache_applies_p19_again() {
    let (_f, cfg, _s, svc) = setup();
    let (_d, p) = profile("acct-user_ana-x");
    connect(&svc, &cfg, &p).unwrap();
    let t = now();
    let m = |id: &str| filter::Meeting {
        id: id.into(),
        title: id.into(),
        start_ms: t + H,
        end_ms: t + 2 * H,
        color: None,
    };
    let facts = |event_type: &str, cancelled: bool, other: bool| filter::Facts {
        event_type: event_type.into(),
        cancelled,
        declined: false,
        other_attendee: other,
        video: false,
    };
    let cache = store::Cache {
        meetings: vec![
            filter::CachedMeeting {
                meeting: m("good"),
                facts: facts("default", false, true),
            },
            filter::CachedMeeting {
                meeting: m("focus"),
                facts: facts("focusTime", false, true),
            },
            filter::CachedMeeting {
                meeting: m("cancelled"),
                facts: facts("default", true, true),
            },
            filter::CachedMeeting {
                meeting: m("solo"),
                facts: facts("default", false, false),
            },
        ],
        fetched_at_ms: t,
    };
    store::write_cache(&p, &cache).unwrap();
    let ids: Vec<String> = svc
        .view(Some(&p), t)
        .meetings
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(ids, ["good"]);
    std::fs::write(
        p.join("calendar-meetings.json"),
        serde_json::json!({"meetings": [{"id": "x", "title": "x", "startMs": t + H, "endMs": t + 2 * H}], "fetchedAtMs": t}).to_string(),
    )
    .unwrap();
    assert!(
        svc.view(Some(&p), t).meetings.is_empty(),
        "a cache without P19 facts is ignored"
    );
}

#[test]
fn a_stale_fetch_makes_no_more_calls_after_a_401() {
    let (f, cfg, _s, svc) = setup();
    let (_d, p) = profile("acct-user_ana-x");
    connect(&svc, &cfg, &p).unwrap();
    let t = now();
    let ticket = svc.begin_fetch(Some(&p), t, true).unwrap();
    f.g.lock().unwrap().access = "ya29.rotated-elsewhere".into();
    let before = f.g.lock().unwrap().log.len();
    let checks = Cell::new(0);
    let generation = ticket.generation;
    let current = || {
        checks.set(checks.get() + 1);
        if checks.get() == 2 {
            svc.disconnect(&p).unwrap();
        }
        svc.is_current(generation)
    };
    let outcome = CalendarService::run_fetch(&cfg, &ticket, t, &current);
    assert_eq!(outcome, FetchOutcome::Dropped);
    let log = f.g.lock().unwrap().log[before..].to_vec();
    assert_eq!(
        log,
        ["GET /calendar/v3/calendars/primary/events"],
        "no renewal or retry after Disconnect"
    );
    assert!(!svc.complete_fetch(ticket, outcome, t));
}

#[test]
fn a_stale_fetch_stops_before_the_next_page() {
    let (f, cfg, _s, svc) = setup();
    let (_d, p) = profile("acct-user_ana-x");
    connect(&svc, &cfg, &p).unwrap();
    let t = now();
    f.g.lock().unwrap().paged = true;
    let ticket = svc.begin_fetch(Some(&p), t, true).unwrap();
    let before = f.g.lock().unwrap().log.len();
    let checks = Cell::new(0);
    let current = || {
        checks.set(checks.get() + 1);
        checks.get() < 2
    };
    assert_eq!(
        CalendarService::run_fetch(&cfg, &ticket, t, &current),
        FetchOutcome::Dropped
    );
    assert_eq!(
        f.g.lock().unwrap().log.len() - before,
        1,
        "only the first page was requested"
    );
}

#[test]
fn signed_out_there_is_no_calendar_and_no_fetch() {
    let (f, cfg, _s, svc) = setup();
    let (_d, a) = profile("acct-user_ana-x");
    connect(&svc, &cfg, &a).unwrap();
    let t = now();
    let ticket = svc.begin_fetch(Some(&a), t, true).unwrap();
    let outcome = CalendarService::run_fetch(&cfg, &ticket, t, &|| true);
    let v = svc.view(None, t);
    assert_eq!(v.status, "signedOut");
    assert!(v.email.is_none() && v.meetings.is_empty());
    assert!(
        !svc.complete_fetch(ticket, outcome, t),
        "a fetch from before sign-out is dropped"
    );
    assert_eq!(svc.begin_connect(None), Err(CalendarError::SignedOut));
    let before = f.g.lock().unwrap().log.len();
    assert!(svc.begin_fetch(None, t + 10 * 60_000, false).is_none());
    assert_eq!(f.g.lock().unwrap().log.len(), before);
}

#[test]
fn views_carry_a_growing_epoch_across_profile_changes() {
    let (_f, cfg, _s, svc) = setup();
    let (_d, a) = profile("acct-user_ana-x");
    let e0 = svc.view(Some(&a), now()).epoch;
    connect(&svc, &cfg, &a).unwrap();
    let e1 = svc.view(Some(&a), now()).epoch;
    let e2 = svc.view(None, now()).epoch;
    assert!(e0 < e1 && e1 < e2);
}

#[test]
fn the_sign_out_warning_names_no_one_and_ends_at_the_next_sign_in() {
    let (_f, cfg, _s, svc) = setup();
    let (_d, a) = profile("acct-user_ana-x");
    let b = a.parent().unwrap().join("acct-user_budi-y");
    std::fs::create_dir_all(&b).unwrap();
    connect(&svc, &cfg, &a).unwrap();
    let (_tokens, seq) = svc.forget(&a).unwrap().unwrap();
    let _ = svc.view(None, now());
    assert!(svc.set_notice(seq, "Calendar access may stay active.".into()));
    let v = svc.view(None, now());
    assert!(v.message.unwrap().contains("may stay active"));
    let vb = svc.view(Some(&b), now());
    assert!(
        vb.message.is_none() && vb.email.is_none(),
        "B never sees A's warning"
    );
    assert!(
        !svc.set_notice(seq, "late".into()),
        "a late warning after B signs in is dropped"
    );
    assert!(svc.view(None, now()).message.is_none());
}

struct FailingDelete(MemoryStore);
impl TokenStore for FailingDelete {
    fn save(&self, k: &str, t: &Tokens) -> Result<(), String> {
        self.0.save(k, t)
    }
    fn load(&self, k: &str) -> Result<Option<Tokens>, String> {
        self.0.load(k)
    }
    fn delete(&self, _k: &str) -> Result<(), String> {
        Err("keychain locked".to_string())
    }
}

#[test]
fn a_failed_calendar_deletion_stops_the_sign_out() {
    let f = fake();
    let cfg = config(&f);
    let svc = CalendarService::new(
        Ok(cfg.clone()),
        Box::new(FailingDelete(MemoryStore::default())),
    );
    let (_d, a) = profile("acct-user_ana-x");
    connect(&svc, &cfg, &a).unwrap();
    assert!(matches!(svc.forget(&a), Err(CalendarError::Storage(_))));
}

/// A credential store whose delete waits until the test lets it finish, so a fetch can try to
/// start in the middle of a disconnect (NAU-426 verifier finding).
struct SlowDelete {
    inner: MemoryStore,
    entered: std::sync::mpsc::SyncSender<()>,
    release: Mutex<std::sync::mpsc::Receiver<()>>,
}
impl TokenStore for SlowDelete {
    fn save(&self, k: &str, t: &Tokens) -> Result<(), String> {
        self.inner.save(k, t)
    }
    fn load(&self, k: &str) -> Result<Option<Tokens>, String> {
        self.inner.load(k)
    }
    fn delete(&self, k: &str) -> Result<(), String> {
        let _ = self.entered.send(());
        let _ = self.release.lock().unwrap().recv();
        self.inner.delete(k)
    }
}

#[test]
fn no_read_can_start_while_disconnect_is_removing_the_grant() {
    let f = fake();
    let cfg = config(&f);
    let (entered_tx, entered) = std::sync::mpsc::sync_channel(1);
    let (release, release_rx) = std::sync::mpsc::channel();
    let svc = Arc::new(CalendarService::new(
        Ok(cfg.clone()),
        Box::new(SlowDelete {
            inner: MemoryStore::default(),
            entered: entered_tx,
            release: Mutex::new(release_rx),
        }),
    ));
    let (_d, p) = profile("acct-user_ana-x");
    connect(&svc, &cfg, &p).unwrap();
    let (s, q) = (svc.clone(), p.clone());
    let disconnecting = std::thread::spawn(move || s.disconnect(&q));
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    let (s, q) = (svc.clone(), p.clone());
    let fetching = std::thread::spawn(move || s.begin_fetch(Some(&q), now(), true));
    std::thread::sleep(Duration::from_millis(200));
    release.send(()).unwrap();
    disconnecting.join().unwrap().unwrap();
    let ticket = fetching.join().unwrap();
    assert_eq!(svc.view(Some(&p), now()).status, "notConnected");
    assert!(
        ticket.is_none_or(|t| !svc.is_current(t.generation)),
        "a read admitted during disconnect may still call Google"
    );
}

#[test]
fn a_failed_sign_out_leaves_the_list_refreshing() {
    let f = fake();
    let cfg = config(&f);
    let svc = CalendarService::new(
        Ok(cfg.clone()),
        Box::new(FailingDelete(MemoryStore::default())),
    );
    let (_d, a) = profile("acct-user_ana-x");
    connect(&svc, &cfg, &a).unwrap();
    let t = now();
    f.g.lock().unwrap().events = vec![event(
        "m",
        "Standup",
        t + H,
        t + 2 * H,
        serde_json::json!({}),
    )];
    let ticket = svc.begin_fetch(Some(&a), t, true).expect("a fetch is due");
    assert!(matches!(svc.forget(&a), Err(CalendarError::Storage(_))));
    let outcome =
        CalendarService::run_fetch(&cfg, &ticket, t, &|| svc.is_current(ticket.generation));
    svc.complete_fetch(ticket, outcome, t);
    let v = svc.view(Some(&a), t);
    assert_eq!(
        v.status, "connected",
        "the sign-out stopped with nothing changed"
    );
    assert!(
        svc.begin_fetch(Some(&a), t + H, false).is_some(),
        "the account still signed in keeps refreshing"
    );
}

#[test]
fn a_late_fetch_from_before_an_account_switch_never_frees_the_running_one() {
    let (f, cfg, _s, svc) = setup();
    let (_d, a) = profile("acct-user_ana-x");
    let b = a.parent().unwrap().join("acct-user_budi-y");
    std::fs::create_dir_all(&b).unwrap();
    connect(&svc, &cfg, &a).unwrap();
    let t = now();
    f.g.lock().unwrap().events = vec![event(
        "m",
        "Standup",
        t + H,
        t + 2 * H,
        serde_json::json!({}),
    )];
    let first = svc.begin_fetch(Some(&a), t, true).expect("a fetch is due");
    let _ = svc.view(Some(&b), t);
    let _ = svc.view(Some(&a), t);
    let running = svc
        .begin_fetch(Some(&a), t + 1000, true)
        .expect("Ana's new fetch starts");
    svc.complete_fetch(first, FetchOutcome::Offline("late".into()), t + 2000);
    assert!(
        svc.begin_fetch(Some(&a), t + 40_000, true).is_none(),
        "the running fetch still holds the slot, so no second read overlaps it"
    );
    let outcome = CalendarService::run_fetch(&cfg, &running, t + 1000, &|| true);
    assert!(svc.complete_fetch(running, outcome, t + 41_000));
    assert!(!svc.view(Some(&a), t + 41_000).stale);
}
