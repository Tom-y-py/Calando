#[cfg(feature = "test-internals")]
pub mod albums;
// Nothing in the app reads albums until the album view (milestone 4); the tests reach it.
#[cfg(not(feature = "test-internals"))]
#[allow(dead_code)]
mod albums;
#[cfg(feature = "test-internals")]
pub mod art;
#[cfg(not(feature = "test-internals"))]
mod art;
mod artists;
pub mod config;
pub mod control;
mod convert;
mod details;
#[cfg(feature = "test-internals")]
pub mod gain;
#[cfg(not(feature = "test-internals"))]
mod gain;
#[cfg(feature = "test-internals")]
pub mod history;
#[cfg(not(feature = "test-internals"))]
mod history;
mod home;

// Front-ends use only `control` (commands and events) and `config`. The scenario tests and the
// audio check's example player reach the internals through the `test-internals` feature.
#[cfg(feature = "test-internals")]
pub mod library;
#[cfg(not(feature = "test-internals"))]
mod library;
mod m3u;
#[cfg(feature = "test-internals")]
pub mod player;
#[cfg(not(feature = "test-internals"))]
mod player;
mod playlists;
pub mod problems;
#[cfg(feature = "test-internals")]
pub mod queue;
#[cfg(not(feature = "test-internals"))]
mod queue;
#[cfg(feature = "test-internals")]
pub mod scan;
#[cfg(not(feature = "test-internals"))]
mod scan;
mod search;
mod trim;
#[cfg(feature = "test-internals")]
pub mod watch;
#[cfg(not(feature = "test-internals"))]
mod watch;

pub use scan::{Progress, Track};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
