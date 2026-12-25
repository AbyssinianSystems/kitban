extern crate gpui_kit as gpui;

mod assets;
mod board_view;
mod card_parts;
mod claude;
mod columns_view;
mod controls;
mod credential_removal;
mod filter_bar;
mod icons;
pub mod instance;
mod notice;
mod projects_file;
mod routine_store;
mod sample;
mod session;
mod settings;
mod settings_view;
mod shared_token;
mod shell;
mod sidebar;
mod sign_in_store;
pub mod theme;
mod timeline_view;
mod title_bar;

/// A stand-in server for the tests of several modules.
#[cfg(test)]
#[path = "../../kitban-github/tests/stand_in/mod.rs"]
mod stand_in;

pub use assets::Assets;
pub use board_view::BoardView;
pub use claude::Claude;
pub use notice::Elsewhere;
pub use projects_file::{OpenProjects, ProjectsFile};
pub use routine_store::RoutineStore;
pub use sample::sample_workspace;
pub use session::{Files, Session, SessionWindow};
pub use settings::SettingsFile;
pub use shell::{Progress, Screen, Shell, Source};
pub use sign_in_store::SignInStore;
