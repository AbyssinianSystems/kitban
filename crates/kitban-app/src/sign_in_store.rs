//! Keeps the sign-in from one run of Kitban to the next.

use gpui_kit::{App, AppContext as _, Task};

use crate::credential_removal;

/// Where the sign-in is kept in the system's credential store. Not GitHub's own
/// address, which git's credential helpers use for the same account.
pub(crate) const CREDENTIAL: &str = "https://github.com/AbyssinianSystems/kitban";

/// The place a sign-in is kept. Each call answers once the place has, with the
/// reason in words for the user if it refused.
pub trait SignInStore {
    /// The sign-in it keeps, if there is one.
    fn read(&self, cx: &mut App) -> Task<Result<Option<Vec<u8>>, String>>;

    /// Keeps this sign-in in place of any other.
    fn write(&self, secret: &[u8], cx: &mut App) -> Task<Result<(), String>>;

    /// Keeps no sign-in from now on. One that was already gone is no failure.
    fn delete(&self, cx: &mut App) -> Task<Result<(), String>>;
}

/// The system's credential store.
pub(crate) struct SystemStore;

impl SignInStore for SystemStore {
    fn read(&self, cx: &mut App) -> Task<Result<Option<Vec<u8>>, String>> {
        let read = cx.read_credentials(CREDENTIAL);
        cx.background_spawn(async move {
            let kept = read.await.map_err(|error| format!("{error:#}"))?;
            Ok(kept.map(|(_, secret)| secret))
        })
    }

    fn write(&self, secret: &[u8], cx: &mut App) -> Task<Result<(), String>> {
        let write = cx.write_credentials(CREDENTIAL, "kitban", secret);
        cx.background_spawn(async move { write.await.map_err(|error| format!("{error:#}")) })
    }

    fn delete(&self, cx: &mut App) -> Task<Result<(), String>> {
        credential_removal::remove(CREDENTIAL, cx)
    }
}
