//! Sign-in flow against a local fake OIDC provider standing in for Clerk.
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::account::auth::{
    self, AuthConfig, AuthError, AuthMode, AuthStatus, MemoryStore, TokenStore, Tokens,
};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use url::Url;
use work_time_core::engine::Engine;

#[derive(Default)]
struct Provider {
    /// code -> (challenge, nonce)
    codes: HashMap<String, (String, String)>,
    nonce_override: Option<String>,
    exchanged: u32,
    revoked: Vec<String>,
}

struct Fake {
    issuer: String,
    state: Arc<Mutex<Provider>>,
}

fn id_token(issuer: &str, aud: &str, nonce: &str) -> String {
    let claims = serde_json::json!({
        "iss": issuer, "sub": "user_2abc", "aud": aud, "exp": 4_102_444_800i64,
        "nonce": nonce, "email": "ana@example.com", "name": "Ana"
    });
    format!("e30.{}.sig", URL_SAFE_NO_PAD.encode(claims.to_string()))
}

fn fake() -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let issuer = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let state = Arc::new(Mutex::new(Provider::default()));
    let (iss, st) = (issuer.clone(), state.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut len = 0;
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                if h == "\r\n" || h.is_empty() {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            let form: HashMap<String, String> =
                url::form_urlencoded::parse(&body).into_owned().collect();
            let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
            let (status, json) = if path.starts_with("/.well-known/openid-configuration") {
                (
                    200,
                    serde_json::json!({
                        "issuer": iss,
                        "authorization_endpoint": format!("{iss}/oauth/authorize"),
                        "token_endpoint": format!("{iss}/oauth/token"),
                        "userinfo_endpoint": format!("{iss}/oauth/userinfo"),
                        "revocation_endpoint": format!("{iss}/oauth/token/revoke"),
                    }),
                )
            } else if path == "/oauth/token" {
                let mut p = st.lock().unwrap();
                let code = form.get("code").cloned().unwrap_or_default();
                match p.codes.remove(&code) {
                    Some((challenge, nonce))
                        if auth::pkce_challenge(
                            form.get("code_verifier").map(String::as_str).unwrap_or(""),
                        ) == challenge
                            && form.get("client_id").map(String::as_str) == Some("client_test") =>
                    {
                        p.exchanged += 1;
                        let nonce = p.nonce_override.clone().unwrap_or(nonce);
                        (
                            200,
                            serde_json::json!({
                                "access_token": "at_1", "refresh_token": "rt_1", "expires_in": 86400,
                                "id_token": id_token(&iss, "client_test", &nonce)
                            }),
                        )
                    }
                    _ => (400, serde_json::json!({ "error": "invalid_grant" })),
                }
            } else if path == "/oauth/userinfo" {
                (
                    200,
                    serde_json::json!({ "sub": "user_2abc", "email": "ana@example.com", "name": "Ana" }),
                )
            } else if path == "/oauth/token/revoke" {
                st.lock()
                    .unwrap()
                    .revoked
                    .push(form.get("token").cloned().unwrap_or_default());
                (200, serde_json::json!({}))
            } else {
                (404, serde_json::json!({}))
            };
            let body = json.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    Fake { issuer, state }
}

fn config(f: &Fake, sign_up: Option<&str>) -> AuthConfig {
    AuthConfig::parse(
        Some(f.issuer.clone()),
        Some("client_test".into()),
        sign_up.map(String::from),
    )
    .unwrap()
}

/// Plays the browser: Clerk approves and redirects to the app's loopback URL.
fn browser_approves(f: &Fake, authorize: &Url, override_state: Option<&str>) {
    let q: HashMap<String, String> = authorize.query_pairs().into_owned().collect();
    f.state.lock().unwrap().codes.insert(
        "code_1".into(),
        (q["code_challenge"].clone(), q["nonce"].clone()),
    );
    let state = override_state.unwrap_or(&q["state"]).to_string();
    let redirect = format!("{}?code=code_1&state={}", q["redirect_uri"], state);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        let _ = ureq::get(&redirect).call();
    });
}

const NEVER: &dyn Fn() -> bool = &|| false;

