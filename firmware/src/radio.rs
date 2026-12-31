//! Connects the Bluetooth stack to the driver in `board/radio.c`. The one
//! instance of the stack is shared by the radio interrupt and the main loop.
#![expect(unsafe_code, reason = "this module is the FFI boundary")]

use badge_ble::{Ble, Block, Channel, MAX_SEALED, Radio, Time};
use core::cell::UnsafeCell;

mod c {
    use badge_ble::Block;

    // SAFETY: matches board/board.h. The functions marked safe take
    // only values and references. Apart from `radio_lock` and `radio_unlock`, they are only
    // called in the radio interrupt or while it is masked.
    unsafe extern "C" {
        pub safe fn radio_now() -> u32;
        pub safe fn radio_set_alarm(at: u32);
        pub fn radio_start_sending(
            channel: u8,
            access_address: u32,
            crc_init: u32,
            header: u8,
            payload: *const u8,
            len: u8,
        );
        pub safe fn radio_start_listening(channel: u8, access_address: u32, crc_init: u32);
        pub fn radio_reply(header: u8, payload: *const u8, len: u8);
        pub safe fn radio_keep_listening();
        pub safe fn radio_stop();
        pub safe fn radio_off();
        pub safe fn crypto_encrypt(key: &Block, block: &Block, encrypted: &mut Block);
        pub safe fn crypto_random(random: &mut Block);
        pub safe fn radio_is_busy() -> bool;
        pub safe fn radio_lock();
        pub safe fn radio_unlock();
    }
}

pub struct Hardware;

impl Radio for Hardware {
    fn now(&self) -> Time {
        Time(c::radio_now())
    }

    fn set_alarm(&mut self, at: Time) {
        c::radio_set_alarm(at.0);
    }

    fn start_sending(&mut self, channel: Channel, [header, _]: [u8; 2], payload: &[u8]) {
        let len = payload.len().min(MAX_SEALED) as u8;
        let Channel { index, access_address, crc_init } = channel;
        // SAFETY: `payload` has at least `len` bytes, which the function copies.
        unsafe { c::radio_start_sending(index, access_address, crc_init, header, payload.as_ptr(), len) }
    }

    fn start_listening(&mut self, channel: Channel) {
        c::radio_start_listening(channel.index, channel.access_address, channel.crc_init);
    }

    fn reply(&mut self, [header, _]: [u8; 2], payload: &[u8]) {
        let len = payload.len().min(MAX_SEALED) as u8;
        // SAFETY: as above.
        unsafe { c::radio_reply(header, payload.as_ptr(), len) }
    }

    fn keep_listening(&mut self) {
        c::radio_keep_listening();
    }

    fn stop(&mut self) {
        c::radio_stop();
    }

    fn off(&mut self) {
        c::radio_off();
    }

    fn encrypt(&self, key: &Block, block: &Block) -> Block {
        let mut encrypted = [0; 4];
        c::crypto_encrypt(key, block, &mut encrypted);
        encrypted
    }

    fn random(&mut self) -> [u8; 16] {
        let mut random = [0; 4];
        c::crypto_random(&mut random);
        core::array::from_fn(|i| random[i / 4].to_le_bytes()[i % 4])
    }
}

struct Shared(UnsafeCell<Ble>);

// SAFETY: there is one core, and the main loop masks the radio interrupt while
// it uses the value, see `with`.
unsafe impl Sync for Shared {}

static BLE: Shared = Shared(UnsafeCell::new(Ble::new()));

/// Gives the main loop access to the stack. The radio interrupt is masked
/// meanwhile, so `work` has to be short.
pub fn with<T>(work: impl FnOnce(&mut Ble, &mut Hardware) -> T) -> T {
    c::radio_lock();
    // SAFETY: the interrupt is masked, and no `work` in board.rs calls `with`
    // again, so this is the only reference.
    let result = work(unsafe { &mut *BLE.0.get() }, &mut Hardware);
    c::radio_unlock();
    result
}

/// Whether a packet is being sent or received. The LEDs must not switch then: the noise would
/// damage it. For the LED interrupt.
#[inline(always)]
pub fn is_busy() -> bool {
    c::radio_is_busy()
}

/// # Safety
/// Only for the radio interrupt.
unsafe fn in_interrupt(work: impl FnOnce(&mut Ble, &mut Hardware)) {
    // SAFETY: the interrupt cannot come while `with` holds a reference, and it
    // does not interrupt itself.
    work(unsafe { &mut *BLE.0.get() }, &mut Hardware);
}

#[unsafe(no_mangle)]
extern "C" fn ble_sent(at: u32) {
    // SAFETY: board/radio.c calls this from the interrupt.
    unsafe { in_interrupt(|ble, radio| ble.sent(radio, Time(at))) }
}

#[unsafe(no_mangle)]
extern "C" fn ble_received(at: u32, pdu: *const u8, len: u32, rssi: i8) {
    // SAFETY: board/radio.c passes its receive buffer, which holds `len` bytes.
    // The radio writes to it again when the next packet arrives. In a connection
    // that is after the reply was sent, and this function has long returned. A
    // scan and `Mode::Together` start to listen again in here, but do not read the
    // PDU after that.
    let pdu = unsafe { core::slice::from_raw_parts(pdu, len as usize) };
    // SAFETY: as in `ble_sent`.
    unsafe { in_interrupt(|ble, radio| ble.received(radio, Time(at), (len > 0).then_some(pdu), rssi)) }
}

#[unsafe(no_mangle)]
extern "C" fn ble_alarm_fired() {
    // SAFETY: as in `ble_sent`.
    unsafe { in_interrupt(Ble::alarm_fired) }
}
