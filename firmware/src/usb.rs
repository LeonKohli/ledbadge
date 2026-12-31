//! USB as a serial port (CDC ACM): no system needs a driver, and browsers can open it with Web
//! Serial. The bytes in both directions are a stream of packets, see core/src/protocol.rs.
//!
//! Endpoint 0 handles the control requests with which the host sets up the device, and
//! endpoint 1 carries the data. An endpoint is given a buffer and then answers the host by
//! itself: with ACK and data, or with NAK ("not now") until the program is done. After each
//! transfer comes an interrupt. DATA0 and DATA1 alternate, so that both sides notice a repeated
//! packet.
//!
//! The descriptors are laid out as in chapter 9 of the USB 2.0 specification and in "Class
//! Definitions for Communication Devices" (CDC).
#![expect(unsafe_code, reason = "the hardware and an interrupt use the buffers")]

use crate::{
    chip::{self, Interrupt, PORT_B, Priority, Pull, Register, Shared},
    power::wake,
};
use badge_core::protocol::PACKET;
use core::{
    ptr::copy_nonoverlapping,
    sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed, Ordering::SeqCst, compiler_fence},
};

const CONTROL: Register<u8> = Register::at(0x4000_8000);
const PULL_UP: u8 = 0x20;
/// Answers with NAK until the interrupt is handled.
const PAUSE: u8 = 0x08;
const DMA: u8 = 0x01;
const PORT: Register<u8> = Register::at(0x4000_8001);
const NO_PULL_DOWN: u8 = 0x80;
const PORT_ON: u8 = 0x01;
const INTERRUPTS: Register<u8> = Register::at(0x4000_8002);
const ADDRESS: Register<u8> = Register::at(0x4000_8003);
const STATE: Register<u8> = Register::at(0x4000_8005);
const IS_SUSPENDED: u8 = 0x04;
const FLAGS: Register<u8> = Register::at(0x4000_8006);
const BUS_RESET: u8 = 0x01;
const TRANSFER: u8 = 0x02;
const STATUS: Register<u8> = Register::at(0x4000_8007);
const ENDPOINT: u8 = 0x0F;
const TOKEN: u8 = 0x30;
const TOKEN_OUT: u8 = 0x00;
const TOKEN_IN: u8 = 0x20;
const TOKEN_SETUP: u8 = 0x30;
const IS_IN_TURN: u8 = 0x40;
const RECEIVED_LEN: Register<u8> = Register::at(0x4000_8008);
/// Which directions of endpoints 1 to 7 are used.
const MODES: [Register<u8>; 3] =
    [Register::at(0x4000_800C), Register::at(0x4000_800D), Register::at(0x4000_800E)];
const ENDPOINT_1_BOTH: u8 = 0xC0;
const ENDPOINT_2_IN: u8 = 0x04;
const BUFFERS: [Register<u16>; 3] =
    [Register::at(0x4000_8010), Register::at(0x4000_8014), Register::at(0x4000_8018)];
const LEN: [Register<u8>; 2] = [Register::at(0x4000_8020), Register::at(0x4000_8024)];
const ANSWER: [Register<u8>; 3] =
    [Register::at(0x4000_8022), Register::at(0x4000_8026), Register::at(0x4000_802A)];
const IN: u8 = 0x03;
const IN_ACK: u8 = 0x00;
const IN_NAK: u8 = 0x02;
const IN_STALL: u8 = 0x03;
const IN_DATA1: u8 = 0x40;
const OUT: u8 = 0x0C;
const OUT_ACK: u8 = 0x00;
const OUT_NAK: u8 = 0x08;
const OUT_STALL: u8 = 0x0C;
const OUT_DATA1: u8 = 0x80;

const PIN_FUNCTIONS: Register<u16> = Register::at(0x4000_101A);
const PINS_FOR_USB: u16 = 0xC0;
/// Port B, the data line that is low while the bus is idle.
const PIN_MINUS: u32 = 1 << 10;

