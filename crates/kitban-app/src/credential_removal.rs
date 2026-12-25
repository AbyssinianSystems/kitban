//! Removes an entry from the system's credential store.

use gpui_kit::{App, Task};

/// Removes the entry kept under `credential`. One that was already gone is no
/// failure. A refusal gives the reason in words for the user.
pub(crate) fn remove(credential: &'static str, cx: &mut App) -> Task<Result<(), String>> {
    let delete = cx.delete_credentials(credential);
    cx.spawn(async move |cx| {
        let Err(refused) = delete.await else {
            return Ok(());
        };
        // Some systems refuse to delete what is not there, Windows among them,
        // so the store is asked what it still has.
        let left = cx.update(|cx| cx.read_credentials(credential)).await;
        after_refusal(format!("{refused:#}"), &left)
    })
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
    fn a_refusal_is_a_failure_while_the_entry_is_there_or_cannot_be_read() {
        let refused = || "The keyring is locked.".to_string();
        let there: Result<Option<()>, ()> = Ok(Some(()));
        assert_eq!(after_refusal(refused(), &there), Err(refused()));
        let unreadable: Result<Option<()>, ()> = Err(());
        assert_eq!(after_refusal(refused(), &unreadable), Err(refused()));
    }
}
