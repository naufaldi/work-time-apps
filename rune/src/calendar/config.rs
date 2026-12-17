//! Public identifiers and fixed Google endpoints. A local stand-in may replace the endpoints
//! only in debug builds and only on this computer (loopback), for tests.

use url::Url;

use super::CalendarError;

/// The single read-only events scope (TRD §6.5 candidate). Never a write scope.
pub const CALENDAR_SCOPE: &str = "https://www.googleapis.com/auth/calendar.events.owned.readonly";
pub const SCOPES: &str =
    "openid email https://www.googleapis.com/auth/calendar.events.owned.readonly";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    pub authorize: Url,
    pub token: Url,
    pub revoke: Url,
    /// Base of the Calendar API, ending in `/calendar/v3/`.
    pub api: Url,
    pub issuers: Vec<String>,
}

impl Endpoints {
    pub fn google() -> Self {
        let u = |s: &str| Url::parse(s).expect("static Google URL");
        Self {
            authorize: u("https://accounts.google.com/o/oauth2/v2/auth"),
            token: u("https://oauth2.googleapis.com/token"),
            revoke: u("https://oauth2.googleapis.com/revoke"),
            api: u("https://www.googleapis.com/calendar/v3/"),
            issuers: vec![
                "https://accounts.google.com".into(),
                "accounts.google.com".into(),
            ],
        }
    }

    fn stand_in(base: &Url) -> Result<Self, CalendarError> {
        let join = |p: &str| {
            base.join(p).map_err(|_| {
                CalendarError::Unconfigured("The Google stand-in URL isn't valid.".into())
            })
        };
        Ok(Self {
            authorize: join("o/oauth2/v2/auth")?,
            token: join("token")?,
            revoke: join("revoke")?,
            api: join("calendar/v3/")?,
            issuers: vec![base.as_str().trim_end_matches('/').to_string()],
        })
    }
}

/// Public client id (and the optional desktop-client secret Google issues, which it documents
/// as not confidential). Neither is ever committed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarConfig {
    pub client_id: String,
    pub client_secret: Option<String>,
    pub endpoints: Endpoints,
}

fn loopback(url: &Url) -> bool {
    matches!(
        url.host_str(),
        Some("127.0.0.1") | Some("localhost") | Some("[::1]")
    )
}

impl CalendarConfig {
    /// Runtime environment first, then values baked in at build time.
    pub fn from_env() -> Result<Self, CalendarError> {
        let read = |runtime: &str, built: Option<&'static str>| {
            std::env::var(runtime)
                .ok()
                .or_else(|| built.map(str::to_string))
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let stand_in = std::env::var("WORK_TIME_GOOGLE_STANDIN_URL")
            .ok()
            .filter(|v| !v.trim().is_empty());
        Self::parse(
            read(
                "WORK_TIME_GOOGLE_CLIENT_ID",
                option_env!("WORK_TIME_GOOGLE_CLIENT_ID"),
            ),
            read(
                "WORK_TIME_GOOGLE_CLIENT_SECRET",
                option_env!("WORK_TIME_GOOGLE_CLIENT_SECRET"),
            ),
            stand_in,
            cfg!(debug_assertions),
        )
    }

    pub fn parse(
        client_id: Option<String>,
        client_secret: Option<String>,
        stand_in: Option<String>,
        debug_build: bool,
    ) -> Result<Self, CalendarError> {
        let Some(client_id) = client_id else {
            return Err(CalendarError::Unconfigured(
                "Calendar isn't set up in this build yet. It needs a Google OAuth client id."
                    .into(),
            ));
        };
        let endpoints = match stand_in {
            Some(s) if debug_build => {
                let base = Url::parse(s.trim()).map_err(|_| {
                    CalendarError::Unconfigured("The Google stand-in URL isn't valid.".into())
                })?;
                if base.scheme() != "http" || !loopback(&base) {
                    return Err(CalendarError::Unconfigured(
                        "The Google stand-in must run on this computer.".into(),
                    ));
                }
                let mut base = base;
                if !base.path().ends_with('/') {
                    let p = format!("{}/", base.path());
                    base.set_path(&p);
                }
                Endpoints::stand_in(&base)?
            }
            _ => Endpoints::google(),
        };
        Ok(Self {
            client_id,
            client_secret,
            endpoints,
        })
    }
}