mod request {
    pub const KIND: u8 = 0x60;
    pub const STANDARD: u8 = 0x00;
    pub const CLASS: u8 = 0x20;
    pub const RECIPIENT: u8 = 0x1F;
    pub const TO_ENDPOINT: u8 = 0x02;

    pub const GET_STATUS: u8 = 0;
    pub const CLEAR_FEATURE: u8 = 1;
    pub const SET_FEATURE: u8 = 3;
    pub const SET_ADDRESS: u8 = 5;
    pub const GET_DESCRIPTOR: u8 = 6;
    pub const GET_CONFIGURATION: u8 = 8;
    pub const SET_CONFIGURATION: u8 = 9;
    pub const GET_INTERFACE: u8 = 10;
    pub const SET_INTERFACE: u8 = 11;

    // CDC PSTN subclass
    pub const SET_LINE_CODING: u8 = 0x20;
    pub const GET_LINE_CODING: u8 = 0x21;
    pub const SET_CONTROL_LINE_STATE: u8 = 0x22;
    pub const SEND_BREAK: u8 = 0x23;
}

mod descriptor {
    pub const DEVICE: u8 = 1;
    pub const CONFIGURATION: u8 = 2;
    pub const STRING: u8 = 3;
    pub const INTERFACE: u8 = 4;
    pub const ENDPOINT: u8 = 5;
    pub const CLASS_INTERFACE: u8 = 0x24;

    pub const BULK: u8 = 2;
    pub const INTERRUPT: u8 = 3;
}

const DATA_IN: u8 = 0x81;
const DATA_OUT: u8 = 0x01;
const NOTIFICATION_IN: u8 = 0x82;

#[rustfmt::skip]
static DEVICE: [u8; 18] = [
    18, descriptor::DEVICE, 0x10, 0x01,     // USB 1.1
    2, 0, 0, PACKET as u8,                  // class CDC
    0x16, 0x04, 0x20, 0x50,                 // 0416:5020, as the original firmware
    0x00, 0x03,                             // version 3.0
    0, 1, 0, 1,                             // string 1 is the product
];

#[rustfmt::skip]
static CONFIGURATION: [u8; 67] = [
    9, descriptor::CONFIGURATION, 67, 0, 2, 1, 0, 0x80, 100,    // 200 mA from the bus
    9, descriptor::INTERFACE, 0, 0, 1, 2, 2, 0, 0,              // 0: CDC, ACM
    5, descriptor::CLASS_INTERFACE, 0, 0x10, 0x01,              // CDC 1.1
    5, descriptor::CLASS_INTERFACE, 1, 0, 1,                    // no call management
    4, descriptor::CLASS_INTERFACE, 2, 2,                       // has a line coding
    5, descriptor::CLASS_INTERFACE, 6, 0, 1,                    // 0 controls 1
    7, descriptor::ENDPOINT, NOTIFICATION_IN, descriptor::INTERRUPT, 8, 0, 255,
    9, descriptor::INTERFACE, 1, 0, 2, 10, 0, 0, 0,             // 1: CDC data
    7, descriptor::ENDPOINT, DATA_IN, descriptor::BULK, PACKET as u8, 0, 0,
    7, descriptor::ENDPOINT, DATA_OUT, descriptor::BULK, PACKET as u8, 0, 0,
];

static LANGUAGES: [u8; 4] = [4, descriptor::STRING, 0x09, 0x04]; // English
static PRODUCT: [u8; 18] =
    [18, descriptor::STRING, b'l', 0, b'e', 0, b'd', 0, b'b', 0, b'a', 0, b'd', 0, b'g', 0, b'e', 0];

/// Of words, because the hardware needs them aligned.
type Buffer = [u32; PACKET / 4];

static CONTROL_BUFFER: Shared<Buffer> = Shared::new([0; _]);
/// Out and in, which the hardware expects one after the other.
static DATA_BUFFERS: Shared<[Buffer; 2]> = Shared::new([[0; _]; 2]);

