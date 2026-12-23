//! Clerk-hosted sign-in and registration through the system browser (TRD §6.2, D18).
//! A standard OAuth 2.0 / OIDC public client: PKCE (S256), `state`, `nonce`, loopback redirect.
//! Tokens stay in this module and the OS credential store; the window only sees [`AuthView`].

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

pub const SCOPES: &str = "openid email profile";
const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    #[error("{0}")]
    Unconfigured(String),
    #[error("Couldn't reach the sign-in service: {0}")]
    Network(String),
    #[error("Sign-in was cancelled.")]
    Cancelled,
    #[error("Sign-in was declined in the browser.")]
    Denied,
    #[error("The browser returned a response this sign-in didn't start, so it was ignored.")]
    StateMismatch,
    #[error("The sign-in service returned a token this app can't trust: {0}")]
    InvalidToken(String),
    #[error("Couldn't keep the sign-in in the system keychain: {0}")]
    Storage(String),
    #[error("{0}")]
    Busy(String),
    #[error("Your sign-in ended. Sign in again to keep syncing.")]
    SessionEnded,
}

/// Public identifiers only. The Clerk secret key never belongs in this app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthConfig {
    pub issuer: Url,
    pub client_id: String,
    pub sign_up_url: Option<Url>,
}

fn is_loopback(url: &Url) -> bool {
    matches!(
        url.host_str(),
        Some("127.0.0.1") | Some("localhost") | Some("[::1]")
    )
}

/// Provider URLs must be https. Plain http to this computer is allowed only in debug builds,
/// for the local fake provider used by tests; release builds always require https.
pub(crate) fn secure_url(url: &Url) -> bool {
    url.scheme() == "https"
        || (cfg!(debug_assertions) && url.scheme() == "http" && is_loopback(url))
}

impl AuthConfig {
    pub fn from_env() -> Result<Self, AuthError> {
        let runtime = [
            "WORK_TIME_CLERK_ISSUER",
            "WORK_TIME_CLERK_CLIENT_ID",
            "WORK_TIME_CLERK_SIGN_UP_URL",
        ]
        .map(super::runtime_setting);
        Self::resolve(
            runtime.each_ref().map(|v| v.as_deref()),
            [
                option_env!("WORK_TIME_CLERK_ISSUER"),
                option_env!("WORK_TIME_CLERK_CLIENT_ID"),
                option_env!("WORK_TIME_CLERK_SIGN_UP_URL"),
            ],
            cfg!(debug_assertions),
        )
    }

    pub(super) fn resolve(
        runtime: [Option<&str>; 3],
        built: [Option<&str>; 3],
        development: bool,
    ) -> Result<Self, AuthError> {
        let values = if runtime.iter().any(Option::is_some) {
            runtime
        } else if built.iter().any(Option::is_some) || !development {
            built
        } else {
            [
                Some("https://climbing-lark-9208.clerk.accounts.dev"),
                Some("jsHTSI7po9JUD9FO"),
                Some("https://climbing-lark-9208.accounts.dev/sign-up"),
            ]
        };
        let [issuer, client, sign_up] = values.map(|v| {
            v.map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        });
        Self::parse(issuer, client, sign_up)
    }

