//! The Google side: a separate OAuth grant (PKCE, loopback redirect) and a Calendar client
//! that can only list events. There is no code path that writes to the Calendar API.

use std::net::TcpListener;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use url::Url;

use super::CalendarError;
use super::config::{CALENDAR_SCOPE, CalendarConfig, SCOPES};
use super::filter::RawEvent;
use super::oauth::{self as auth, Callback, Tokens};

const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10 * 60);

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(HTTP_TIMEOUT)
        .redirects(0)
        .build()
}

/// One browser round trip for the Calendar grant. Dropping it closes the loopback listener.
pub struct PendingConnect {
    pub state: String,
    pub nonce: String,
    pub verifier: String,
    pub redirect_uri: String,
    pub browser_url: Url,
    listener: TcpListener,
}

pub fn begin(
    cfg: &CalendarConfig,
    login_hint: Option<&str>,
) -> Result<PendingConnect, CalendarError> {
    let net = |e: std::io::Error| CalendarError::Network(e.to_string());
    let listener = TcpListener::bind("127.0.0.1:0").map_err(net)?;
    listener.set_nonblocking(true).map_err(net)?;
    let port = listener.local_addr().map_err(net)?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");
    let state = auth::random_token(32);
    let nonce = auth::random_token(32);
    let verifier = auth::random_token(48);
    let mut url = cfg.endpoints.authorize.clone();
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("response_type", "code")
            .append_pair("client_id", &cfg.client_id)
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("scope", SCOPES)
            .append_pair("state", &state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge", &auth::pkce_challenge(&verifier))
            .append_pair("code_challenge_method", "S256")
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent select_account");
        if let Some(hint) = login_hint.filter(|h| !h.is_empty()) {
            q.append_pair("login_hint", hint);
        }
    }
    Ok(PendingConnect {
        state,
        nonce,
        verifier,
        redirect_uri,
        browser_url: url,
        listener,
    })
}

impl PendingConnect {
    /// Waits for the browser to return; `cancelled` is polled so Cancel or Disconnect stops it.
    pub fn wait(
        &self,
        cancelled: &dyn Fn() -> bool,
        timeout: Duration,
    ) -> Result<String, CalendarError> {
        let end = Instant::now() + timeout;
        loop {
            if cancelled() || Instant::now() >= end {
                return Err(CalendarError::Cancelled);
            }
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    let Some(line) = auth::read_request_line(&mut stream) else {
                        continue;
                    };
                    match auth::parse_callback(&line, &self.state) {
                        None => auth::respond(&mut stream, "404 Not Found", "Nothing here"),
                        Some(Err(_)) => {
                            auth::respond(
                                &mut stream,
                                "400 Bad Request",
                                "This link doesn't match",
                            );
                            return Err(CalendarError::StateMismatch);
                        }
                        Some(Ok(Callback::Error(code))) => {
                            auth::respond(&mut stream, "200 OK", "Calendar wasn't connected");
                            return Err(if code == "access_denied" {
                                CalendarError::Denied
                            } else {
                                CalendarError::Network(code)
                            });
                        }
                        Some(Ok(Callback::Code(code))) => {
                            auth::respond(
                                &mut stream,
                                "200 OK",
                                "Back to Work Time to finish connecting Calendar",
                            );
                            return Ok(code);
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(100))
                }
                Err(e) => return Err(CalendarError::Network(e.to_string())),
            }
        }
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    id_token: Option<String>,
    expires_in: Option<i64>,
    scope: Option<String>,
}

#[derive(Deserialize)]
struct ErrorBody {
    error: Option<String>,
}

#[derive(Deserialize)]
struct IdClaims {
    iss: String,
    sub: String,
    aud: serde_json::Value,
    exp: i64,
    nonce: Option<String>,
    email: Option<String>,
}

/// The Google account the user picked in the consent screen (P20).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoogleAccount {
    pub sub: String,
    pub email: Option<String>,
}