/// Set by the interrupt and cleared by the main loop: the bytes that have arrived. The host gets
/// NAK until then.
static RECEIVED: AtomicU8 = AtomicU8::new(0);
/// The other way round: the host has not fetched the last response yet.
static SENDING: AtomicBool = AtomicBool::new(false);

/// What the control requests need. Only for the interrupt, or while it is off.
struct Device {
    /// What is left of the data for the current request.
    rest: &'static [u8],
    /// Applies only after the host has got the response to SET_ADDRESS.
    new_address: Option<u8>,
    configuration: u8,
    /// There is no real serial port, but the host reads back what it set.
    line_coding: [u8; 7],
    line_coding_follows: bool,
}

static DEVICE_STATE: Shared<Device> = Shared::new(Device {
    rest: &[],
    new_address: None,
    configuration: 0,
    // 115200 8N1
    line_coding: [0x00, 0xC2, 0x01, 0x00, 0, 0, 8],
    line_coding_follows: false,
});

/// The hardware reads the buffer when the endpoint answers with ACK. The fences keep the
/// compiler from moving the copy past that.
fn send_control(data: &[u8]) {
    let len = data.len().min(PACKET);
    // SAFETY: the buffer holds a packet, and the endpoint answers with NAK until below.
    unsafe { copy_nonoverlapping(data.as_ptr(), CONTROL_BUFFER.get().cast(), len) };
    LEN[0].write(len as u8);
    compiler_fence(SeqCst);
    ANSWER[0].replace(IN, IN_ACK);
}

fn reset_data_endpoints() {
    RECEIVED.store(0, Relaxed);
    SENDING.store(false, Relaxed);
    ANSWER[1].write(OUT_ACK | IN_NAK);
    ANSWER[2].write(IN_NAK);
}

/// Only this direction starts again with DATA0. The other one is not affected.
fn reset_endpoint(address: u8) {
    match address {
        DATA_IN => {
            SENDING.store(false, Relaxed);
            ANSWER[1].replace(IN | IN_DATA1, IN_NAK);
        }
        DATA_OUT => {
            RECEIVED.store(0, Relaxed);
            ANSWER[1].replace(OUT | OUT_DATA1, OUT_ACK);
        }
        _ => {}
    }
}

impl Device {
    /// The data for a request, or None to reject it.
    fn answer(&mut self, [kind, request, value, value_high, index, ..]: [u8; 8]) -> Option<&[u8]> {
        self.line_coding_follows = false;
        match kind & request::KIND {
            request::CLASS => match request {
                request::SET_LINE_CODING => self.line_coding_follows = true,
                request::GET_LINE_CODING => return Some(&self.line_coding),
                request::SET_CONTROL_LINE_STATE | request::SEND_BREAK => {}
                _ => return None,
            },
            request::STANDARD => match request {
                request::GET_STATUS => return Some(&[0, 0]),
                // The only feature of an endpoint is that it is halted.
                request::CLEAR_FEATURE if kind & request::RECIPIENT == request::TO_ENDPOINT => {
                    reset_endpoint(index);
                }
                request::CLEAR_FEATURE | request::SET_FEATURE | request::SET_INTERFACE => {}
                request::SET_ADDRESS => self.new_address = Some(value),
                request::GET_DESCRIPTOR => {
                    return match (value_high, value) {
                        (descriptor::DEVICE, 0) => Some(&DEVICE),
                        (descriptor::CONFIGURATION, 0) => Some(&CONFIGURATION),
                        (descriptor::STRING, 0) => Some(&LANGUAGES),
                        (descriptor::STRING, 1) => Some(&PRODUCT),
                        _ => None,
                    };
                }
                request::GET_CONFIGURATION => return Some(core::slice::from_ref(&self.configuration)),
                request::SET_CONFIGURATION => {
                    self.configuration = value;
                    reset_data_endpoints();
                }
                request::GET_INTERFACE => return Some(&[0]),
                _ => return None,
            },
            _ => return None,
        }
        Some(&[])
    }

