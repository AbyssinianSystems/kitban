use std::time::Duration;

use graphql_client::{GraphQLQuery, Response};
use serde::{Serialize, de::DeserializeOwned};
use ureq::{Agent, http};

use crate::Token;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("GitHub no longer accepts this sign-in")]
    Unauthorized,
    #[error("The sign-in code expired")]
    CodeExpired,
    #[error("Sign-in was cancelled on GitHub")]
    AccessDenied,
    #[error("GitHub's rate limit is used up")]
    RateLimited,
    #[error("GitHub answered with status {0}")]
    Status(u16),
    #[error("The project's status field has not loaded yet")]
    NoStatusField,
    #[error("GitHub refused the request: {0}")]
    Refused(String),
    #[error("GitHub sent an answer Kitban does not understand: {0}")]
    Unexpected(String),
    #[error("Could not reach GitHub: {0}")]
    Network(#[from] ureq::Error),
}

/// What a query returned, plus anything GitHub left out of it.
pub(crate) struct Answer<T> {
    pub data: T,
    pub warnings: Vec<String>,
}

/// The GitHub endpoints and the OAuth App that Kitban signs in as.
#[derive(Clone)]
pub struct GitHub {
    agent: Agent,
    pub(crate) client_id: String,
    pub(crate) web_url: String,
    api_url: String,
}

impl GitHub {
    pub fn new(client_id: impl Into<String>) -> Self {
        Self::with_urls(client_id, "https://github.com", "https://api.github.com")
    }

    /// Points at other servers, which tests use for a stand-in GitHub.
    pub fn with_urls(
        client_id: impl Into<String>,
        web_url: impl Into<String>,
        api_url: impl Into<String>,
    ) -> Self {
        let agent = Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .user_agent(concat!("kitban/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Self {
            agent,
            client_id: client_id.into(),
            web_url: web_url.into(),
            api_url: api_url.into(),
        }
    }

    /// Posts to the sign-in endpoints, which report failures inside a 200.
    pub(crate) fn post_form<T: DeserializeOwned>(
        &self,
        path: &str,
        form: &[(&str, &str)],
    ) -> Result<T> {
        let mut response = self
            .agent
            .post(format!("{}{path}", self.web_url))
            .header("Accept", "application/json")
            .send_form(form.iter().copied())?;
        check_status(&response)?;
        read_json(&mut response)
    }

    pub(crate) fn query<Q>(
        &self,
        token: &Token,
        variables: Q::Variables,
    ) -> Result<Answer<Q::ResponseData>>
    where
        Q: GraphQLQuery,
        Q::Variables: Serialize,
    {
        let mut response = self
            .agent
            .post(format!("{}/graphql", self.api_url))
            .header("Authorization", format!("Bearer {}", token.access_token))
            .send_json(Q::build_query(variables))?;
        check_status(&response)?;

        let body: Response<Q::ResponseData> = read_json(&mut response)?;
        let errors = body.errors.unwrap_or_default();
        if errors.iter().any(is_rate_limit) {
            return Err(Error::RateLimited);
        }
        let mut warnings: Vec<_> = errors.into_iter().map(|error| error.message).collect();
        warnings.dedup();
        match body.data {
            // One organization blocking the app must not hide everything else.
            Some(data) => Ok(Answer { data, warnings }),
            None => Err(Error::Refused(warnings.join("; "))),
        }
    }
}

fn is_rate_limit(error: &graphql_client::Error) -> bool {
    error
        .extensions
        .as_ref()
        .and_then(|extensions| extensions.get("code"))
        .is_some_and(|code| code == "RATE_LIMITED")
        || error.message.contains("API rate limit")
}

fn check_status(response: &http::Response<ureq::Body>) -> Result<()> {
    let exhausted = response
        .headers()
        .get("x-ratelimit-remaining")
        .is_some_and(|remaining| remaining.as_bytes() == b"0");
    match response.status().as_u16() {
        200..=299 => Ok(()),
        401 => Err(Error::Unauthorized),
        429 => Err(Error::RateLimited),
        403 if exhausted || response.headers().contains_key("retry-after") => {
            Err(Error::RateLimited)
        }
        status => Err(Error::Status(status)),
    }
}

fn read_json<T: DeserializeOwned>(response: &mut http::Response<ureq::Body>) -> Result<T> {
    let text = response
        .body_mut()
        .with_config()
        .limit(32 * 1024 * 1024)
        .read_to_string()?;
    serde_json::from_str(&text).map_err(|error| Error::Unexpected(error.to_string()))
}