fn token_error(e: ureq::Error) -> CalendarError {
    match e {
        ureq::Error::Status(code, resp) => {
            let body: Option<ErrorBody> = resp.into_json().ok();
            match body.and_then(|b| b.error).as_deref() {
                Some("invalid_grant") => CalendarError::Revoked,
                Some(other) => CalendarError::Network(format!("HTTP {code} {other}")),
                None => CalendarError::Network(format!("HTTP {code}")),
            }
        }
        ureq::Error::Transport(t) => CalendarError::Network(t.kind().to_string()),
    }
}

fn granted(scope: Option<&str>) -> bool {
    scope.is_some_and(|s| s.split_whitespace().any(|x| x == CALENDAR_SCOPE))
}

/// The ID token came straight from the token endpoint over TLS, so its claims are checked
/// (issuer, audience, expiry, nonce) without a signature check.
fn check_id_token(
    id_token: &str,
    cfg: &CalendarConfig,
    nonce: &str,
    now_s: i64,
) -> Result<GoogleAccount, CalendarError> {
    let bad = |m: &str| CalendarError::InvalidToken(m.into());
    let payload = id_token
        .split('.')
        .nth(1)
        .ok_or_else(|| bad("malformed ID token"))?;
    let bytes = URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .map_err(|_| bad("malformed ID token"))?;
    let c: IdClaims = serde_json::from_slice(&bytes).map_err(|_| bad("unreadable ID token"))?;
    if !cfg
        .endpoints
        .issuers
        .iter()
        .any(|i| i == c.iss.trim_end_matches('/'))
    {
        return Err(bad("issuer mismatch"));
    }
    let aud_ok = match &c.aud {
        serde_json::Value::String(a) => a == &cfg.client_id,
        serde_json::Value::Array(a) => a.iter().any(|v| v.as_str() == Some(cfg.client_id.as_str())),
        _ => false,
    };
    if !aud_ok {
        return Err(bad("audience mismatch"));
    }
    if c.exp + 60 < now_s {
        return Err(bad("ID token expired"));
    }
    if c.nonce.as_deref() != Some(nonce) {
        return Err(bad("nonce mismatch"));
    }
    Ok(GoogleAccount {
        sub: c.sub,
        email: c.email,
    })
}

fn token_form<'a>(
    cfg: &'a CalendarConfig,
    mut form: Vec<(&'a str, &'a str)>,
) -> Vec<(&'a str, &'a str)> {
    form.push(("client_id", &cfg.client_id));
    if let Some(secret) = &cfg.client_secret {
        form.push(("client_secret", secret));
    }
    form
}

/// Exchanges the code. A grant without the calendar scope (granular consent unticked) is
/// refused and revoked, so nothing is stored.
pub fn exchange(
    cfg: &CalendarConfig,
    pending: &PendingConnect,
    code: &str,
    now_ms: i64,
) -> Result<(Tokens, GoogleAccount), CalendarError> {
    let form = token_form(
        cfg,
        vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &pending.redirect_uri),
            ("code_verifier", &pending.verifier),
        ],
    );
    let res: TokenResponse = agent()
        .post(cfg.endpoints.token.as_str())
        .send_form(&form)
        .map_err(token_error)?
        .into_json()
        .map_err(|e| CalendarError::Network(e.to_string()))?;
    let tokens = Tokens {
        access_token: res.access_token,
        refresh_token: res.refresh_token,
        expires_at: res.expires_in.map(|s| now_ms + s * 1000),
    };
    if !granted(res.scope.as_deref()) {
        let _ = revoke(cfg, &tokens);
        return Err(CalendarError::NotGranted);
    }
    let id_token = res
        .id_token
        .as_deref()
        .ok_or_else(|| CalendarError::InvalidToken("no ID token returned".into()))?;
    let account = check_id_token(id_token, cfg, &pending.nonce, now_ms / 1000)?;
    Ok((tokens, account))
}

