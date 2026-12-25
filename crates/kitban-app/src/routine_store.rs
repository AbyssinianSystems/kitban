//! Keeps the trigger of the user's routine from one run of Kitban to the next.

use gpui_kit::{App, AppContext as _, Task};

/// Where the routine's trigger is kept in the system's credential store: its
/// URL as the name and its token as the secret. Apart from the sign-in, so
/// that signing out of GitHub leaves it alone.
pub(crate) const CREDENTIAL: &str = "https://github.com/AbyssinianSystems/kitban#claude";

/// The place a routine's trigger is kept. Each call answers once the place
/// has, with the reason in words for the user if it refused.
pub trait RoutineStore {
    /// Keeps this trigger in place of any other.
    fn write(&self, url: &str, token: &[u8], cx: &mut App) -> Task<Result<(), String>>;

    /// Keeps no trigger from now on.
    fn delete(&self, cx: &mut App) -> Task<Result<(), String>>;
}

/// The system's credential store.
pub(crate) struct SystemStore;

impl RoutineStore for SystemStore {
    fn write(&self, url: &str, token: &[u8], cx: &mut App) -> Task<Result<(), String>> {
        let write = cx.write_credentials(CREDENTIAL, url, token);
        cx.background_spawn(async move { write.await.map_err(|error| format!("{error:#}")) })
    }

    fn delete(&self, cx: &mut App) -> Task<Result<(), String>> {
        let delete = cx.delete_credentials(CREDENTIAL);
        cx.background_spawn(async move { delete.await.map_err(|error| format!("{error:#}")) })
    }
}
