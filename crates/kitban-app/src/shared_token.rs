use std::sync::{Mutex, MutexGuard, PoisonError};

use async_channel::{Receiver, Sender};
use jiff::Timestamp;
use kitban_github::{Error, GitHub, Token};

/// The sign-in's token, for calls that run alongside each other. GitHub accepts
/// a refresh once and then rejects the old token.
pub struct SharedToken {
    /// Locked during a refresh, so that others wait for the new token.
    token: Mutex<Token>,
    refreshed: Sender<Token>,
}

impl SharedToken {
    /// Also returns a channel with every token that replaces `token`. Those need
    /// storing, even when the call that asked for one was cancelled.
    pub fn new(token: Token) -> (Self, Receiver<Token>) {
        let (refreshed, receiver) = async_channel::unbounded();
        let token = Mutex::new(token);
        (Self { token, refreshed }, receiver)
    }

    /// Makes a blocking call with a fresh token. Makes it again if GitHub rejects
    /// the token because another call refreshed it meanwhile. A rejected call
    /// changes nothing on GitHub, so this is safe for moves too.
    pub fn call<T>(
        &self,
        github: &GitHub,
        call: impl Fn(&GitHub, &Token) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let token = self.fresh(github)?;
        match call(github, &token) {
            Err(Error::Unauthorized) if *self.lock() != token => call(github, &self.fresh(github)?),
            result => result,
        }
    }

    fn fresh(&self, github: &GitHub) -> Result<Token, Error> {
        let mut token = self.lock();
        if token.needs_refresh(Timestamp::now()) {
            *token = github.refresh(&token)?;
            // Fails only after a sign-out, when nobody needs the token.
            self.refreshed.try_send(token.clone()).ok();
        }
        Ok(token.clone())
    }

    fn lock(&self) -> MutexGuard<'_, Token> {
        self.token.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
#[path = "../../kitban-github/tests/stand_in/mod.rs"]
mod stand_in;

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::thread;
    use std::time::Duration;

    use jiff::SignedDuration;
    use serde_json::json;

    use super::stand_in::stand_in;
    use super::*;

    /// A token that needs no refresh yet, but does after `delay`.
    fn token(delay: SignedDuration) -> Token {
        let expires_at = Timestamp::now() + SignedDuration::from_mins(5) + delay;
        serde_json::from_value(json!({
            "access_token": "old",
            "refresh_token": "once",
            "expires_at": expires_at,
            "private_items": false,
        }))
        .unwrap()
    }

    #[test]
    fn a_call_survives_a_refresh_by_another_one() {
        let server = stand_in(vec![(200, "", json!({"access_token": "new"}))]);
        let old = token(SignedDuration::from_secs(2));
        let (shared, refreshed) = SharedToken::new(old.clone());
        let calls = Cell::new(0);
        // As a load of several pages: the token turns old between two of them.
        let result = shared.call(&server.github, |github, token| {
            calls.set(calls.get() + 1);
            if *token != old {
                return Ok(());
            }
            while !old.needs_refresh(Timestamp::now()) {
                thread::sleep(Duration::from_millis(50));
            }
            thread::scope(|scope| {
                let other = scope.spawn(|| shared.call(github, |_, _| Ok(())));
                other.join().unwrap()
            })?;
            Err(Error::Unauthorized)
        });
        assert!(result.is_ok());
        assert_eq!(calls.get(), 2);
        assert_eq!(server.count(), 1, "refreshed once");
        assert!(server.request(0).contains("refresh_token=once"));
        assert!(refreshed.try_recv().unwrap() != old);
    }

    #[test]
    fn calls_at_the_same_time_refresh_once() {
        let server = stand_in(vec![(200, "", json!({"access_token": "new"}))]);
        let old = token(SignedDuration::ZERO);
        let (shared, _refreshed) = SharedToken::new(old.clone());
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let result = shared.call(&server.github, |_, token| Ok(*token != old));
                    assert!(result.unwrap(), "used the old token");
                });
            }
        });
        assert_eq!(server.count(), 1);
    }

    #[test]
    fn a_revoked_sign_in_is_not_tried_again() {
        let server = stand_in(vec![]);
        let (shared, _refreshed) = SharedToken::new(token(SignedDuration::from_hours(8)));
        let calls = Cell::new(0);
        let result: Result<(), _> = shared.call(&server.github, |_, _| {
            calls.set(calls.get() + 1);
            Err(Error::Unauthorized)
        });
        assert!(matches!(result, Err(Error::Unauthorized)));
        assert_eq!(calls.get(), 1);
    }
}