/// Renews the access token. `invalid_grant` means the grant was removed in the Google Account.
pub fn refresh(
    cfg: &CalendarConfig,
    tokens: &Tokens,
    now_ms: i64,
) -> Result<Tokens, CalendarError> {
    let Some(rt) = tokens.refresh_token.as_deref() else {
        return Err(CalendarError::Revoked);
    };
    let form = token_form(
        cfg,
        vec![("grant_type", "refresh_token"), ("refresh_token", rt)],
    );
    let res: TokenResponse = agent()
        .post(cfg.endpoints.token.as_str())
        .send_form(&form)
        .map_err(token_error)?
        .into_json()
        .map_err(|e| CalendarError::Network(e.to_string()))?;
    if res.scope.is_some() && !granted(res.scope.as_deref()) {
        return Err(CalendarError::Revoked);
    }
    Ok(Tokens {
        access_token: res.access_token,
        refresh_token: res.refresh_token.or_else(|| tokens.refresh_token.clone()),
        expires_at: res.expires_in.map(|s| now_ms + s * 1000),
    })
}

/// Best effort: revokes the grant at Google's revoke endpoint (app sign-out only).
pub fn revoke(cfg: &CalendarConfig, tokens: &Tokens) -> Result<(), CalendarError> {
    let token = tokens
        .refresh_token
        .as_deref()
        .unwrap_or(&tokens.access_token);
    agent()
        .post(cfg.endpoints.revoke.as_str())
        .send_form(&[("token", token)])
        .map_err(token_error)?;
    Ok(())
}

pub enum ListError {
    Unauthorized,
    /// The fetch became stale before its next request, which was never sent.
    Stale,
    Failed(CalendarError),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EventsPage {
    #[serde(default)]
    items: Vec<RawEvent>,
    next_page_token: Option<String>,
}

fn rfc3339(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

const MAX_PAGES: usize = 4;

/// Lists the primary calendar's events from `from_ms` to `to_ms`. The only Calendar API call
/// this app makes, and it is a GET.
pub fn list_events(
    cfg: &CalendarConfig,
    access_token: &str,
    from_ms: i64,
    to_ms: i64,
    current: &dyn Fn() -> bool,
) -> Result<Vec<RawEvent>, ListError> {
    let url = cfg
        .endpoints
        .api
        .join("calendars/primary/events")
        .map_err(|_| ListError::Failed(CalendarError::Network("bad Calendar API URL".into())))?;
    let mut out = Vec::new();
    let mut page: Option<String> = None;
    for _ in 0..MAX_PAGES {
        if !current() {
            return Err(ListError::Stale);
        }
        let mut req = agent()
            .get(url.as_str())
            .set("Authorization", &format!("Bearer {access_token}"))
            .query("timeMin", &rfc3339(from_ms))
            .query("timeMax", &rfc3339(to_ms))
            .query("singleEvents", "true")
            .query("orderBy", "startTime")
            .query("maxResults", "100");
        if let Some(p) = &page {
            req = req.query("pageToken", p);
        }
        let resp = match req.call() {
            Ok(r) => r,
            Err(ureq::Error::Status(401, _)) => return Err(ListError::Unauthorized),
            Err(ureq::Error::Status(code, _)) => {
                return Err(ListError::Failed(CalendarError::Network(format!(
                    "HTTP {code}"
                ))));
            }
            Err(ureq::Error::Transport(t)) => {
                return Err(ListError::Failed(CalendarError::Network(
                    t.kind().to_string(),
                )));
            }
        };
        let body: EventsPage = resp
            .into_json()
            .map_err(|e| ListError::Failed(CalendarError::Network(e.to_string())))?;
        out.extend(body.items);
        match body.next_page_token {
            Some(p) => page = Some(p),
            None => break,
        }
    }
    Ok(out)
}