    pub fn parse(
        issuer: Option<String>,
        client_id: Option<String>,
        sign_up: Option<String>,
    ) -> Result<Self, AuthError> {
        let (Some(issuer), Some(client_id)) = (issuer, client_id) else {
            return Err(AuthError::Unconfigured(
                "Sign-in isn't set up in this build yet. It needs a Clerk instance (issuer URL and OAuth client id).".into(),
            ));
        };
        let issuer = Url::parse(&issuer)
            .map_err(|_| AuthError::Unconfigured("The Clerk issuer isn't a valid URL.".into()))?;
        if !secure_url(&issuer)
            || !issuer.username().is_empty()
            || issuer.password().is_some()
            || issuer.query().is_some()
            || issuer.fragment().is_some()
        {
            return Err(AuthError::Unconfigured(
                "Use the Clerk HTTPS issuer without credentials, a query or a fragment.".into(),
            ));
        }
        let sign_up_url = match sign_up {
            Some(s) => {
                let u = Url::parse(&s).map_err(|_| {
                    AuthError::Unconfigured("The Clerk sign-up URL isn't a valid URL.".into())
                })?;
                if !secure_url(&u) {
                    return Err(AuthError::Unconfigured(
                        "The Clerk sign-up URL must use https.".into(),
                    ));
                }
                Some(u)
            }
            None => None,
        };
        Ok(Self {
            issuer,
            client_id,
            sign_up_url,
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Discovery {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub userinfo_endpoint: Option<String>,
    pub revocation_endpoint: Option<String>,
}

fn http_err(e: ureq::Error) -> AuthError {
    match e {
        ureq::Error::Status(code, _) => AuthError::Network(format!("HTTP {code}")),
        ureq::Error::Transport(t) => AuthError::Network(t.kind().to_string()),
    }
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(HTTP_TIMEOUT)
        .redirects(0)
        .build()
}

pub fn discover(cfg: &AuthConfig) -> Result<Discovery, AuthError> {
    let mut url = cfg.issuer.clone();
    let path = format!(
        "{}/.well-known/openid-configuration",
        url.path().trim_end_matches('/')
    );
    url.set_path(&path);
    let d: Discovery = agent()
        .get(url.as_str())
        .call()
        .map_err(http_err)?
        .into_json()
        .map_err(|e| AuthError::Network(e.to_string()))?;
    if d.issuer.trim_end_matches('/') != cfg.issuer.as_str().trim_end_matches('/') {
        return Err(AuthError::InvalidToken(
            "discovery issuer doesn't match".into(),
        ));
    }
    let endpoints = [
        Some(&d.authorization_endpoint),
        Some(&d.token_endpoint),
        d.userinfo_endpoint.as_ref(),
        d.revocation_endpoint.as_ref(),
    ];
    for e in endpoints.into_iter().flatten() {
        let ok = Url::parse(e)
            .map(|u| secure_url(&u) && u.origin() == cfg.issuer.origin())
            .unwrap_or(false);
        if !ok {
            return Err(AuthError::InvalidToken(
                "a Clerk endpoint isn't on the issuer's https origin".into(),
            ));
        }
    }
    Ok(d)
}

pub fn random_token(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("OS random source unavailable");
    URL_SAFE_NO_PAD.encode(buf)
}

pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AuthMode {
    SignIn,
    Register,
}

/// One browser round trip. Dropping it closes the loopback listener.
pub struct PendingLogin {
    pub state: String,
    pub nonce: String,
    pub verifier: String,
    pub redirect_uri: String,
    pub browser_url: Url,
    listener: TcpListener,
}

pub fn begin(
    cfg: &AuthConfig,
    disc: &Discovery,
    mode: AuthMode,
) -> Result<PendingLogin, AuthError> {
    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|e| AuthError::Network(e.to_string()))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| AuthError::Network(e.to_string()))?;
    let port = listener
        .local_addr()
        .map_err(|e| AuthError::Network(e.to_string()))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");
    let state = random_token(32);
    let nonce = random_token(32);
    let verifier = random_token(48);
    let mut authorize = Url::parse(&disc.authorization_endpoint)
        .map_err(|_| AuthError::Network("bad authorization endpoint".into()))?;
    authorize
        .query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &cfg.client_id)
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("scope", SCOPES)
        .append_pair("state", &state)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &pkce_challenge(&verifier))
        .append_pair("code_challenge_method", "S256");
    let browser_url = match (mode, &cfg.sign_up_url) {
        (AuthMode::Register, Some(sign_up)) => {
            let mut consent = sign_up.clone();
            consent.set_path("/oauth-consent");
            consent.set_query(authorize.query());
            consent.set_fragment(None);
            let mut u = sign_up.clone();
            u.query_pairs_mut()
                .append_pair("redirect_url", consent.as_str());
            u
        }
        _ => authorize,
    };
    Ok(PendingLogin {
        state,
        nonce,
        verifier,
        redirect_uri,
        browser_url,
        listener,
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum Callback {
    Code(String),
    Error(String),
}

/// Parses `GET /callback?...` and checks `state` before anything else is trusted.
pub fn parse_callback(
    request_line: &str,
    expected_state: &str,
) -> Option<Result<Callback, AuthError>> {
    let mut parts = request_line.split_whitespace();
    if parts.next() != Some("GET") {
        return None;
    }
    let target = parts.next()?;
    let url = Url::parse(&format!("http://127.0.0.1{target}")).ok()?;
    if url.path() != "/callback" {
        return None;
    }
    let get = |k: &str| {
        url.query_pairs()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.into_owned())
    };
    if get("state").as_deref() != Some(expected_state) {
        return Some(Err(AuthError::StateMismatch));
    }
    if let Some(err) = get("error") {
        return Some(Ok(Callback::Error(err)));
    }
    get("code").map(|c| Ok(Callback::Code(c)))
}

pub(crate) fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>Work Time</title><body style=\"font:16px system-ui;margin:15vh auto;max-width:28rem;text-align:center;color:#17171c;background:#f6f2e9\"><h1 style=\"font-size:22px\">{body}</h1><p>You can close this tab and return to Work Time.</p></body>"
    );
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{page}",
        page.len()
    );
    // The whole request was read, so closing sends a clean FIN instead of a reset that
    // would make the browser drop this page.
    let _ = stream.flush();
    let _ = stream.shutdown(std::net::Shutdown::Write);
}

