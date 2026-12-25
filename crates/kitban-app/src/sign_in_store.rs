//! Keeps the sign-in from one run of Kitban to the next.

use gpui_kit::{App, AppContext as _, Task};

/// Where the sign-in is kept in the system's credential store. Not GitHub's own
/// address, which git's credential helpers use for the same account.
pub(crate) const CREDENTIAL: &str = "https://github.com/AbyssinianSystems/kitban";

/// The place a sign-in is kept. Each call answers once the place has, with the
/// reason in words for the user if it refused.
pub trait SignInStore {
    /// Keeps this sign-in in place of any other.
    fn write(&self, secret: &[u8], cx: &mut App) -> Task<Result<(), String>>;

    /// Keeps no sign-in from now on. One that was already gone is no failure.
    fn delete(&self, cx: &mut App) -> Task<Result<(), String>>;
}

/// The system's credential store.
pub(crate) struct SystemStore;

impl SignInStore for SystemStore {
    fn write(&self, secret: &[u8], cx: &mut App) -> Task<Result<(), String>> {
        let write = cx.write_credentials(CREDENTIAL, "kitban", secret);
        cx.background_spawn(async move { write.await.map_err(|error| format!("{error:#}")) })
    }

    fn delete(&self, cx: &mut App) -> Task<Result<(), String>> {
        let delete = cx.delete_credentials(CREDENTIAL);
        cx.spawn(async move |cx| {
            let Err(refused) = delete.await else {
                return Ok(());
            };
            // Some systems refuse to delete what is not there, Windows among
            // them, so the store is asked what it still has.
            let left = cx.update(|cx| cx.read_credentials(CREDENTIAL)).await;
            after_refusal(format!("{refused:#}"), &left)
        })
    }
}

/// What a refused removal comes to, given what reading the store answered
/// afterwards. Only a store that says it has nothing counts as removed.
fn after_refusal<T, E>(refused: String, left: &Result<Option<T>, E>) -> Result<(), String> {
    match left {
        Ok(None) => Ok(()),
        Ok(Some(_)) | Err(_) => Err(refused),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_to_remove_what_is_already_gone_is_no_failure() {
        let gone: Result<Option<()>, ()> = Ok(None);
        assert_eq!(after_refusal("Element not found.".into(), &gone), Ok(()));
    }

    #[test]
    fn a_refusal_is_a_failure_while_the_sign_in_is_there_or_cannot_be_read() {
        let refused = || "The keyring is locked.".to_string();
        let there: Result<Option<()>, ()> = Ok(Some(()));
        assert_eq!(after_refusal(refused(), &there), Err(refused()));
        let unreadable: Result<Option<()>, ()> = Err(());
        assert_eq!(after_refusal(refused(), &unreadable), Err(refused()));
    }
}