#[test]
fn sign_in_uses_pkce_and_returns_the_account_without_exposing_tokens() {
    let f = fake();
    let cfg = config(&f, None);
    let disc = auth::discover(&cfg).unwrap();
    let pending = auth::begin(&cfg, &disc, AuthMode::SignIn).unwrap();
    let q: HashMap<String, String> = pending.browser_url.query_pairs().into_owned().collect();
    assert_eq!(
        q["scope"], "openid email profile",
        "no Calendar or other scopes"
    );
    assert_eq!(q["code_challenge_method"], "S256");
    assert!(q["redirect_uri"].starts_with("http://127.0.0.1:"));
    browser_approves(&f, &pending.browser_url, None);
    let code = pending.wait(NEVER, Duration::from_secs(5)).unwrap();
    let (tokens, account) =
        auth::exchange(&cfg, &disc, &pending, &code, 1_797_238_800_000).unwrap();
    assert_eq!(account.email.as_deref(), Some("ana@example.com"));
    assert_eq!(account.id, "user_2abc");
    assert_eq!(format!("{tokens:?}"), "Tokens { .. }", "tokens never print");
    let view = serde_json::to_string(&crate::account::auth::AuthView {
        status: AuthStatus::SignedIn,
        mode: None,
        account: Some(account),
        message: None,
    })
    .unwrap();
    assert!(!view.contains("at_1") && !view.contains("rt_1"));
}

#[test]
fn a_callback_with_the_wrong_state_is_rejected_before_any_exchange() {
    let f = fake();
    let cfg = config(&f, None);
    let disc = auth::discover(&cfg).unwrap();
    let pending = auth::begin(&cfg, &disc, AuthMode::SignIn).unwrap();
    browser_approves(&f, &pending.browser_url, Some("forged"));
    assert_eq!(
        pending.wait(NEVER, Duration::from_secs(5)),
        Err(AuthError::StateMismatch)
    );
    assert_eq!(f.state.lock().unwrap().exchanged, 0);
}

#[test]
fn declining_in_the_browser_and_cancelling_both_end_signed_out() {
    let f = fake();
    let cfg = config(&f, None);
    let disc = auth::discover(&cfg).unwrap();
    let pending = auth::begin(&cfg, &disc, AuthMode::SignIn).unwrap();
    let q: HashMap<String, String> = pending.browser_url.query_pairs().into_owned().collect();
    let url = format!(
        "{}?error=access_denied&state={}",
        q["redirect_uri"], q["state"]
    );
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        let _ = ureq::get(&url).call();
    });
    assert_eq!(
        pending.wait(NEVER, Duration::from_secs(5)),
        Err(AuthError::Denied)
    );

    let pending = auth::begin(&cfg, &disc, AuthMode::SignIn).unwrap();
    let started = std::time::Instant::now();
    let cancel = move || started.elapsed() > Duration::from_millis(300);
    assert_eq!(
        pending.wait(&cancel, Duration::from_secs(5)),
        Err(AuthError::Cancelled)
    );
}

/// Sends raw bytes to the loopback callback and returns what came back, or the read error.
fn raw_request(port: u16, bytes: &[u8], close_write: bool) -> std::io::Result<Vec<u8>> {
    let mut s = TcpStream::connect(("127.0.0.1", port))?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    let _ = s.write_all(bytes);
    if close_write {
        let _ = s.shutdown(Shutdown::Write);
    }
    let mut out = Vec::new();
    s.read_to_end(&mut out)?;
    Ok(out)
}

#[test]
fn a_callback_with_long_headers_gets_the_whole_page_and_bad_requests_cannot_finish_sign_in() {
    let f = fake();
    let cfg = config(&f, None);
    let disc = auth::discover(&cfg).unwrap();
    let pending = auth::begin(&cfg, &disc, AuthMode::SignIn).unwrap();
    let redirect = Url::parse(&pending.redirect_uri).unwrap();
    let port = redirect.port().unwrap();
    let state = pending.state.clone();
    let client = std::thread::spawn(move || {
        // Over the 8 KiB cap with no end of headers: dropped without an answer.
        let mut huge = format!("GET /callback?code=evil&state={state} HTTP/1.1\r\n");
        huge.push_str(&format!("X-Pad: {}\r\n", "a".repeat(9 * 1024)));
        let _ = raw_request(port, huge.as_bytes(), false);
        // Cut off before the blank line: dropped even with a valid state.
        let cut = format!("GET /callback?code=evil&state={state} HTTP/1.1\r\nHost: x\r\n");
        let cut_reply = raw_request(port, cut.as_bytes(), true);
        // A real browser request whose headers are well past one 1 KiB read.
        let mut real = format!("GET /callback?code=code_1&state={state} HTTP/1.1\r\n");
        real.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
        real.push_str(&format!("Cookie: {}\r\n", "c".repeat(3 * 1024)));
        real.push_str("Accept: text/html\r\n\r\n");
        assert!(real.len() > 2 * 1024);
        (cut_reply, raw_request(port, real.as_bytes(), false))
    });
    let code = pending.wait(NEVER, Duration::from_secs(10)).unwrap();
    assert_eq!(code, "code_1", "only the complete request finishes sign-in");
    let (cut_reply, reply) = client.join().unwrap();
    assert!(
        cut_reply.map(|r| r.is_empty()).unwrap_or(true),
        "an incomplete request gets no page"
    );
    let reply = reply.expect("the page arrives and the connection ends cleanly, not reset");
    let text = String::from_utf8(reply).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 200 OK\r\n"), "{head}");
    let len: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("Content-Length: "))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(body.len(), len, "the whole page arrives");
    assert!(body.contains("Back to Work Time to finish signing in"));
}

