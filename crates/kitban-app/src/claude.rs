//! Sends a card to Claude: a POST to the API trigger of a Claude Code routine,
//! which starts a run of that routine with the card as its text. The endpoint
//! is experimental. Every call blocks, so run them off the UI thread.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::time::Duration;

use kitban_core::ItemId;
use serde::Deserialize;
use serde_json::json;
use ureq::Agent;

/// Where routine triggers live. A trigger URL is this, the routine's id and
/// `/fire`.
const ROUTINES: &str = "https://api.anthropic.com/v1/claude_code/routines/";

/// The endpoint takes every version from this one on, and answers all alike.
const API_VERSION: &str = "2023-06-01";

/// How many characters the endpoint takes.
const TEXT_LIMIT: usize = 65_536;

const CUT: &str = "\n\n(Kitban cut the description here to fit.)";

/// The trigger URL and token as the user pasted them.
#[derive(Clone, PartialEq, Eq)]
pub struct Pasted {
    pub url: String,
    pub token: String,
}

impl fmt::Debug for Pasted {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Pasted({})", self.url)
    }
}

/// A routine's API trigger, checked by [`Claude::routine`].
#[derive(Clone, PartialEq, Eq)]
pub struct Routine {
    url: String,
    token: String,
    /// Where the routine's id is in `url`.
    id_start: usize,
}

impl fmt::Debug for Routine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Routine({})", self.url)
    }
}

impl Routine {
    /// The routine's id, which tells it apart from the user's others.
    pub fn id(&self) -> &str {
        &self.url[self.id_start..self.url.len() - "/fire".len()]
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn token(&self) -> &str {
        &self.token
    }
}

/// What Claude answered to a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    /// The page of the run it started, if Claude named one on claude.ai.
    pub session: Option<String>,
}

/// Why a card is not known to have reached Claude.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotSent {
    /// In words for the user.
    pub why: String,
    /// Whether a run may have started all the same: the request left, and no
    /// answer says what became of it. The endpoint starts a run for every call
    /// it takes, so sending again could start a second one.
    pub may_have_run: bool,
}

impl NotSent {
    /// Claude, or the way there, turned the card down before any run started.
    pub(crate) fn refused(why: impl Into<String>) -> Self {
        Self {
            why: why.into(),
            may_have_run: false,
        }
    }

    fn unanswered(what: impl fmt::Display) -> Self {
        Self {
            why: format!(
                "{what}, so a run may have started all the same. Look at the routine's \
                 runs on claude.ai/code before you send this card again."
            ),
            may_have_run: true,
        }
    }
}

/// Whether the request cannot have reached Claude.
fn never_left(error: &ureq::Error) -> bool {
    use ureq::{Error, Timeout};
    match error {
        Error::HostNotFound
        | Error::ConnectionFailed
        | Error::BadUri(_)
        | Error::Http(_)
        | Error::InvalidProxyUrl
        | Error::Tls(_)
        | Error::Timeout(Timeout::Resolve | Timeout::Connect) => true,
        Error::Io(error) => error.kind() == std::io::ErrorKind::ConnectionRefused,
        _ => false,
    }
}

/// What every window shows about sending cards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Handoffs {
    /// The id of the routine that cards go to, once one is set up.
    pub routine: Option<String>,
    /// Whether the place the routine is kept has yet to answer a save or a
    /// removal.
    pub storing: bool,
    /// Why the routine is not kept, or not gone, the way the user asked.
    pub store_problem: Option<String>,
    /// The cards sent since Kitban opened, each with the page of its run where
    /// Claude named one.
    pub sent: HashMap<ItemId, Option<String>>,
    /// The cards with a send that has no answer yet. None of them goes again
    /// before it has one.
    pub on_the_way: HashSet<ItemId>,
    /// The cards that may have started a run nobody answered for, each with
    /// what the user was told. Sending one again may start a second run.
    pub unanswered: HashMap<ItemId, String>,
}

/// The place routine triggers are called at.
#[derive(Clone)]
pub struct Claude {
    agent: Agent,
    routines: String,
}

impl Default for Claude {
    fn default() -> Self {
        Self::at(ROUTINES)
    }
}