const CALLBACK_MAX_BYTES: usize = 8 * 1024;
const CALLBACK_READ_LIMIT: Duration = Duration::from_secs(3);

/// Reads the whole request head (up to the blank line) with a byte cap and one deadline
/// for the whole read, and returns only its first line. Unread headers left in the socket
/// make the close a TCP reset, which browsers on Windows show as ERR_CONNECTION_RESET.
/// An oversized, slow, silent or cut-off request yields `None`, so it can't hold or finish
/// the sign-in.
pub(crate) fn read_request_line(stream: &mut TcpStream) -> Option<String> {
    stream.set_nonblocking(false).ok()?;
    let end = Instant::now() + CALLBACK_READ_LIMIT;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let left = end.checked_duration_since(Instant::now())?;
        stream
            .set_read_timeout(Some(left.max(Duration::from_millis(1))))
            .ok()?;
        let room = (CALLBACK_MAX_BYTES - buf.len()).min(chunk.len());
        let n = stream.read(&mut chunk[..room]).ok()?;
        if n == 0 {
            return None;
        }
        let from = buf.len().saturating_sub(3);
        buf.extend_from_slice(&chunk[..n]);
        if buf[from..].windows(4).any(|w| w == b"\r\n\r\n") {
            let i = buf.windows(2).position(|w| w == b"\r\n")?;
            return String::from_utf8(buf[..i].to_vec()).ok();
        }
        if buf.len() >= CALLBACK_MAX_BYTES {
            return None;
        }
    }
}

impl PendingLogin {
    /// Waits for the browser to return. `cancelled` is polled so the user (or a sign-out) can stop it.
    pub fn wait(
        &self,
        cancelled: &dyn Fn() -> bool,
        timeout: Duration,
    ) -> Result<String, AuthError> {
        let end = Instant::now() + timeout;
        loop {
            if cancelled() {
                return Err(AuthError::Cancelled);
            }
            if Instant::now() >= end {
                return Err(AuthError::Cancelled);
            }
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    let Some(line) = read_request_line(&mut stream) else {
                        continue;
                    };
                    match parse_callback(&line, &self.state) {
                        None => respond(&mut stream, "404 Not Found", "Nothing here"),
                        Some(Err(e)) => {
                            respond(
                                &mut stream,
                                "400 Bad Request",
                                "This sign-in link doesn't match",
                            );
                            return Err(e);
                        }
                        Some(Ok(Callback::Error(code))) => {
                            respond(&mut stream, "200 OK", "Sign-in didn't finish");
                            return Err(if code == "access_denied" {
                                AuthError::Denied
                            } else {
                                AuthError::Network(code)
                            });
                        }
                        Some(Ok(Callback::Code(code))) => {
                            respond(
                                &mut stream,
                                "200 OK",
                                "Back to Work Time to finish signing in",
                            );
                            return Ok(code);
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(100))
                }
                Err(e) => return Err(AuthError::Network(e.to_string())),
            }
        }
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<i64>,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tokens { .. }")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub email: Option<String>,
    pub name: Option<String>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    id_token: Option<String>,
    expires_in: Option<i64>,
}

#[derive(Deserialize)]
struct IdClaims {
    iss: String,
    sub: String,
    aud: serde_json::Value,
    exp: i64,
    nonce: Option<String>,
    email: Option<String>,
    name: Option<String>,
}