#[test]
fn a_token_with_the_wrong_nonce_is_not_trusted() {
    let f = fake();
    f.state.lock().unwrap().nonce_override = Some("someone-else".into());
    let cfg = config(&f, None);
    let disc = auth::discover(&cfg).unwrap();
    let pending = auth::begin(&cfg, &disc, AuthMode::SignIn).unwrap();
    browser_approves(&f, &pending.browser_url, None);
    let code = pending.wait(NEVER, Duration::from_secs(5)).unwrap();
    let err = auth::exchange(&cfg, &disc, &pending, &code, 1_797_238_800_000).unwrap_err();
    assert!(matches!(err, AuthError::InvalidToken(_)), "{err:?}");
}

#[test]
fn register_opens_the_hosted_sign_up_page_that_returns_to_the_same_authorize_request() {
    let f = fake();
    let cfg = config(&f, Some("https://accounts.example.com/sign-up"));
    let disc = auth::discover(&cfg).unwrap();
    let pending = auth::begin(&cfg, &disc, AuthMode::Register).unwrap();
    assert_eq!(pending.browser_url.host_str(), Some("accounts.example.com"));
    let back: HashMap<String, String> = pending.browser_url.query_pairs().into_owned().collect();
    let consent = Url::parse(&back["redirect_url"]).unwrap();
    assert_eq!(consent.origin(), pending.browser_url.origin());
    assert_eq!(consent.path(), "/oauth-consent");
    let q: HashMap<String, String> = consent.query_pairs().into_owned().collect();
    assert_eq!(q["state"], pending.state);
    assert_eq!(q["nonce"], pending.nonce);
    assert_eq!(q["redirect_uri"], pending.redirect_uri);
    assert_eq!(q["response_type"], "code");
    assert_eq!(q["code_challenge"], auth::pkce_challenge(&pending.verifier));
    browser_approves(&f, &consent, None);
    let code = pending.wait(NEVER, Duration::from_secs(5)).unwrap();
    let (_, account) = auth::exchange(&cfg, &disc, &pending, &code, 1_797_238_800_000).unwrap();
    assert_eq!(account.email.as_deref(), Some("ana@example.com"));
}

#[test]
fn desktop_defaults_open_work_time_registration_and_identity_only_sign_in() {
    let cfg = AuthConfig::resolve([None; 3], [None; 3], true).unwrap();
    let issuer = "https://climbing-lark-9208.clerk.accounts.dev";
    assert_eq!(cfg.issuer.origin().ascii_serialization(), issuer);
    let disc = auth::Discovery {
        issuer: issuer.into(),
        authorization_endpoint: format!("{issuer}/oauth/authorize"),
        token_endpoint: format!("{issuer}/oauth/token"),
        userinfo_endpoint: None,
        revocation_endpoint: None,
    };
    for mode in [AuthMode::Register, AuthMode::SignIn] {
        let login = auth::begin(&cfg, &disc, mode).unwrap();
        let url = if mode == AuthMode::Register {
            assert_eq!(
                login.browser_url.host_str(),
                Some("climbing-lark-9208.accounts.dev")
            );
            assert_eq!(login.browser_url.path(), "/sign-up");
            let portal: HashMap<_, _> = login.browser_url.query_pairs().collect();
            let consent = Url::parse(&portal["redirect_url"]).unwrap();
            assert_eq!(consent.origin(), login.browser_url.origin());
            assert_eq!(consent.path(), "/oauth-consent");
            consent
        } else {
            assert_eq!(login.browser_url.origin(), cfg.issuer.origin());
            assert_eq!(login.browser_url.path(), "/oauth/authorize");
            login.browser_url
        };
        let params: HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(params["client_id"], "jsHTSI7po9JUD9FO");
        assert_eq!(params["scope"], "openid email profile");
        assert_eq!(params["code_challenge_method"], "S256");
        assert_eq!(params["redirect_uri"], login.redirect_uri);
        assert!(!params.contains_key("client_secret"));
    }
}

