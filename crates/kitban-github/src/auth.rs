use std::fmt;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::{Error, GitHub, Result};

/// How much a sign-in may see. `offline_access` asks for a token that expires
/// and can be refreshed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Boards, and items from public repositories.
    Boards,
    /// Also items from private repositories. GitHub has no read-only scope for
    /// those, so this grants more than Kitban uses.
    PrivateItems,
}

impl Access {
    fn scopes(self) -> &'static str {
        match self {
            Self::Boards => "read:project read:org offline_access",
            Self::PrivateItems => "read:project read:org offline_access repo",
        }
    }
}

const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// The code a user types on GitHub, and the secret half Kitban polls with.
#[derive(Clone, Deserialize)]
pub struct DeviceCode {
    device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    interval: u64,
}

impl DeviceCode {
    /// How long to wait before each poll.
    pub fn interval(&self) -> Duration {
        Duration::from_secs(self.interval)
    }
}

pub enum Poll {
    /// Not approved yet. Wait [`DeviceCode::interval`] and poll again.
    Pending,
    Approved(Token),
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Token {
    pub(crate) access_token: String,
    refresh_token: Option<String>,
    expires_at: Option<Timestamp>,
    private_items: bool,
}

impl Token {
    /// Whether the user granted [`Access::PrivateItems`].
    pub fn sees_private_items(&self) -> bool {
        self.private_items
    }

    /// Whether to refresh before use. Counts the last minutes as expired so
    /// that loading many projects does not outlive its token.
    pub fn needs_refresh(&self, now: Timestamp) -> bool {
        self.expires_at
            .is_some_and(|expiry| expiry.duration_since(now) < SignedDuration::from_mins(5))
    }
}

/// Keeps secrets out of logs.
impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Token")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum TokenAnswer {
    Granted(Grant),
    Refused {
        error: String,
        interval: Option<u64>,
    },
}

#[derive(Deserialize)]
struct Grant {
    access_token: String,
    refresh_token: Option<String>,
    /// Seconds from now.
    expires_in: Option<i64>,
    /// The scopes the user granted, separated by commas.
    #[serde(default)]
    scope: String,
}

impl From<Grant> for Token {
    fn from(grant: Grant) -> Self {
        Self {
            access_token: grant.access_token,
            refresh_token: grant.refresh_token,
            expires_at: grant
                .expires_in
                .map(|seconds| Timestamp::now() + SignedDuration::from_secs(seconds)),
            private_items: grant.scope.split(',').any(|scope| scope == "repo"),
        }
    }
}

impl GitHub {
    pub fn start_sign_in(&self, access: Access) -> Result<DeviceCode> {
        self.post_form(
            "/login/device/code",
            &[("client_id", &self.client_id), ("scope", access.scopes())],
        )
    }

    /// Asks once whether the user has approved `code`.
    pub fn poll_sign_in(&self, code: &mut DeviceCode) -> Result<Poll> {
        let answer = self.post_form(
            "/login/oauth/access_token",
            &[
                ("client_id", &self.client_id),
                ("device_code", &code.device_code),
                ("grant_type", DEVICE_GRANT),
            ],
        )?;
        match answer {
            TokenAnswer::Granted(grant) => Ok(Poll::Approved(grant.into())),
            TokenAnswer::Refused { error, interval } => match error.as_str() {
                "authorization_pending" => Ok(Poll::Pending),
                "slow_down" => {
                    code.interval = interval.unwrap_or(code.interval + 5);
                    Ok(Poll::Pending)
                }
                "expired_token" => Err(Error::CodeExpired),
                "access_denied" => Err(Error::AccessDenied),
                _ => Err(Error::Refused(error)),
            },
        }
    }

    /// Trades an expiring token for a new one. The old one stops working.
    pub fn refresh(&self, token: &Token) -> Result<Token> {
        let refresh_token = token.refresh_token.as_deref().ok_or(Error::Unauthorized)?;
        let answer = self.post_form(
            "/login/oauth/access_token",
            &[
                ("client_id", &self.client_id),
                ("refresh_token", refresh_token),
                ("grant_type", "refresh_token"),
            ],
        )?;
        match answer {
            TokenAnswer::Granted(grant) => Ok(grant.into()),
            TokenAnswer::Refused { error, .. } if error == "bad_refresh_token" => {
                Err(Error::Unauthorized)
            }
            TokenAnswer::Refused { error, .. } => Err(Error::Refused(error)),
        }
    }
}
