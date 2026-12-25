//! Talks to GitHub: device-code sign-in, loading projects, moving
//! their items and reading what one says. Every call blocks, so run them off the UI thread.

mod auth;
mod client;
mod dates;
mod moves;
mod projects;
mod text;

pub use auth::{Access, DeviceCode, Poll, Token};
pub use client::{Error, GitHub, Result};
pub use projects::{LoadedProject, ProjectList, ProjectSummary};
pub use text::ItemText;