impl Claude {
    /// Takes trigger URLs that start with `routines` instead of Anthropic's,
    /// which tests use for a stand-in.
    pub fn at(routines: impl Into<String>) -> Self {
        let agent = Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            // The token must not follow a redirect to another place.
            .max_redirects(0)
            .user_agent(concat!("kitban/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Self {
            agent,
            routines: routines.into(),
        }
    }

    /// Checks what the user pasted, or says in words for them what is wrong
    /// with it. Only a trigger URL at Anthropic passes, so that the token and
    /// the cards go nowhere else.
    pub fn routine(&self, url: &str, token: &str) -> Result<Routine, String> {
        let (url, token) = (url.trim(), token.trim());
        let id = url
            .strip_prefix(self.routines.as_str())
            .and_then(|rest| rest.strip_suffix("/fire"))
            .filter(|id| !id.is_empty())
            .filter(|id| {
                id.chars()
                    .all(|letter| letter.is_ascii_alphanumeric() || "_-".contains(letter))
            });
        if id.is_none() {
            return Err(format!(
                "That is not a routine's trigger URL. It starts with {ROUTINES} and ends \
                 with /fire."
            ));
        }
        if token.is_empty() {
            return Err("Paste the routine's token too.".into());
        }
        // A header cannot hold anything else.
        if !token.chars().all(|letter| letter.is_ascii_graphic()) {
            return Err("That is not a routine's token. It has no spaces in it.".into());
        }
        Ok(Routine {
            url: url.into(),
            token: token.into(),
            id_start: self.routines.len(),
        })
    }

    /// Starts a run of the routine with `text`. Never tries twice: the endpoint
    /// starts a run for every call it takes.
    pub fn send(&self, routine: &Routine, text: &str) -> Result<Sent, NotSent> {
        let mut response = self
            .agent
            .post(&routine.url)
            .header("Authorization", format!("Bearer {}", routine.token))
            .header("anthropic-version", API_VERSION)
            .send_json(json!({ "text": text }))
            .map_err(|error| {
                if never_left(&error) {
                    NotSent::refused(format!("Could not reach Claude: {error}"))
                } else {
                    NotSent::unanswered(format_args!("Claude did not answer ({error})"))
                }
            })?;
        let status = response.status().as_u16();
        let answer = response
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_to_string()
            .unwrap_or_default();
        if (200..300).contains(&status) {
            let fired: Fired = serde_json::from_str(&answer).unwrap_or_default();
            let session = fired
                .claude_code_session_url
                .filter(|url| url.starts_with("https://claude.ai/"));
            return Ok(Sent { session });
        }
        // Claude may have started the run before it failed.
        if status >= 500 {
            return Err(NotSent::unanswered(format_args!(
                "Claude answered with status {status}"
            )));
        }
        Err(NotSent::refused(match status {
            400 => {
                let refusal: Refusal = serde_json::from_str(&answer).unwrap_or_default();
                match refusal.error.message.trim() {
                    "" => "Claude refused the card.".into(),
                    message => format!("Claude refused the card: {message}"),
                }
            }
            401 => "Claude did not accept the token. Make a new one for the routine and \
                    paste it in Settings."
                .into(),
            403 => "This Claude account may not start routines this way.".into(),
            404 => "Claude has no routine at this trigger URL. Paste it again in Settings.".into(),
            429 => "The routine has started too often this hour. Try again later.".into(),
            status => format!("Claude answered with status {status}."),
        }))
    }
}

#[derive(Default, Deserialize)]
struct Fired {
    claude_code_session_url: Option<String>,
}

#[derive(Default, Deserialize)]
struct Refusal {
    #[serde(default)]
    error: RefusalDetail,
}

#[derive(Default, Deserialize)]
struct RefusalDetail {
    #[serde(default)]
    message: String,
}

/// What Claude gets about a card: its title, its link if it has a page, and
/// its description. As long as the endpoint takes at most.
pub fn text(title: &str, link: Option<&str>, body: &str) -> String {
    let mut text = title.trim().to_string();
    if let Some(link) = link {
        text += "\n";
        text += link;
    }
    let body = body.trim();
    if !body.is_empty() {
        text += "\n\n";
        text += body;
    }
    if text.chars().count() > TEXT_LIMIT {
        let kept = TEXT_LIMIT - CUT.chars().count();
        let end = text.char_indices().nth(kept).map_or(text.len(), |at| at.0);
        text.truncate(end);
        text += CUT;
    }
    text
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::stand_in::{StandIn, stand_in};

    const URL: &str = "https://api.anthropic.com/v1/claude_code/routines/trig_01AB/fire";

    fn routine_at(server: &StandIn) -> (Claude, Routine) {
        let claude = Claude::at(format!("{}/routines/", server.url));
        let url = format!("{}/routines/trig_1/fire", server.url);
        let routine = claude.routine(&url, "sk-ant-oat01-secret").unwrap();
        (claude, routine)
    }

    #[test]
    fn a_pasted_trigger_is_taken_with_the_space_around_it() {
        let routine = Claude::default()
            .routine(&format!(" {URL}\n"), " sk-ant-oat01-secret ")
            .unwrap();
        assert_eq!(routine.url(), URL);
        assert_eq!(routine.id(), "trig_01AB");
        assert_eq!(routine.token(), "sk-ant-oat01-secret");
    }

    #[test]
    fn only_a_trigger_at_anthropic_is_taken() {
        let claude = Claude::default();
        for url in [
            "",
            "trig_01AB",
            "http://api.anthropic.com/v1/claude_code/routines/trig_01AB/fire",
            "https://api.anthropic.com.example.com/v1/claude_code/routines/trig_01AB/fire",
            "https://example.com/v1/claude_code/routines/trig_01AB/fire",
            "https://api.anthropic.com/v1/claude_code/routines//fire",
            "https://api.anthropic.com/v1/claude_code/routines/trig_01AB",
            "https://api.anthropic.com/v1/claude_code/routines/../messages/fire",
            "https://api.anthropic.com/v1/claude_code/routines/a/b/fire",
            "https://api.anthropic.com/v1/claude_code/routines/trig@example.com/fire",
        ] {
            let refused = claude.routine(url, "token").unwrap_err();
            assert!(refused.contains("trigger URL"), "{url}: {refused}");
        }
    }

    #[test]
    fn a_token_is_needed_and_fits_a_header() {
        let claude = Claude::default();
        assert!(claude.routine(URL, "  ").unwrap_err().contains("token"));
        for token in ["two words", "line\nbreak", "ünicode"] {
            assert!(claude.routine(URL, token).is_err(), "{token}");
        }
    }

    #[test]
    fn neither_form_of_a_trigger_prints_its_token() {
        let pasted = Pasted {
            url: URL.into(),
            token: "sk-ant-oat01-secret".into(),
        };
        let routine = Claude::default().routine(URL, &pasted.token).unwrap();
        let printed = format!("{pasted:?} {routine:?}");
        assert!(printed.contains("trig_01AB"));
        assert!(!printed.contains("secret"), "{printed}");
    }

    #[test]
    fn a_card_is_its_title_link_and_description() {
        let link = "https://github.com/o/r/issues/7";
        assert_eq!(
            text(" Fix it ", Some(link), "First.\n\nSecond.\n"),
            format!("Fix it\n{link}\n\nFirst.\n\nSecond.")
        );
        assert_eq!(text("Idea", None, "  "), "Idea");
        assert_eq!(text("Idea", None, "More"), "Idea\n\nMore");
    }

    #[test]
    fn a_long_description_is_cut_to_what_claude_takes() {
        // Two bytes each, so that bytes and characters differ.
        let body = "é".repeat(TEXT_LIMIT);
        let text = text("Title", None, &body);
        assert_eq!(text.chars().count(), TEXT_LIMIT);
        assert!(text.starts_with("Title\n\néé"));
        assert!(text.ends_with(CUT));

        let fits = "é".repeat(TEXT_LIMIT - "Title\n\n".len());
        assert!(super::text("Title", None, &fits).ends_with('é'));
    }

    #[test]
    fn a_card_starts_a_run_and_names_its_page() {
        let page = "https://claude.ai/code/session_01";
        let server = stand_in(vec![(
            200,
            "",
            json!({"type": "routine_fire", "claude_code_session_url": page}),
        )]);
        let (claude, routine) = routine_at(&server);
        let sent = claude.send(&routine, "Title\n\n\"Body\"").unwrap();
        assert_eq!(sent.session.as_deref(), Some(page));

        let request = server.request(0);
        assert!(request.starts_with("POST /routines/trig_1/fire "));
        let headers = request.to_lowercase();
        assert!(headers.contains("authorization: bearer sk-ant-oat01-secret\r\n"));
        assert!(headers.contains("anthropic-version: 2023-06-01\r\n"));
        assert!(headers.contains("content-type: application/json"));
        let body: Value = serde_json::from_str(&request[request.find('{').unwrap()..]).unwrap();
        assert_eq!(body, json!({"text": "Title\n\n\"Body\""}));
    }

    #[test]
    fn a_page_somewhere_else_is_not_offered() {
        for answer in [
            json!({"claude_code_session_url": "https://example.com/session_01"}),
            json!({}),
            json!("unexpected"),
        ] {
            let server = stand_in(vec![(200, "", answer)]);
            let (claude, routine) = routine_at(&server);
            assert_eq!(claude.send(&routine, "Title"), Ok(Sent { session: None }));
        }
    }

    #[test]
    fn a_refusal_says_why_and_is_not_tried_again() {
        let paused = json!({"type": "error", "error": {
            "type": "invalid_request_error", "message": "Routine is paused",
        }});
        for (status, answer, says) in [
            (400, paused, "Claude refused the card: Routine is paused"),
            (400, json!({}), "Claude refused the card."),
            (401, json!({}), "did not accept the token"),
            (403, json!({}), "may not start routines"),
            (404, json!({}), "no routine at this trigger URL"),
            (429, json!({}), "too often this hour"),
            (302, json!({}), "status 302"),
        ] {
            let server = stand_in(vec![(status, "Location: http://example.com/\r\n", answer)]);
            let (claude, routine) = routine_at(&server);
            let not_sent = claude.send(&routine, "Title").unwrap_err();
            assert!(not_sent.why.contains(says), "{status}: {not_sent:?}");
            assert!(!not_sent.may_have_run, "{status}");
            assert_eq!(server.count(), 1, "{status}");
        }
    }

    #[test]
    fn a_failure_at_claude_may_have_started_a_run() {
        for status in [500, 503] {
            let server = stand_in(vec![(status, "", json!({}))]);
            let (claude, routine) = routine_at(&server);
            let not_sent = claude.send(&routine, "Title").unwrap_err();
            assert!(not_sent.may_have_run, "{status}");
            assert!(not_sent.why.contains(&format!("status {status}")));
            assert!(not_sent.why.contains("a run may have started"));
            assert_eq!(server.count(), 1, "{status}");
        }
    }

    #[test]
    fn an_answer_that_never_comes_may_have_started_a_run() {
        // Takes the request, then hangs up without a word.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/routines/", listener.local_addr().unwrap());
        let taken = std::thread::spawn(move || {
            use std::io::Read as _;
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = vec![];
            let mut part = [0; 1024];
            while !request.ends_with(b"}") {
                let read = stream.read(&mut part).unwrap();
                assert!(read > 0, "the request ended early");
                request.extend_from_slice(&part[..read]);
            }
            request
        });
        let claude = Claude::at(base.clone());
        let routine = claude
            .routine(&format!("{base}trig_1/fire"), "token")
            .unwrap();
        let not_sent = claude.send(&routine, "Title").unwrap_err();
        assert!(not_sent.may_have_run, "{not_sent:?}");
        assert!(not_sent.why.starts_with("Claude did not answer"));
        assert!(not_sent.why.contains("claude.ai/code"));
        assert!(
            String::from_utf8(taken.join().unwrap())
                .unwrap()
                .contains("Title")
        );
    }

    #[test]
    fn no_answer_at_all_says_so() {
        // Answers nothing, and refuses the connection once it has stopped.
        let server = stand_in(vec![]);
        let (claude, routine) = routine_at(&server);
        std::thread::sleep(std::time::Duration::from_millis(50));
        let not_sent = claude.send(&routine, "Title").unwrap_err();
        assert!(
            not_sent.why.starts_with("Could not reach Claude"),
            "{not_sent:?}"
        );
        assert!(!not_sent.may_have_run, "nothing took the request");
    }
}
