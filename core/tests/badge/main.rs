//! The whole badge on a board made of memory, driven through its buttons and
//! packets.
#![expect(clippy::panic, clippy::unwrap_used, reason = "panicking is how a test fails")]

mod display;
mod firmware;
mod objects;
mod pairing;
mod rig;
mod together;
