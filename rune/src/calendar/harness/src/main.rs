//! A window with only Calendar (Today's Up next strip and its panel, and Scene's meeting line)
//! over the real `calendar::Calendar`, synthetic meetings and no network beyond this
//! computer, so every state renders headless before the root wires it in:
//! `calendar-demo --snap out.png --scene connected --settle --size 1100x720`, with `--script`
//! to open the panel. `calendar-demo --keyring-check` round-trips a synthetic grant through
//! the real OS credential store under a test-only service name and removes it again.

#![forbid(unsafe_code)]

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;

use rune::{AppSpec, Cx, El, col, el, row};
use work_time_calendar_harness::calendar::config::CalendarConfig;
use work_time_calendar_harness::calendar::filter::{CachedMeeting, Facts, Meeting};
use work_time_calendar_harness::calendar::live::{Calendar, Connecting};
use work_time_calendar_harness::calendar::oauth::{KeyringStore, MemoryStore, TokenStore, Tokens};
use work_time_calendar_harness::calendar::store::{self, Cache, Connection};
use work_time_calendar_harness::calendar::{self, CalendarState, Host, UpNext};
use wt_ui::tokens::{Mood, Sky};

/// The instant main's before captures used (15:25 UTC), so both builds list the same times.
const AT: i64 = 1_797_521_100_000;
const MIN: i64 = 60_000;
/// "Now" three minutes after `AT`, when the before captures were taken.
const NOW: i64 = AT + 3 * MIN;

struct Demo {
    cal: CalendarState,
    store: Arc<MemoryStore>,
    profile: PathBuf,
    scene: bool,
    _connecting: Option<Connecting>,
}

impl Host for Demo {
    fn calendar(&self) -> &CalendarState {
        &self.cal
    }
    fn calendar_mut(&mut self) -> &mut CalendarState {
        &mut self.cal
    }
    fn now_ms(&self) -> i64 {
        NOW
    }
}

struct Shared(Arc<MemoryStore>);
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

fn demo_with(config: Result<CalendarConfig, calendar::CalendarError>) -> Demo {
    let profile = std::env::temp_dir()
        .join(format!("wt-calendar-demo-{}", std::process::id()))
        .join("acct-user_ana-x");
    let _ = std::fs::remove_dir_all(&profile);
    std::fs::create_dir_all(&profile).expect("profile folder");
    let store = Arc::new(MemoryStore::default());
    let live = Calendar::new(config, Box::new(Shared(store.clone())), Arc::new(|| NOW));
    Demo {
        cal: CalendarState::new(live),
        store,
        profile,
        scene: false,
        _connecting: None,
    }
}

/// A configured build whose Google is `base` on this computer (never Google itself).
fn local_config(base: &str) -> Result<CalendarConfig, calendar::CalendarError> {
    CalendarConfig::parse(
        Some("gcal_client_demo".into()),
        None,
        Some(base.into()),
        true,
    )
}

/// Nothing listens on port 9 here: every request fails as offline.
fn demo() -> Demo {
    demo_with(local_config("http://127.0.0.1:9/"))
}

fn meeting(id: &str, title: &str, start: i64, mins: i64, color: Option<&str>) -> CachedMeeting {
    CachedMeeting {
        meeting: Meeting {
            id: id.into(),
            title: title.into(),
            start_ms: start,
            end_ms: start + mins * MIN,
            color: color.map(str::to_string),
        },
        facts: Facts {
            event_type: "default".into(),
            cancelled: false,
            declined: false,
            other_attendee: true,
            video: false,
        },
    }
}

/// Tomorrow 09:00 in local time.
fn tomorrow_nine() -> i64 {
    use chrono::{Local, TimeZone};
    let t = Local.timestamp_millis_opt(AT).unwrap().date_naive() + chrono::Days::new(1);
    Local
        .from_local_datetime(&t.and_hms_opt(9, 0, 0).unwrap())
        .earliest()
        .unwrap()
        .timestamp_millis()
}

/// Ana's grant and six synthetic meetings, as a finished connect and fetch leave them.
fn connect_synthetic(s: &mut Demo, fetched_at: i64, expires_at: i64) {
    let t9 = tomorrow_nine();
    store::write_connection(
        &s.profile,
        &Connection {
            sub: "g_1001".into(),
            email: Some("ana.work@example.com".into()),
            connected_at_ms: AT - 60 * MIN,
        },
    )
    .unwrap();
    store::write_cache(
        &s.profile,
        &Cache {
            meetings: vec![
                meeting("a", "Standup", AT - 10 * MIN, 20, None),
                meeting("b", "Design review", AT + 60 * MIN, 30, Some("#039be5")),
                meeting(
                    "c",
                    "Pairing with Budi on the export",
                    AT + 120 * MIN,
                    30,
                    Some("#33b679"),
                ),
                meeting("d", "Retro", AT + 180 * MIN, 30, None),
                meeting("e", "Planning", t9, 60, Some("#e67c73")),
                meeting("f", "1:1", t9 + 120 * MIN, 30, None),
            ],
            fetched_at_ms: fetched_at,
        },
    )
    .unwrap();
    s.store
        .save(
            &store::token_key(&s.profile),
            &Tokens {
                access_token: "synthetic-access".into(),
                refresh_token: Some("synthetic-refresh".into()),
                expires_at: Some(expires_at),
            },
        )
        .unwrap();
    let p = s.profile.clone();
    s.cal.set_profile(Some(p));
}