#[test]
fn desktop_overrides_never_mix_providers_or_enable_development_in_release() {
    let built = [
        Some("https://built.example.com"),
        Some("desktop"),
        Some("https://portal.example.com/sign-up"),
    ];
    assert!(AuthConfig::resolve([None; 3], [None; 3], false).is_err());
    assert!(
        AuthConfig::resolve([None; 3], built, false)
            .unwrap()
            .sign_up_url
            .is_some()
    );
    assert!(
        AuthConfig::resolve([Some("https://other.example.com"), None, None], built, true).is_err()
    );
    assert!(AuthConfig::resolve([None; 3], [None, Some(""), None], true).is_err());
    let cfg = AuthConfig::resolve(
        [Some("https://other.example.com"), Some("other"), None],
        built,
        true,
    )
    .unwrap();
    assert_eq!(cfg.issuer.host_str(), Some("other.example.com"));
    assert_eq!(cfg.client_id, "other");
    assert!(cfg.sign_up_url.is_none());
}

#[cfg(not(debug_assertions))]
#[test]
fn packaged_accounts_ignore_stale_login_and_sync_settings() {
    use crate::account::sync::SyncConfig;

    let Some(issuer) = option_env!("WORK_TIME_CLERK_ISSUER") else {
        return;
    };
    if std::env::var("WORK_TIME_CLERK_ISSUER").as_deref() != Ok("https://stale.invalid") {
        for complete in [false, true] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args(["--exact", std::thread::current().name().unwrap()])
                .env("WORK_TIME_CLERK_ISSUER", "https://stale.invalid")
                .env_remove("WORK_TIME_CLERK_CLIENT_ID")
                .env_remove("WORK_TIME_CLERK_SIGN_UP_URL")
                .env("WORK_TIME_SYNC_URL", "https://stale.invalid");
            if complete {
                child.env("WORK_TIME_CLERK_CLIENT_ID", "stale");
            }
            assert!(child.status().unwrap().success());
        }
        return;
    }
    let client = option_env!("WORK_TIME_CLERK_CLIENT_ID").unwrap_or_default();
    if issuer.is_empty() || client.is_empty() {
        assert!(AuthConfig::from_env().is_err());
    } else {
        let login = AuthConfig::from_env().unwrap();
        assert_eq!(
            login.issuer.as_str().trim_end_matches('/'),
            issuer.trim_end_matches('/')
        );
        assert_eq!(login.client_id, client);
        assert_eq!(
            login.sign_up_url.as_ref().map(|url| url.as_str()),
            option_env!("WORK_TIME_CLERK_SIGN_UP_URL").filter(|s| !s.is_empty())
        );
    }
    assert_eq!(
        SyncConfig::from_env().unwrap(),
        SyncConfig::parse(option_env!("WORK_TIME_SYNC_URL").map(String::from)).unwrap()
    );
}