    /// Only runs while the host sets up the device, so it stays out of the interrupt handler,
    /// which lies in the RAM.
    #[inline(never)]
    fn on_setup(&mut self) {
        // SAFETY: the hardware has written the request and does nothing until the answer.
        let setup: [u8; 8] = unsafe { CONTROL_BUFFER.get().cast::<[u8; 8]>().read() };
        let [.., low, high] = setup;
        let wanted = usize::from(u16::from_le_bytes([low, high]));
        let Some(data) = self.answer(setup) else {
            ANSWER[0].write(OUT_DATA1 | IN_DATA1 | OUT_STALL | IN_STALL);
            return;
        };
        let len = data.len().min(wanted);
        // After a setup packet, both directions start with DATA1.
        ANSWER[0].write(OUT_DATA1 | IN_DATA1 | OUT_ACK | IN_NAK);
        send_control(data.get(..len).unwrap_or_default());
        // Nothing else is longer than a packet.
        self.rest = CONFIGURATION.get(PACKET..len).unwrap_or_default();
    }

    fn on_control_sent(&mut self) {
        if let Some(address) = self.new_address.take() {
            ADDRESS.write(address);
        }
        ANSWER[0].write((ANSWER[0].read() & !IN | IN_NAK) ^ IN_DATA1);
        if !self.rest.is_empty() {
            send_control(core::mem::take(&mut self.rest));
        }
    }

    fn on_bus_reset(&mut self) {
        ADDRESS.write(0);
        self.new_address = None;
        self.configuration = 0;
        ANSWER[0].write(OUT_ACK | IN_NAK);
        reset_data_endpoints();
    }

    fn on_transfer(&mut self, status: u8) {
        match (status & ENDPOINT, status & TOKEN) {
            // For any endpoint, because after the boot loader has run, a setup packet can be
            // reported with a wrong one.
            (_, TOKEN_SETUP) => self.on_setup(),
            (0, TOKEN_IN) => self.on_control_sent(),
            (0, TOKEN_OUT)
                if self.line_coding_follows && usize::from(RECEIVED_LEN.read()) == self.line_coding.len() =>
            {
                // SAFETY: the hardware has written the data and does nothing until the answer.
                self.line_coding = unsafe { CONTROL_BUFFER.get().cast::<[u8; 7]>().read() };
            }
            (1, TOKEN_IN) => {
                ANSWER[1].write((ANSWER[1].read() & !IN | IN_NAK) ^ IN_DATA1);
                SENDING.store(false, Relaxed);
            }
            (1, TOKEN_OUT) if status & IS_IN_TURN != 0 => {
                let len = RECEIVED_LEN.read();
                RECEIVED.store(len, Relaxed);
                // An empty packet only marks the end of a transfer.
                let answer = if len > 0 { OUT_NAK } else { OUT_ACK };
                ANSWER[1].write((ANSWER[1].read() & !OUT | answer) ^ OUT_DATA1);
            }
            _ => {}
        }
    }
}

#[unsafe(no_mangle)]
#[unsafe(link_section = ".highcode.USB_IRQHandler")]
extern "riscv-interrupt-m" fn USB_IRQHandler() {
    let flags = FLAGS.read();
    wake();
    // SAFETY: the main loop only uses it while this interrupt is off.
    let device = unsafe { &mut *DEVICE_STATE.get() };
    if flags & TRANSFER != 0 {
        device.on_transfer(STATUS.read());
    }
    if flags & BUS_RESET != 0 {
        device.on_bus_reset();
    }
    FLAGS.write(flags);
}

