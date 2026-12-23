//! Talks to GitHub: device-code sign-in and loading projects. Every call
//! blocks, so run them off the UI thread.

mod auth;
mod client;
mod dates;
mod projects;

pub use auth::{Access, DeviceCode, Poll, Token};
pub use client::{Error, GitHub, Result};
pub use projects::{LoadedProject, ProjectList, ProjectSummary};
