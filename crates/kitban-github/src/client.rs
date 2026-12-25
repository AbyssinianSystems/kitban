use std::collections::HashMap;
use std::time::Duration;

use graphql_client::{GraphQLQuery, PathFragment};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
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

/// What a query returned, plus why GitHub left anything out of it.
pub(crate) struct Answer<T> {
    pub data: T,
    pub errors: Vec<QueryError>,
}

#[derive(Deserialize)]
struct Response<T> {
    data: Option<T>,
    errors: Option<Vec<QueryError>>,
}

/// An error inside an answer. `graphql_client` has a type for these too, but it
/// drops the `type` that GitHub adds.
#[derive(Deserialize)]
pub(crate) struct QueryError {
    pub message: String,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    /// Where in the answer the part that is missing would be.
    pub path: Option<Vec<PathFragment>>,
    extensions: Option<HashMap<String, serde_json::Value>>,
}

/// What the errors say, without repeats in a row.
pub(crate) fn messages(errors: impl IntoIterator<Item = QueryError>) -> Vec<String> {
    let mut messages: Vec<_> = errors.into_iter().map(|error| error.message).collect();
    messages.dedup();
    messages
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
        match body.data {
            // One organization blocking the app must not hide everything else.
            Some(data) => Ok(Answer { data, errors }),
            None => Err(Error::Refused(messages(errors).join("; "))),
        }
    }
}

fn is_rate_limit(error: &QueryError) -> bool {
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
