// SPDX-License-Identifier: MIT
//! Pure-Rust walkie-talkie app core, shared by both APKs.
//!
//! * `server` feature -> `무전기 서버` (listens on TCP 7788)
//! * `client` feature -> `무전기 접속` (dials the address in `room.txt`)
//!
//! No external crates, no AndroidX: the screen is drawn by our own software
//! renderer into the `ANativeWindow` buffer and audio runs on AAudio.

pub mod engine;
pub mod state;
pub mod ui;

#[cfg(target_os = "android")]
pub mod android;

pub use state::{mode, Mode};
