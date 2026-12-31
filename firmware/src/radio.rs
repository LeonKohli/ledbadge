//! The Bluetooth radio, and the one instance of the stack in `ble/`, which the radio interrupt
//! and the main loop share. WCH does not document the radio: what is known comes from their
//! library and from iSLER.h, see registers.rs.
//!
//! The hardware adds preamble, access address and CRC, whitens the data and keeps the 150 us
//! between a packet and its reply. Once started, it alternates between sending and receiving
//! until it is stopped. After each packet comes an interrupt, in which the stack prepares the next
//! step: a reply has to be in its buffer before the 150 us are over. The stack also gets one
//! alarm. All times are counts of a 2 MHz clock, which wraps after 35 minutes.
//!
//! What runs in the interrupt lies in the RAM, see badge.ld. From the flash it would be too slow.
#![expect(unsafe_code, reason = "the hardware and an interrupt share the buffers and the stack")]

mod registers;
mod setup;

use crate::{
    chip::{Interrupt, Priority, Shared, millis},
    crypto,
    power::wake,
};
use badge_ble::{Ble, Block, Channel, MAX_SEALED, Radio, Time};
use core::{
    ptr::copy_nonoverlapping,
    sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed, Ordering::SeqCst, compiler_fence},
};
#[expect(clippy::wildcard_imports, reason = "they all belong to the radio")]
use registers::*;

const MICROSECOND: u32 = 2;
/// From turning the transmitter on until it can send.
const TX_WARMUP: u32 = 80 * MICROSECOND;
/// When the next packet begins, counted from the end of the last one, and when its access address
/// has been received.
const NEXT_BEGINS: u32 = 140 * MICROSECOND;
const NEXT_FOUND: u32 = 200 * MICROSECOND;

#[repr(align(4))]
struct Buffer<const N: usize>([u8; N]);

/// Room for the longest packet that a sender can announce, and for what the radio writes behind
/// it.
static RX_BUFFER: Shared<Buffer<{ 2 + 255 + 15 }>> = Shared::new(Buffer([0; _]));
static TX_BUFFER: Shared<Buffer<{ 2 + MAX_SEALED }>> = Shared::new(Buffer([0; _]));
/// For the LED interrupt.
static IS_SENDING: AtomicBool = AtomicBool::new(false);
static LAST_PACKET_AT: AtomicU32 = AtomicU32::new(0);

fn now() -> u32 {
    !LL_CLOCK.read()
}

fn set_mode(mode: u32) {
    BB_CONTROL.replace(BB_MODE, BB_MODE_ON);
    RF_POWER.set(RF_POWER_ON);
    LL_MODE.write(mode);
}

fn tune(channel: Channel) {
    RF_SYNTHESIZER.clear(RF_MANUAL_FREQUENCY);
    BB_CONTROL.replace(BB_CHANNEL, channel.index.into());
    BB_ACCESS_ADDRESS.write(channel.access_address);
    BB_CRC_INIT.write(channel.crc_init);
    LL_SWITCHING.set(LL_AUTO);
}

fn prepare_receiving() {
    BB_STATUS.clear(BB_RECEIVING | BB_CRC_ERROR);
    LL_RX_BUFFER.write(RX_BUFFER.get().expose_provenance() as u32);
}

fn prepare_sending([header, _]: [u8; 2], payload: &[u8]) {
    let len = payload.len().min(MAX_SEALED);
    let buffer = TX_BUFFER.get().cast::<u8>();
    // SAFETY: the radio is not sending, and the buffer has room for the header.
    unsafe { buffer.cast::<[u8; 2]>().write([header, len as u8]) };
    // SAFETY: as above, and for the payload.
    unsafe { copy_nonoverlapping(payload.as_ptr(), buffer.wrapping_add(2), len) };
    // The radio reads the buffer: the compiler must not write it later.
    compiler_fence(SeqCst);
    LL_TX_BUFFER.write(buffer.expose_provenance() as u32);
}

fn release_sending() {
    IS_SENDING.store(true, Relaxed);
    BB_CONTROL.set(BB_START_TX);
    BB_TX.clear(BB_TX_HOLD);
}

