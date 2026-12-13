// SPDX-License-Identifier: MIT
//! Pure-Rust walkie-talkie core.
//!
//! No external crates, no Android dependencies: everything here also builds and
//! runs on the host so the codec, protocol and link can be tested with
//! `cargo test` before anything ships to a phone.

pub mod adpcm;
pub mod link;
pub mod proto;
pub mod resample;
pub mod ring;
pub mod room;
pub mod tone;

pub use adpcm::{AdpcmDecoder, AdpcmEncoder, FRAME_BYTES, SAMPLES_PER_FRAME};
pub use link::Link;
pub use proto::{Frame, PORT};
pub use ring::SampleRing;
pub use room::Room;

/// Audio parameters used on the wire and by AAudio.
pub const SAMPLE_RATE: u32 = 16_000;
pub const FRAME_MS: u32 = 20;
