/// Durations are counted in half microseconds, the resolution of the radio's
/// timers.
pub const MICROSECOND: u32 = 2;
pub const MILLISECOND: u32 = 1000 * MICROSECOND;

/// Inter-frame space, Core Vol 6 Part B 4.1.1: from the end of a packet to
/// the start of the reply.
pub const T_IFS: u32 = 150 * MICROSECOND;
/// Added to every timeout, because the interrupt can be late.
pub const MARGIN: u32 = 60 * MICROSECOND;

pub const ADVERTISING_CHANNELS: [u8; 3] = [37, 38, 39];

/// How long it takes to send a packet with `len` bytes of payload at
/// 1 Mbit/s, Core Vol 6 Part B 2.1.
pub const fn airtime(len: usize) -> u32 {
    const PREAMBLE: usize = 1;
    const ACCESS_ADDRESS: usize = 4;
    const HEADER: usize = 2;
    const CRC: usize = 3;
    (PREAMBLE + ACCESS_ADDRESS + HEADER + len + CRC) as u32 * 8 * MICROSECOND
}

/// A point in time. The counter wraps every 35 minutes, so only times that
/// are close together can be compared.
#[derive(Clone, Copy, Debug)]
pub struct Time(pub u32);

impl Time {
    #[must_use]
    pub fn plus(self, duration: u32) -> Self {
        Self(self.0.wrapping_add(duration))
    }

    #[must_use]
    pub fn minus(self, duration: u32) -> Self {
        Self(self.0.wrapping_sub(duration))
    }

    pub fn since(self, earlier: Self) -> u32 {
        self.0.wrapping_sub(earlier.0)
    }

    pub fn is_after(self, other: Self) -> bool {
        self.0.wrapping_sub(other.0).cast_signed() > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Channel {
    /// The channel index of Core Vol 6 Part B 1.4.1, which is not in the order
    /// of the frequencies.
    pub index: u8,
    pub access_address: u32,
    pub crc_init: u32,
}

impl Channel {
    /// `position` counts the three advertising channels from 0.
    pub(crate) fn advertising(position: usize) -> Self {
        Self {
            index: ADVERTISING_CHANNELS[position % ADVERTISING_CHANNELS.len()],
            access_address: 0x8E89_BED6,
            crc_init: 0x55_5555,
        }
    }
}

/// 16 bytes for AES, as four little-endian words.
pub type Block = [u32; 4];

/// The radio hardware. A PDU is a header of two bytes, the second of which is
/// the length of the payload, and the payload. The radio adds and removes the
/// preamble, access address and CRC.
pub trait Radio {
    fn now(&self) -> Time;
    /// There is one alarm. A new one replaces it.
    fn set_alarm(&mut self, at: Time);
    /// Sends as soon as possible, then listens for the reply.
    fn start_sending(&mut self, channel: Channel, header: [u8; 2], payload: &[u8]);
    fn start_listening(&mut self, channel: Channel);
    /// Sends `T_IFS` after the packet that was just received.
    fn reply(&mut self, header: [u8; 2], payload: &[u8]);
    /// Listens for the reply to the packet that was just sent.
    fn keep_listening(&mut self);
    /// Stops sending and receiving. The clock and the alarm keep running.
    fn stop(&mut self);
    /// Also stops the clock, until the next alarm is set.
    fn off(&mut self);
    /// Encrypts a block with AES-128.
    fn encrypt(&self, key: &Block, block: &Block) -> Block;
    /// Nobody may be able to guess these numbers: keys are made from them.
    fn random(&mut self) -> [u8; 16];
}