pub struct Hardware {
    random: crypto::Random,
}

impl Radio for Hardware {
    fn now(&self) -> Time {
        Time(now())
    }

    fn set_alarm(&mut self, at: Time) {
        let left = at.0.wrapping_sub(now()).cast_signed().max(MICROSECOND as i32);
        RF_POWER.set(RF_POWER_TIMERS);
        LL_INTERRUPTS.clear(LL_ALARM_DONE);
        // The LED interrupt can take longer than what is left. An alarm that comes meanwhile
        // would be cleared with the last one.
        Interrupt::Timer0.disable();
        LL_ALARM.write(left.cast_unsigned());
        LL_STATUS.write(LL_ALARM_DONE);
        Interrupt::Timer0.enable();
        LL_INTERRUPTS.set(LL_ALARM_DONE);
    }

    fn start_sending(&mut self, channel: Channel, header: [u8; 2], payload: &[u8]) {
        self.stop();
        BB_TX.replace(BB_TX_HOLD, BB_TX_HOLD_ON);
        tune(channel);
        set_mode(LL_MODE_TX);
        let began_at = now();
        prepare_sending(header, payload);
        prepare_receiving();
        while now().wrapping_sub(began_at) < TX_WARMUP {}
        release_sending();
        LL_COMMAND.write(LL_TX);
    }

    fn start_listening(&mut self, channel: Channel) {
        self.stop();
        tune(channel);
        prepare_receiving();
        LL_COMMAND.write(LL_RX);
        set_mode(LL_MODE_RX);
    }

    fn reply(&mut self, header: [u8; 2], payload: &[u8]) {
        prepare_sending(header, payload);
        set_mode(LL_MODE_TX);
        release_sending();
    }

    fn keep_listening(&mut self) {
        IS_SENDING.store(false, Relaxed);
        prepare_receiving();
        set_mode(LL_MODE_RX);
    }

    fn stop(&mut self) {
        if LL_COMMAND.has(LL_ACTIVE) {
            LL_MODE.clear(LL_MODE_RUNNING);
            LL_COMMAND.set(LL_STOP);
            let _ = (0..20).any(|_| !LL_COMMAND.has(LL_ACTIVE));
        }
        BB_CONTROL.replace(BB_MODE, BB_MODE_OFF);
        RF_POWER.replace(RF_POWER_ON, RF_POWER_TIMERS);
        LL_MODE.write(LL_MODE_OFF);
        IS_SENDING.store(false, Relaxed);
        BB_STATUS.clear(BB_RECEIVING | BB_CRC_ERROR);
        LL_STATUS.write(LL_TX_DONE | LL_RX_DONE);
    }

    fn off(&mut self) {
        self.stop();
        // Its time stands still now, and `wait_for_pause` must not wait for it.
        LL_INTERRUPTS.clear(LL_ALARM_DONE);
        RF_POWER.clear(RF_POWER_ON);
    }

    fn encrypt(&self, key: &Block, block: &Block) -> Block {
        crypto::encrypt(key, block)
    }

    fn random(&mut self) -> [u8; 16] {
        let random = self.random.next();
        core::array::from_fn(|i| random[i / 4].to_le_bytes()[i % 4])
    }
}

static STACK: Shared<(Ble, Hardware)> = Shared::new((Ble::new(), Hardware { random: crypto::Random::new() }));

/// Gives the main loop access to the stack. The radio interrupt is masked meanwhile, so `work` has
/// to be short.
pub fn with<T>(work: impl FnOnce(&mut Ble, &mut Hardware) -> T) -> T {
    Interrupt::Radio.disable();
    // SAFETY: the interrupt is masked, and no `work` calls `with` again, so this is the only
    // reference.
    let (ble, hardware) = unsafe { &mut *STACK.get() };
    let result = work(ble, hardware);
    Interrupt::Radio.enable();
    result
}

