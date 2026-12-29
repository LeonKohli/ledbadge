//! Beacons, with which badges nearby share a clock. All of them use the same
//! advertising channel, so a badge hears every beacon while it does not send.

use crate::crypto::Address;
use crate::gatt::SERVICE_UUID;
use crate::radio::{Channel, MILLISECOND, Radio, Time};

const INTERVAL: u32 = 100 * MILLISECOND;

/// PDU type and TxAdd, the header of a packet from a random address that nobody
/// can answer, Core Vol 6 Part B 2.3.
const ADV_NONCONN_IND: u8 = 0x42;
const SERVICE_DATA_128_BIT_UUID: u8 = 0x21;

pub const BEACON_DATA: usize = 8;
const ADDRESS_LEN: usize = 6;
const DATA_START: usize = ADDRESS_LEN + 2 + SERVICE_UUID.len();
const LEN: usize = DATA_START + 4 + BEACON_DATA;
const _: () = assert!(LEN <= ADDRESS_LEN + 31);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beacon {
    /// A clock in milliseconds. It goes on while the beacon waits and travels, so
    /// it is right whenever someone reads it.
    pub time: u32,
    pub data: [u8; BEACON_DATA],
}

impl Beacon {
    pub(crate) const EMPTY: Self = Self { time: 0, data: [0; BEACON_DATA] };

    /// What the beacon of `then` is at `now`.
    pub(crate) fn after(self, then: Time, now: Time) -> Self {
        Self { time: self.time.wrapping_add(now.since(then) / MILLISECOND), ..self }
    }

    pub(crate) fn send(self, radio: &mut impl Radio, sender: Address) {
        let mut payload = [0; LEN];
        payload[..ADDRESS_LEN].copy_from_slice(&sender.bytes);
        payload[ADDRESS_LEN] = (LEN - ADDRESS_LEN - 1) as u8;
        payload[ADDRESS_LEN + 1] = SERVICE_DATA_128_BIT_UUID;
        payload[ADDRESS_LEN + 2..DATA_START].copy_from_slice(&SERVICE_UUID);
        payload[DATA_START..DATA_START + 4].copy_from_slice(&self.time.to_le_bytes());
        payload[DATA_START + 4..].copy_from_slice(&self.data);
        radio.start_sending(channel(), [ADV_NONCONN_IND, LEN as u8], &payload);
    }

    /// The address of the sender and its beacon, if the packet is one.
    pub(crate) fn parse(pdu: &[u8]) -> Option<([u8; ADDRESS_LEN], Self)> {
        const PDU_TYPE_AND_TX_ADD: u8 = 0x4F;
        let (header, payload) = pdu.split_first_chunk::<2>()?;
        let payload: &[u8; LEN] = payload.try_into().ok()?;
        let is_beacon = header[0] & PDU_TYPE_AND_TX_ADD == ADV_NONCONN_IND
            && payload[ADDRESS_LEN + 1] == SERVICE_DATA_128_BIT_UUID
            && payload[ADDRESS_LEN + 2..DATA_START] == SERVICE_UUID;
        let (time, data) = payload[DATA_START..].split_first_chunk()?;
        let beacon = Self { time: u32::from_le_bytes(*time), data: *data.first_chunk()? };
        is_beacon.then_some((*payload.first_chunk()?, beacon))
    }
}

pub fn listen(radio: &mut impl Radio) {
    radio.start_listening(channel());
}

/// Sets the alarm for the next beacon. A random delay of up to 32 ms keeps two
/// badges from colliding again and again.
pub fn schedule(radio: &mut impl Radio) {
    let now = radio.now();
    let delay = now.0.wrapping_mul(0x9E37_79B1) >> 16;
    radio.set_alarm(now.plus(INTERVAL + delay));
}

fn channel() -> Channel {
    Channel::advertising(2)
}