/// The ID token came straight from the token endpoint over TLS, so its claims are checked
/// (issuer, audience, expiry, nonce) without a signature check (OIDC Core §3.1.3.7).
fn check_id_token(
    id_token: &str,
    cfg: &AuthConfig,
    disc: &Discovery,
    nonce: &str,
    now_s: i64,
) -> Result<IdClaims, AuthError> {
    let payload = id_token
        .split('.')
        .nth(1)
        .ok_or_else(|| AuthError::InvalidToken("malformed ID token".into()))?;
    let bytes = URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .map_err(|_| AuthError::InvalidToken("malformed ID token".into()))?;
    let claims: IdClaims = serde_json::from_slice(&bytes)
        .map_err(|_| AuthError::InvalidToken("unreadable ID token".into()))?;
    if claims.iss.trim_end_matches('/') != disc.issuer.trim_end_matches('/') {
        return Err(AuthError::InvalidToken("issuer mismatch".into()));
    }
    let aud_ok = match &claims.aud {
        serde_json::Value::String(a) => a == &cfg.client_id,
        serde_json::Value::Array(a) => a.iter().any(|v| v.as_str() == Some(cfg.client_id.as_str())),
        _ => false,
    };
    if !aud_ok {
        return Err(AuthError::InvalidToken("audience mismatch".into()));
    }
    if claims.exp + 60 < now_s {
        return Err(AuthError::InvalidToken("ID token expired".into()));
    }
    if claims.nonce.as_deref() != Some(nonce) {
        return Err(AuthError::InvalidToken("nonce mismatch".into()));
    }
    Ok(claims)
}

#[derive(Deserialize)]
struct UserInfo {
    sub: String,
    email: Option<String>,
    name: Option<String>,
}

pub fn exchange(
    cfg: &AuthConfig,
    disc: &Discovery,
    pending: &PendingLogin,
    code: &str,
    now_ms: i64,
) -> Result<(Tokens, Account), AuthError> {
    let res: TokenResponse = agent()
        .post(&disc.token_endpoint)
        .send_form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &pending.redirect_uri),
            ("client_id", &cfg.client_id),
            ("code_verifier", &pending.verifier),
        ])
        .map_err(http_err)?
        .into_json()
        .map_err(|e| AuthError::Network(e.to_string()))?;
    let id_token = res
        .id_token
        .as_deref()
        .ok_or_else(|| AuthError::InvalidToken("no ID token returned".into()))?;
    let claims = check_id_token(id_token, cfg, disc, &pending.nonce, now_ms / 1000)?;
    let mut account = Account {
        id: claims.sub.clone(),
        email: claims.email,
        name: claims.name,
    };
    if let Some(ep) = &disc.userinfo_endpoint
        && let Ok(resp) = agent()
            .get(ep)
            .set("Authorization", &format!("Bearer {}", res.access_token))
            .call()
        && let Ok(info) = resp.into_json::<UserInfo>()
    {
        if info.sub != claims.sub {
            return Err(AuthError::InvalidToken("userinfo subject mismatch".into()));
        }
        account.email = info.email.or(account.email);
        account.name = info.name.or(account.name);
    }
    let tokens = Tokens {
        access_token: res.access_token,
        refresh_token: res.refresh_token,
        expires_at: res.expires_in.map(|s| now_ms + s * 1000),
    };
    Ok((tokens, account))
}

#[derive(Deserialize)]
struct RefreshResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<i64>,
}

/// Renews the access token with the refresh token, which Clerk rotates on every use (TRD §6.3).
/// `invalid_grant` (revoked, reused or removed) ends the session; anything else is transient.
pub fn refresh(
    cfg: &AuthConfig,
    disc: &Discovery,
    refresh_token: &str,
    now_ms: i64,
) -> Result<Tokens, AuthError> {
    let res = agent().post(&disc.token_endpoint).send_form(&[
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("client_id", &cfg.client_id),
    ]);
    let res: RefreshResponse = match res {
        Ok(r) => r
            .into_json()
            .map_err(|e| AuthError::Network(e.to_string()))?,
        Err(ureq::Error::Status(code, r)) if (400..500).contains(&code) => {
            let body: serde_json::Value = r.into_json().unwrap_or_default();
            return Err(match body.get("error").and_then(|e| e.as_str()) {
                Some("invalid_grant") | Some("invalid_client") | Some("unauthorized_client") => {
                    AuthError::SessionEnded
                }
                _ => AuthError::Network(format!("HTTP {code}")),
            });
        }
        Err(e) => return Err(http_err(e)),
    };
    Ok(Tokens {
        access_token: res.access_token,
        refresh_token: res
            .refresh_token
            .or_else(|| Some(refresh_token.to_string())),
        expires_at: res.expires_in.map(|s| now_ms + s * 1000),
    })
}