#[unsafe(no_mangle)]
#[unsafe(link_section = ".highcode.LLE_IRQHandler")]
extern "riscv-interrupt-m" fn LLE_IRQHandler() {
    let now = now();
    let status = LL_STATUS.read() & LL_INTERRUPTS.read();
    // SAFETY: the interrupt cannot come while `with` holds a reference, and it does not interrupt
    // itself.
    let (ble, radio) = unsafe { &mut *STACK.get() };

    wake();
    // Not the alarm: the stack may replace it before it is handled below.
    LL_STATUS.write(status & !LL_ALARM_DONE);
    if status & LL_CLOCK_DONE != 0 {
        LL_CLOCK.write(u32::MAX);
    }
    let was_sent = status & LL_TX_DONE != 0;
    let was_received = status & LL_RX_DONE != 0;
    if was_sent && was_received {
        // Too late to reply: interrupts were masked for more than a packet, as while flash is
        // written. The alarm lets the stack go on.
        radio.stop();
    } else if was_sent {
        LAST_PACKET_AT.store(now, Relaxed);
        ble.sent(radio, Time(now));
    } else if was_received {
        let has_crc_error = BB_STATUS.has(BB_CRC_ERROR);
        let rssi = (BB_RSSI.read() >> BB_RSSI_SHIFT) as i8;
        LAST_PACKET_AT.store(now, Relaxed);
        BB_STATUS.clear(BB_RECEIVING | BB_CRC_ERROR);
        BB_TX.replace(BB_TX_HOLD, BB_TX_HOLD_ON);
        ble.received(radio, Time(now), (!has_crc_error).then(received_pdu), rssi);
    }
    if LL_STATUS.read() & LL_INTERRUPTS.read() & LL_ALARM_DONE != 0 {
        LL_INTERRUPTS.clear(LL_ALARM_DONE);
        ble.alarm_fired(radio);
    }
}

fn received_pdu() -> &'static [u8] {
    // SAFETY: the radio writes to the buffer again when the next packet arrives. In a connection
    // that is after the reply was sent, when the interrupt has long returned. A scan and
    // `Mode::Together` start to listen again in the interrupt, but do not read the PDU after that.
    let buffer = unsafe { &(*RX_BUFFER.get()).0 };
    buffer.get(..2 + usize::from(buffer[1])).unwrap_or_default()
}

/// Whether a packet is being sent or received. The LEDs must not switch then: the noise would
/// damage it. For the LED interrupt.
#[inline(always)]
pub fn is_busy() -> bool {
    let since = now().wrapping_sub(LAST_PACKET_AT.load(Relaxed));
    BB_STATUS.has(BB_RECEIVING)
        || LL_COMMAND.has(LL_ACTIVE)
            && since > NEXT_BEGINS
            && (IS_SENDING.load(Relaxed) || since < NEXT_FOUND)
}

/// Waits until the radio has nothing to do for this long, but not forever: a scan has no pauses.
#[inline(always)]
pub fn wait_for_pause(pause: u32) {
    const LONGEST_WAIT: u32 = 20;
    let began_at = millis();
    while (LL_COMMAND.has(LL_ACTIVE)
        || LL_INTERRUPTS.has(LL_ALARM_DONE) && LL_ALARM.read() < pause * 1000 * MICROSECOND)
        && millis().wrapping_sub(began_at) < LONGEST_WAIT
    {}
}

/// For good: the interrupt stays masked.
pub fn switch_off() {
    Interrupt::Radio.disable();
    // SAFETY: the interrupt is masked, so this is the only reference.
    unsafe { &mut (*STACK.get()).1 }.off();
}

/// Needs the ADC, so it comes after `Battery::new` and before the first measurement.
pub fn seed_random() {
    // SAFETY: the interrupt is still off, so this is the only reference.
    unsafe { &mut (*STACK.get()).1 }.random.seed();
}

pub fn start() {
    LL_INTERRUPTS.write(0);
    setup::load_registers();
    set_mode(LL_MODE_TUNE);
    setup::calibrate();
    LL_CLOCK.write(u32::MAX);
    // SAFETY: the interrupt is still off, so this is the only reference.
    unsafe { &mut (*STACK.get()).1 }.off();
    LL_STATUS.write(0xFFFF);
    LL_INTERRUPTS.write(LL_TX_DONE | LL_RX_DONE | LL_CLOCK_DONE);
    Interrupt::Radio.set_priority(Priority::Low);
    Interrupt::Radio.enable();
}