#[test]
fn desktop_reconfiguration_does_not_send_the_previous_providers_tokens() {
    let (base, store, s) = session_at("provider-change");
    let generation = s.begin_pending(AuthMode::SignIn).unwrap();
    let (account, tokens) = ana();
    s.commit_sign_in(generation, account, &tokens, &|_| Ok(()))
        .unwrap();
    let (reopened, _) = crate::account::session::Session::load(
        base.clone(),
        AuthConfig::parse(
            Some("https://other.example.com".into()),
            Some("client".into()),
            None,
        ),
        Box::new(SharedStore(store.clone(), Default::default())),
        no_calendar(),
    );
    assert_eq!(reopened.view().status, AuthStatus::NeedsSignIn);
    assert!(reopened.sync_target().is_none());
    let (result, ()) = reopened
        .sign_out(false, None, |_| Ok(()), |_| Ok(()), &|_| Ok(()))
        .unwrap()
        .unwrap();
    assert!(result.revoke.is_none());
    assert_eq!(store.load("user_ana").unwrap(), None);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn missing_or_unsafe_configuration_is_reported_not_faked() {
    assert!(matches!(
        AuthConfig::parse(None, None, None),
        Err(AuthError::Unconfigured(_))
    ));
    assert!(matches!(
        AuthConfig::parse(
            Some("http://clerk.example.com".into()),
            Some("c".into()),
            None
        ),
        Err(AuthError::Unconfigured(_))
    ));
    assert!(
        AuthConfig::parse(
            Some("https://x.clerk.accounts.dev".into()),
            Some("c".into()),
            None
        )
        .is_ok()
    );
}

#[test]
fn revoke_sends_the_refresh_token() {
    let f = fake();
    let cfg = config(&f, None);
    let disc = auth::discover(&cfg).unwrap();
    let tokens = Tokens {
        access_token: "at".into(),
        refresh_token: Some("rt_9".into()),
        expires_at: None,
    };
    auth::revoke(&cfg, &disc, &tokens).unwrap();
    assert_eq!(f.state.lock().unwrap().revoked, vec!["rt_9".to_string()]);
}

#[test]
fn token_store_round_trip_and_delete() {
    let store = MemoryStore::default();
    let t = Tokens {
        access_token: "a".into(),
        refresh_token: None,
        expires_at: None,
    };
    store.save("user_1", &t).unwrap();
    assert_eq!(store.load("user_1").unwrap(), Some(t));
    store.delete("user_1").unwrap();
    assert_eq!(store.load("user_1").unwrap(), None);
}

#[test]
fn each_account_gets_its_own_profile_and_never_sees_another_accounts_tasks() {
    let base = std::env::temp_dir().join(format!("wt-profiles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let a = base.join("profiles").join(auth::profile_key("user_A"));
    let b = base.join("profiles").join(auth::profile_key("user_B"));
    assert_ne!(a, b);
    assert!(!auth::profile_key("../../etc").contains('/'));
    for (dir, title) in [(&a, "A's task"), (&b, "B's task")] {
        std::fs::create_dir_all(dir).unwrap();
        let mut e = Engine::open(&dir.join("work-time.db"), 0).unwrap();
        e.task_create(0, title, None).unwrap();
    }
    let eb = Engine::open(&b.join("work-time.db"), 0).unwrap();
    let titles: Vec<_> = eb.tasks().unwrap().into_iter().map(|t| t.title).collect();
    assert_eq!(titles, vec!["B's task".to_string()]);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn switching_accounts_waits_for_focus_break_and_open_questions() {
    use crate::account::session::switch_blocker;
    use work_time_core::model::Phase;
    let focus = Phase::Focus {
        session_id: "s".into(),
        task_id: None,
        started_at: 0,
        paused_ms: 0,
        paused_since: None,
        seg_start: Some(0),
    };
    assert!(switch_blocker(&focus).is_some());
    let brk = Phase::Break {
        break_id: "b".into(),
        after_session_id: None,
        started_at: 0,
        deadline: 1,
    };
    assert!(switch_blocker(&brk).is_some());
    let gap = Phase::GapPending {
        session_id: "s".into(),
        task_id: None,
        started_at: 0,
        paused_ms: 0,
        deadline: 1,
        gap_start: 0,
        gap_end: 1,
    };
    assert!(switch_blocker(&gap).is_some());
    assert!(switch_blocker(&Phase::Idle).is_none());
    assert!(
        switch_blocker(&Phase::BreakOver {
            break_id: "b".into()
        })
        .is_none()
    );
}

struct SharedStore(Arc<MemoryStore>, Arc<std::sync::atomic::AtomicBool>);

impl TokenStore for SharedStore {
    fn save(&self, id: &str, t: &Tokens) -> Result<(), AuthError> {
        self.0.save(id, t)
    }
    fn load(&self, id: &str) -> Result<Option<Tokens>, AuthError> {
        self.0.load(id)
    }
    fn delete(&self, id: &str) -> Result<(), AuthError> {
        if self.1.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(AuthError::Storage("keychain locked".into()));
        }
        self.0.delete(id)
    }
}

/// No Calendar data on these computers: its cleanup step finds nothing to remove.
fn no_calendar() -> Box<crate::account::session::Forget> {
    Box::new(|_| Ok(()))
}

fn session_at(
    name: &str,
) -> (
    std::path::PathBuf,
    Arc<MemoryStore>,
    crate::account::session::Session,
) {
    let base = std::env::temp_dir().join(format!("wt-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let store = Arc::new(MemoryStore::default());
    let cfg = AuthConfig::parse(
        Some("https://clerk.example.com".into()),
        Some("client".into()),
        None,
    );
    let (s, _) = crate::account::session::Session::load(
        base.clone(),
        cfg,
        Box::new(SharedStore(store.clone(), Default::default())),
        no_calendar(),
    );
    (base, store, s)
}

fn ana() -> (auth::Account, Tokens) {
    (
        auth::Account {
            id: "user_ana".into(),
            email: Some("ana@example.com".into()),
            name: None,
        },
        Tokens {
            access_token: "at".into(),
            refresh_token: Some("rt".into()),
            expires_at: None,
        },
    )
}

#[test]
fn cancel_before_the_browser_returns_means_nothing_is_stored_or_opened() {
    let (base, store, s) = session_at("late-cancel");
    let generation = s.begin_pending(AuthMode::SignIn).unwrap();
    s.cancel_pending();
    let opened = Mutex::new(false);
    let (account, tokens) = ana();
    let r = s.commit_sign_in(generation, account, &tokens, &|_| {
        *opened.lock().unwrap() = true;
        Ok(())
    });
    assert!(matches!(r, Err(AuthError::Cancelled)));
    assert!(!*opened.lock().unwrap());
    assert_eq!(store.load("user_ana").unwrap(), None);
    assert!(!base.join("session.json").exists());
    assert_eq!(s.view().status, AuthStatus::SignedOut);
    assert_eq!(s.view().message.as_deref(), Some("Sign-in cancelled."));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_failed_session_save_leaves_the_app_signed_out_with_no_tokens() {
    let (base, store, s) = session_at("save-fails");
    std::fs::create_dir_all(base.join("session.json")).unwrap();
    let generation = s.begin_pending(AuthMode::SignIn).unwrap();
    let opened = Mutex::new(false);
    let (account, tokens) = ana();
    let r = s.commit_sign_in(generation, account, &tokens, &|_| {
        *opened.lock().unwrap() = true;
        Ok(())
    });
    assert!(matches!(r, Err(AuthError::Storage(_))));
    assert!(!*opened.lock().unwrap(), "the account database never opens");
    assert_eq!(store.load("user_ana").unwrap(), None);
    assert_ne!(s.view().status, AuthStatus::SignedIn);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn sign_out_removes_the_accounts_tokens_session_and_data_from_this_computer() {
    let (base, store, s) = session_at("signout");
    let generation = s.begin_pending(AuthMode::SignIn).unwrap();
    let (account, tokens) = ana();
    let dir = crate::account::session::account_profile(&base, "user_ana");
    s.commit_sign_in(generation, account, &tokens, &|d| {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())
    })
    .unwrap();
    std::fs::write(dir.join("work-time.db"), b"ana's data").unwrap();
    assert_eq!(s.view().status, AuthStatus::SignedIn);
    assert!(base.join("session.json").exists());

    crate::account::session::remove_account_data(&base, store.as_ref(), &|_| Ok(()), "user_ana")
        .unwrap();
    assert!(!dir.exists());
    assert!(!base.join("session.json").exists());
    assert!(!base.join("signout-pending.json").exists());
    assert_eq!(store.load("user_ana").unwrap(), None);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn an_interrupted_delete_and_sign_out_is_finished_at_the_next_launch() {
    let (base, store, _) = session_at("signout-crash");
    let dir = crate::account::session::account_profile(&base, "user_ana");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("work-time.db"), b"ana's data").unwrap();
    std::fs::write(
        base.join("session.json"),
        br#"{"account":{"id":"user_ana","email":null,"name":null}}"#,
    )
    .unwrap();
    std::fs::write(
        base.join("signout-pending.json"),
        br#"{"account_id":"user_ana","delete_data":true}"#,
    )
    .unwrap();
    store.save("user_ana", &ana().1).unwrap();

    let cfg = AuthConfig::parse(
        Some("https://clerk.example.com".into()),
        Some("c".into()),
        None,
    );
    let (s, opened) = crate::account::session::Session::load(
        base.clone(),
        cfg,
        Box::new(SharedStore(store.clone(), Default::default())),
        no_calendar(),
    );
    assert_eq!(opened, crate::account::session::local_profile(&base));
    assert_eq!(s.view().status, AuthStatus::SignedOut);
    assert!(!dir.exists());
    assert!(!base.join("signout-pending.json").exists());
    assert_eq!(store.load("user_ana").unwrap(), None);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_failed_sign_in_activation_removes_the_saved_session_and_tokens() {
    let (base, store, s) = session_at("activate-fails");
    let generation = s.begin_pending(AuthMode::SignIn).unwrap();
    let (account, tokens) = ana();
    let r = s.commit_sign_in(generation, account, &tokens, &|_| {
        Err("a focus started".into())
    });
    assert!(matches!(r, Err(AuthError::Busy(_))));
    assert_eq!(store.load("user_ana").unwrap(), None);
    assert!(!base.join("session.json").exists());
    assert_ne!(s.view().status, AuthStatus::SignedIn);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn an_unfinished_sign_out_blocks_the_next_sign_in_until_cleanup_completes() {
    let base = std::env::temp_dir().join(format!("wt-blocked-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let store = Arc::new(MemoryStore::default());
    let locked = Arc::new(std::sync::atomic::AtomicBool::new(true));
    store.save("user_ana", &ana().1).unwrap();
    std::fs::write(
        base.join("signout-pending.json"),
        br#"{"account_id":"user_ana"}"#,
    )
    .unwrap();
    let cfg = AuthConfig::parse(
        Some("https://clerk.example.com".into()),
        Some("c".into()),
        None,
    );
    let (s, _) = crate::account::session::Session::load(
        base.clone(),
        cfg,
        Box::new(SharedStore(store.clone(), locked.clone())),
        no_calendar(),
    );
    assert!(
        s.view()
            .message
            .unwrap()
            .contains("cleanup on this computer didn't finish")
    );
    assert!(
        s.begin_pending(AuthMode::SignIn).is_err(),
        "sign-in waits for cleanup"
    );
    assert!(base.join("signout-pending.json").exists());

    locked.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(s.begin_pending(AuthMode::SignIn).is_ok());
    assert!(!base.join("signout-pending.json").exists());
    assert_eq!(store.load("user_ana").unwrap(), None);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn sign_out_cleanup_never_removes_another_accounts_session() {
    let base = std::env::temp_dir().join(format!("wt-other-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let store = MemoryStore::default();
    std::fs::write(
        base.join("session.json"),
        br#"{"account":{"id":"user_bo","email":null,"name":null}}"#,
    )
    .unwrap();
    crate::account::session::remove_account_data(&base, &store, &|_| Ok(()), "user_ana").unwrap();
    assert!(base.join("session.json").exists());
    let _ = std::fs::remove_dir_all(&base);
}

fn needs_sign_in_as_ana(
    name: &str,
) -> (
    std::path::PathBuf,
    Arc<MemoryStore>,
    crate::account::session::Session,
) {
    let base = std::env::temp_dir().join(format!("wt-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(base.join("session.json"), ANA_SESSION).unwrap();
    let store = Arc::new(MemoryStore::default());
    let cfg = AuthConfig::parse(
        Some("https://clerk.example.com".into()),
        Some("c".into()),
        None,
    );
    let (s, dir) = crate::account::session::Session::load(
        base.clone(),
        cfg,
        Box::new(SharedStore(store.clone(), Default::default())),
        no_calendar(),
    );
    assert_eq!(s.view().status, AuthStatus::NeedsSignIn);
    assert_eq!(
        dir,
        crate::account::session::account_profile(&base, "user_ana")
    );
    (base, store, s)
}

const ANA_SESSION: &[u8] =
    br#"{"account":{"id":"user_ana","email":"ana@example.com","name":null}}"#;

#[test]
fn a_failed_re_sign_in_keeps_the_previous_saved_session() {
    let (base, store, s) = needs_sign_in_as_ana("resign-fails");
    let generation = s.begin_pending(AuthMode::SignIn).unwrap();
    let (account, tokens) = ana();
    let r = s.commit_sign_in(generation, account, &tokens, &|_| {
        Err("database busy".into())
    });
    assert!(r.is_err());
    assert_eq!(
        std::fs::read(base.join("session.json")).unwrap(),
        ANA_SESSION
    );
    assert_eq!(store.load("user_ana").unwrap(), None);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn another_account_cannot_take_over_a_profile_that_needs_sign_in() {
    let (base, store, s) = needs_sign_in_as_ana("takeover");
    let generation = s.begin_pending(AuthMode::SignIn).unwrap();
    let opened = Mutex::new(false);
    let bo = auth::Account {
        id: "user_bo".into(),
        email: Some("bo@example.com".into()),
        name: None,
    };
    let r = s.commit_sign_in(generation, bo, &ana().1, &|_| {
        *opened.lock().unwrap() = true;
        Ok(())
    });
    assert!(matches!(r, Err(AuthError::Busy(m)) if m.contains("ana@example.com")));
    assert!(!*opened.lock().unwrap());
    assert_eq!(store.load("user_bo").unwrap(), None);
    assert_eq!(
        std::fs::read(base.join("session.json")).unwrap(),
        ANA_SESSION
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_pending_sign_out_never_reopens_the_account_even_if_cleanup_keeps_failing() {
    let base = std::env::temp_dir().join(format!("wt-reopen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(base.join("session.json"), ANA_SESSION).unwrap();
    std::fs::write(
        base.join("signout-pending.json"),
        br#"{"account_id":"user_ana"}"#,
    )
    .unwrap();
    let store = Arc::new(MemoryStore::default());
    store.save("user_ana", &ana().1).unwrap();
    let locked = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let cfg = AuthConfig::parse(
        Some("https://clerk.example.com".into()),
        Some("c".into()),
        None,
    );
    let (s, dir) = crate::account::session::Session::load(
        base.clone(),
        cfg,
        Box::new(SharedStore(store.clone(), locked)),
        no_calendar(),
    );
    assert_eq!(dir, crate::account::session::local_profile(&base));
    assert_eq!(s.view().status, AuthStatus::SignedOut);
    assert!(s.view().account.is_none());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn an_unreadable_sign_out_marker_is_treated_as_pending_not_absent() {
    let base = std::env::temp_dir().join(format!("wt-badmarker-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("signout-pending.json")).unwrap();
    std::fs::write(base.join("session.json"), ANA_SESSION).unwrap();
    let store = MemoryStore::default();
    store.save("user_ana", &ana().1).unwrap();
    let cfg = AuthConfig::parse(
        Some("https://clerk.example.com".into()),
        Some("c".into()),
        None,
    );
    let (s, dir) =
        crate::account::session::Session::load(base.clone(), cfg, Box::new(store), no_calendar());
    assert_eq!(dir, crate::account::session::local_profile(&base));
    assert_ne!(s.view().status, AuthStatus::SignedIn);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn sign_out_keeps_the_accounts_data_apart_and_clears_its_access() {
    use crate::account::session::{account_profile, finish_sign_out};
    let (base, store, s) = session_at("keep-data");
    let generation = s.begin_pending(AuthMode::SignIn).unwrap();
    let (account, tokens) = ana();
    s.commit_sign_in(generation, account, &tokens, &|d| {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())
    })
    .unwrap();
    let ana_dir = account_profile(&base, "user_ana");
    Engine::open(&ana_dir.join("work-time.db"), 0)
        .unwrap()
        .task_create(0, "Ana's private task", None)
        .unwrap();

    finish_sign_out(&base, store.as_ref(), &|_| Ok(()), "user_ana", false).unwrap();
    assert_eq!(store.load("user_ana").unwrap(), None, "credentials cleared");
    assert!(!base.join("session.json").exists(), "no active session");
    assert!(!base.join("signout-pending.json").exists());
    assert!(
        ana_dir.join("work-time.db").exists(),
        "the only copy is kept"
    );

    // A different account gets its own profile and never sees Ana's task.
    let bo_dir = account_profile(&base, "user_bo");
    std::fs::create_dir_all(&bo_dir).unwrap();
    let bo = Engine::open(&bo_dir.join("work-time.db"), 0).unwrap();
    assert!(bo.tasks().unwrap().is_empty());
    // Ana signing in again finds her task.
    let ana_again = Engine::open(&ana_dir.join("work-time.db"), 0).unwrap();
    let titles: Vec<_> = ana_again
        .tasks()
        .unwrap()
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(titles, vec!["Ana's private task".to_string()]);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn an_interrupted_sign_out_finishes_without_deleting_the_kept_data() {
    let (base, store, _) = session_at("keep-crash");
    let dir = crate::account::session::account_profile(&base, "user_ana");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("work-time.db"), b"ana's data").unwrap();
    std::fs::write(base.join("session.json"), ANA_SESSION).unwrap();
    std::fs::write(
        base.join("signout-pending.json"),
        br#"{"account_id":"user_ana","delete_data":false}"#,
    )
    .unwrap();
    store.save("user_ana", &ana().1).unwrap();
    let cfg = AuthConfig::parse(
        Some("https://clerk.example.com".into()),
        Some("c".into()),
        None,
    );
    let (s, opened) = crate::account::session::Session::load(
        base.clone(),
        cfg,
        Box::new(SharedStore(store.clone(), Default::default())),
        no_calendar(),
    );
    assert_eq!(opened, crate::account::session::local_profile(&base));
    assert!(
        s.view()
            .message
            .unwrap()
            .contains("may stay active on the server")
    );
    assert_eq!(s.view().status, AuthStatus::SignedOut);
    assert!(dir.join("work-time.db").exists());
    assert_eq!(store.load("user_ana").unwrap(), None);
    assert!(!base.join("session.json").exists());
    let _ = std::fs::remove_dir_all(&base);
}