/// Best effort: revokes the refresh token at Clerk. Failure only changes the message shown.
pub fn revoke(cfg: &AuthConfig, disc: &Discovery, tokens: &Tokens) -> Result<(), AuthError> {
    let ep = disc
        .revocation_endpoint
        .as_deref()
        .ok_or_else(|| AuthError::Network("no revocation endpoint".into()))?;
    let token = tokens
        .refresh_token
        .as_deref()
        .unwrap_or(&tokens.access_token);
    let hint = if tokens.refresh_token.is_some() {
        "refresh_token"
    } else {
        "access_token"
    };
    agent()
        .post(ep)
        .send_form(&[
            ("token", token),
            ("token_type_hint", hint),
            ("client_id", &cfg.client_id),
        ])
        .map_err(http_err)?;
    Ok(())
}

/// Profile folder name for an account id; the core crate owns where profiles live.
pub use work_time_core::profile::profile_key;

pub trait TokenStore: Send + Sync {
    fn save(&self, account_id: &str, tokens: &Tokens) -> Result<(), AuthError>;
    fn load(&self, account_id: &str) -> Result<Option<Tokens>, AuthError>;
    fn delete(&self, account_id: &str) -> Result<(), AuthError>;
}

/// macOS Keychain, Windows Credential Manager (Linux kernel keyring for development).
pub struct KeyringStore {
    pub service: String,
}

impl KeyringStore {
    fn entry(&self, account_id: &str) -> Result<keyring::Entry, AuthError> {
        keyring::Entry::new(&self.service, &format!("clerk:{account_id}"))
            .map_err(|e| AuthError::Storage(e.to_string()))
    }
}

impl TokenStore for KeyringStore {
    fn save(&self, account_id: &str, tokens: &Tokens) -> Result<(), AuthError> {
        let json = serde_json::to_string(tokens).map_err(|e| AuthError::Storage(e.to_string()))?;
        self.entry(account_id)?
            .set_password(&json)
            .map_err(|e| AuthError::Storage(e.to_string()))
    }

    fn load(&self, account_id: &str) -> Result<Option<Tokens>, AuthError> {
        match self.entry(account_id)?.get_password() {
            Ok(json) => Ok(serde_json::from_str(&json).ok()),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(AuthError::Storage(e.to_string())),
        }
    }

    fn delete(&self, account_id: &str) -> Result<(), AuthError> {
        match self.entry(account_id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(AuthError::Storage(e.to_string())),
        }
    }
}

#[derive(Default)]
pub struct MemoryStore(std::sync::Mutex<std::collections::HashMap<String, Tokens>>);

impl TokenStore for MemoryStore {
    fn save(&self, account_id: &str, tokens: &Tokens) -> Result<(), AuthError> {
        self.0
            .lock()
            .map_err(|_| AuthError::Storage("poisoned".into()))?
            .insert(account_id.into(), tokens.clone());
        Ok(())
    }
    fn load(&self, account_id: &str) -> Result<Option<Tokens>, AuthError> {
        Ok(self
            .0
            .lock()
            .map_err(|_| AuthError::Storage("poisoned".into()))?
            .get(account_id)
            .cloned())
    }
    fn delete(&self, account_id: &str) -> Result<(), AuthError> {
        self.0
            .lock()
            .map_err(|_| AuthError::Storage("poisoned".into()))?
            .remove(account_id);
        Ok(())
    }
}

/// Where the account session stands, as the Account chip and panel show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AuthStatus {
    /// No Clerk instance in this build: sign-in says so instead of pretending.
    Unconfigured,
    SignedOut,
    /// The browser round trip is open.
    Pending,
    SignedIn,
    /// This computer holds an account whose sign-in ended; its work stays here.
    NeedsSignIn,
}

/// What the window may know about the session. Never carries a token.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuthView {
    pub status: AuthStatus,
    pub mode: Option<AuthMode>,
    pub account: Option<Account>,
    pub message: Option<String>,
}