fn signed_out(_: &mut Demo) {}

fn not_connected(s: &mut Demo) {
    let p = s.profile.clone();
    s.cal.set_profile(Some(p));
}

fn connected(s: &mut Demo) {
    connect_synthetic(s, AT - MIN, NOW + 60 * MIN);
}

fn pending(s: &mut Demo) {
    not_connected(s);
    s._connecting = s.cal.live().begin_connect().ok().flatten();
    calendar::sync(&mut s.cal);
}

fn stale(s: &mut Demo) {
    connect_synthetic(s, AT - 20 * MIN, NOW + 60 * MIN);
    s.cal.live().refresh(true);
    calendar::sync(&mut s.cal);
}

fn disconnected(s: &mut Demo) {
    connected(s);
    let _ = s.cal.live().disconnect();
    calendar::sync(&mut s.cal);
}

/// A local Google that has forgotten every grant.
fn forgetful_google() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!(
        "http://127.0.0.1:{}/",
        listener.local_addr().unwrap().port()
    );
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                line.clear();
            }
            let body = r#"{"error":"invalid_grant"}"#;
            let _ = write!(
                stream,
                "HTTP/1.1 400 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    base
}

fn revoked(s: &mut Demo) {
    *s = demo_with(local_config(&forgetful_google()));
    connect_synthetic(s, AT - MIN, NOW - MIN);
    s.cal.live().refresh(true);
    calendar::sync(&mut s.cal);
}

fn unavailable(s: &mut Demo) {
    *s = demo_with(CalendarConfig::parse(None, None, None, false));
    not_connected(s);
}

fn scene(s: &mut Demo) {
    connected(s);
    s.scene = true;
}

fn view(s: &Demo, cx: &mut Cx<Demo>) -> El {
    let ui = wt_ui::Ui::install(cx);
    if s.scene {
        let sky = Sky::of(Mood::Idle);
        let mut page = col().w_full().h_full().fill(sky.top).center();
        if let Some(hint) = calendar::meeting_hint(s, sky.ink) {
            page = page.child(hint);
        }
        return page;
    }
    let mut layer = Vec::new();
    let mut column = col()
        .w_full()
        .max_w(860.0)
        .px(if ui.width < 720.0 { 16.0 } else { 40.0 })
        .pt(24.0);
    let mut tools = row().w_full().min_h(44.0).center_y();
    let mut below = None;
    match calendar::up_next(s, &ui, &mut layer) {
        Some(UpNext::Quiet(trigger)) => tools = tools.child(el().grow(1.0)).child(trigger),
        Some(UpNext::Strip(strip)) => below = Some(strip),
        None => {}
    }
    column = column.child(tools);
    if let Some(strip) = below {
        column = column.child(el().w_full().pt(4.0).child(strip));
    }
    let page = col()
        .w_full()
        .h_full()
        .fill(ui.c.paper)
        .child(wt_ui::display::ruled_paper(&ui, ui.height).absolute(0.0, 0.0))
        .child(col().w_full().items_center().child(column));
    wt_ui::with_layer(page, layer)
}

fn poll(s: &mut Demo, _: f64, _: &mut rune::Tx) -> bool {
    calendar::sync(&mut s.cal)
}

/// Saves, reads back and deletes a synthetic grant in the real OS credential store.
fn keyring_check() {
    let store = KeyringStore {
        service: format!("{}.calendar-demo-check", calendar::KEYRING_SERVICE),
    };
    let key = "gcal:demo-check";
    let tokens = Tokens {
        access_token: "synthetic-access".into(),
        refresh_token: Some("synthetic-refresh".into()),
        expires_at: Some(NOW),
    };
    let saved = store.save(key, &tokens);
    let loaded = store.load(key);
    let deleted = store.delete(key);
    let after = store.load(key);
    println!(
        "save={} load_matches={} delete={} gone_after={}",
        saved.is_ok(),
        loaded.as_ref().is_ok_and(|t| t.as_ref() == Some(&tokens)),
        deleted.is_ok(),
        after.as_ref().is_ok_and(|t| t.is_none()),
    );
    if let Err(e) = saved
        .and(loaded.map(|_| ()))
        .and(deleted)
        .and(after.map(|_| ()))
    {
        println!("error: {e}");
        std::process::exit(1);
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--keyring-check") {
        keyring_check();
        return;
    }
    rune::run(AppSpec {
        fonts: wt_ui::typography::FONTS,
        families: wt_ui::typography::FAMILIES,
        poll: Some(poll),
        scenes: &[
            ("signed-out", signed_out),
            ("not-connected", not_connected),
            ("pending", pending),
            ("connected", connected),
            ("stale", stale),
            ("revoked", revoked),
            ("disconnected", disconnected),
            ("unavailable", unavailable),
            ("scene", scene),
        ],
        ..AppSpec::new("Work Time · Calendar", (1100.0, 720.0), demo, view)
    });
}
