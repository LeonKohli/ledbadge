//! The elliptic curve P-256, in C, see p256-m/.
#![expect(unsafe_code, reason = "this module is the border to C")]

use crate::radio;
use badge_ble::{KeyPair, KeyResult, KeyTask, Radio};
use core::slice;

mod c {
    // SAFETY: the declarations match p256-m/p256-m.h.
    unsafe extern "C" {
        pub safe fn p256_gen_keypair(private: &mut [u8; 32], public: &mut [[u8; 32]; 2]) -> i32;
        pub safe fn p256_ecdh_shared_secret(
            secret: &mut [u8; 32],
            private: &[u8; 32],
            public: &[[u8; 32]; 2],
        ) -> i32;
    }
}

const SUCCESS: i32 = 0;

/// Takes about a third of a second.
pub fn calculate(task: &KeyTask) -> KeyResult {
    match task {
        KeyTask::Generate => {
            let mut pair = KeyPair { private: [0; 32], public: [[0; 32]; 2] };
            match c::p256_gen_keypair(&mut pair.private, &mut pair.public) {
                SUCCESS => KeyResult::Generated(pair),
                _ => KeyResult::Failed,
            }
        }
        KeyTask::Combine { private, phone_public } => {
            let mut secret = [0; 32];
            match c::p256_ecdh_shared_secret(&mut secret, private, phone_public) {
                SUCCESS => KeyResult::Combined(secret),
                _ => KeyResult::Failed,
            }
        }
    }
}

/// For `p256_gen_keypair`.
///
/// # Safety
/// `output` has room for `len` bytes.
#[unsafe(no_mangle)]
unsafe extern "C" fn p256_generate_random(output: *mut u8, len: u32) -> i32 {
    // SAFETY: as the caller promises.
    let output = unsafe { slice::from_raw_parts_mut(output, len as usize) };
    for piece in output.chunks_mut(16) {
        let random = radio::with(|_, hardware| hardware.random());
        for (to, from) in piece.iter_mut().zip(random) {
            *to = from;
        }
    }
    SUCCESS
}
