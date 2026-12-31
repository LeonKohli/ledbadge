//! Everything the badge does, without the hardware: the same code runs on the
//! badge, in the browser simulator and in the tests.
//!
//! [`Badge`] is the entry point. It reaches the hardware through [`Platform`]
//! and answers the packets described in [`protocol`].
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod apps;
mod badge;
mod canvas;
mod effect;
pub mod film;
mod font;
mod math;
mod message;
mod motion;
mod name_pages;
mod pattern;
mod platform;
mod power;
pub mod protocol;
mod scene;
mod settings;
pub mod storage;
mod stored_patterns;
mod time;
mod uploads;

pub use badge::Badge;
pub use canvas::{FRAME_BYTES, HEIGHT, Levels, WIDTH};
pub use effect::EFFECTS;
pub use pattern::{INPUTS, MAX_SOURCE_BYTES};
pub use platform::{Battery, Beacon, Button, Link, Overlay, Platform, RadioMode};