/// The next piece of the byte stream, if there is one.
pub fn receive(piece: &mut [u8; PACKET]) -> Option<&[u8]> {
    let len = usize::from(RECEIVED.load(Relaxed)).min(PACKET);
    if len == 0 {
        return None;
    }
    // The fences keep the compiler from reading the buffer before the packet has arrived, or
    // after the endpoint may receive the next one.
    compiler_fence(SeqCst);
    // SAFETY: the buffer holds a packet, and the endpoint answers with NAK until below.
    unsafe { copy_nonoverlapping(DATA_BUFFERS.get().cast(), piece.as_mut_ptr(), len) };
    compiler_fence(SeqCst);
    Interrupt::Usb.disable();
    RECEIVED.store(0, Relaxed);
    ANSWER[1].replace(OUT, OUT_ACK);
    Interrupt::Usb.enable();
    piece.get(..len)
}

/// Whether the host has yet to fetch the last response. Until then, `send` must not be called.
pub fn is_sending() -> bool {
    SENDING.load(Relaxed)
}

/// `data` must be shorter than `PACKET`, because only a short packet ends a transfer.
pub fn send(data: &[u8]) {
    let len = data.len().min(PACKET);
    // SAFETY: the second buffer holds a packet, and the endpoint answers with NAK until below.
    unsafe { copy_nonoverlapping(data.as_ptr(), DATA_BUFFERS.get().cast::<u8>().wrapping_add(PACKET), len) };
    compiler_fence(SeqCst);
    Interrupt::Usb.disable();
    SENDING.store(true, Relaxed);
    LEN[1].write(len as u8);
    ANSWER[1].replace(IN, IN_ACK);
    Interrupt::Usb.enable();
}

pub fn start() {
    CONTROL.write(0);
    for (register, mode) in MODES.into_iter().zip([ENDPOINT_1_BOTH, ENDPOINT_2_IN, 0]) {
        register.write(mode);
    }
    // The hardware only wants the lower half of the addresses.
    BUFFERS[0].write(CONTROL_BUFFER.get().expose_provenance() as u16);
    BUFFERS[1].write(DATA_BUFFERS.get().expose_provenance() as u16);
    // CDC wants this endpoint, but it only answers with NAK and never reads the buffer.
    BUFFERS[2].write(CONTROL_BUFFER.get().expose_provenance() as u16);
    // SAFETY: the interrupt is off.
    unsafe { &mut *DEVICE_STATE.get() }.on_bus_reset();
    PIN_FUNCTIONS.set(PINS_FOR_USB);
    PORT.write(NO_PULL_DOWN | PORT_ON);
    FLAGS.write(0xFF);
    CONTROL.write(PULL_UP | PAUSE | DMA);
    INTERRUPTS.write(BUS_RESET | TRANSFER);
    Interrupt::Usb.set_priority(Priority::Low);
    Interrupt::Usb.enable();
}

/// Leaves the bus.
pub fn stop() {
    Interrupt::Usb.disable();
    CONTROL.write(0);
    PIN_FUNCTIONS.clear(PINS_FOR_USB);
}

/// A computer pulls both data lines down, more strongly than this pin is pulled up here. Only
/// for an idle bus: a packet at this moment would break the connection.
fn has_host() -> bool {
    // The LED interrupt changes the same registers.
    chip::without_interrupts(|| {
        PORT_B.make_inputs(PIN_MINUS, Pull::Up);
        chip::wait_micros(20);
        let is_low = !PORT_B.is_high(PIN_MINUS);
        PORT_B.make_inputs(PIN_MINUS, Pull::None);
        is_low
    })
}

/// Saves power: switches USB off while no computer is connected, and on again.
pub struct Saver {
    is_on: bool,
    polled_at: u32,
}

impl Saver {
    pub fn new() -> Self {
        start();
        Self { is_on: true, polled_at: 0 }
    }

    pub fn poll(&mut self, now: u32) {
        const PERIOD: u32 = 500;
        if now.wrapping_sub(self.polled_at) < PERIOD || self.is_on && !STATE.has(IS_SUSPENDED) {
            return;
        }
        self.polled_at = now;
        let has_host = has_host();
        if has_host != self.is_on {
            self.is_on = has_host;
            if has_host { start() } else { stop() }
        }
    }
}
