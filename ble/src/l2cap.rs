//! L2CAP: joins the fragments from link-layer packets to messages, passes each
//! message to the protocol of its channel, and splits outgoing messages into
//! fragments.

use crate::crypto::Address;
use crate::gatt::{ATT_MTU, Gatt, HANDLE_VALUE_CFM, PACKET};
use crate::link::{LL_START_ENC_REQ, Llid};
use crate::pairing::Pairing;
use crate::queue::Queue;
use crate::radio::Radio;

/// Every message starts with its length and channel identifier (CID).
pub const L2CAP_HEADER_LEN: usize = 4;
/// The largest link-layer payload that the badge sends or accepts. It holds a
/// whole message.
pub const MAX_PAYLOAD: usize = L2CAP_HEADER_LEN + ATT_MTU;

/// Fixed channels, Core Vol 3 Part A 2.1.
pub const CID_ATT: u16 = 4;
const CID_LE_SIGNALING: u16 = 5;
pub const CID_SECURITY_MANAGER: u16 = 6;

/// Core Vol 3 Part A 4.20.
const CONNECTION_PARAMETER_UPDATE_REQ: u8 = 0x12;

/// An outgoing L2CAP message or LL control PDU.
#[derive(Clone, Copy)]
pub struct Message {
    is_ll_control: bool,
    len: u8,
    max_len: u8,
    /// How many bytes the phone has acknowledged.
    acknowledged: u8,
    bytes: [u8; MAX_PAYLOAD],
}

impl Message {
    const EMPTY: Self =
        Self { is_ll_control: false, len: 0, max_len: 0, acknowledged: 0, bytes: [0; MAX_PAYLOAD] };

    fn ll_control(pdu: &[u8]) -> Self {
        let mut message = Self { is_ll_control: true, max_len: MAX_PAYLOAD as u8, ..Self::EMPTY };
        message.add(pdu);
        message
    }

    /// `max_len` includes the header.
    pub fn to(cid: u16, max_len: usize) -> Self {
        let mut message = Self { max_len: max_len.min(MAX_PAYLOAD) as u8, ..Self::EMPTY };
        message.add(&[0, 0]);
        message.add(&cid.to_le_bytes());
        message
    }

    /// Truncates to the room that is left.
    pub fn add(&mut self, bytes: &[u8]) {
        let count = bytes.len().min(self.room());
        let start = usize::from(self.len);
        self.bytes[start..start + count].copy_from_slice(&bytes[..count]);
        self.len += count as u8;
        if !self.is_ll_control {
            self.bytes[0] = self.len.saturating_sub(L2CAP_HEADER_LEN as u8);
        }
    }

    pub fn room(&self) -> usize {
        usize::from(self.max_len - self.len)
    }
}

/// The payload of a link-layer packet.
pub struct Fragment<'a> {
    pub llid: Llid,
    pub payload: &'a [u8],
    pub is_more_waiting: bool,
}

pub type Outgoing = Queue<Message, 6>;
/// How many messages a packet from the phone can cause while the phone may send more.
const MAX_RESPONSES: usize = 2;

pub struct L2cap {
    pub gatt: Gatt,
    pub pairing: Pairing,
    pub outgoing: Outgoing,
    /// Nothing may be sent while the phone starts to encrypt.
    pub is_paused: bool,
    /// Length of the fragment that was sent, but not acknowledged yet.
    in_flight: Option<u8>,
    incoming: [u8; MAX_PAYLOAD],
    incoming_len: usize,
}

/// Set as `incoming_len`, this leaves no room for further fragments, until the
/// next message starts.
const IGNORE: usize = MAX_PAYLOAD + 1;

impl L2cap {
    pub const fn new() -> Self {
        Self {
            gatt: Gatt::new(),
            pairing: Pairing::new(),
            outgoing: Queue::new(Message::EMPTY),
            is_paused: false,
            in_flight: None,
            incoming: [0; MAX_PAYLOAD],
            incoming_len: IGNORE,
        }
    }

    /// Starts over with another phone. `addresses` are the phone's and the badge's.
    // Not inlined, or it would end up in RAM with the interrupt handler.
    #[inline(never)]
    pub fn reset(&mut self, addresses: [Address; 2]) {
        self.gatt.reset();
        self.pairing.reset(addresses);
        self.outgoing.clear();
        self.is_paused = false;
        self.in_flight = None;
        self.incoming_len = IGNORE;
    }

    pub fn next_request(&mut self) -> Option<[u8; PACKET]> {
        // The rest stays free for responses to other packets.
        if self.outgoing.free() <= MAX_RESPONSES { None } else { self.gatt.next_request() }
    }

    pub fn send_response(&mut self, response: &[u8]) {
        if let Some(message) = self.gatt.notification(response) {
            self.outgoing.push(message);
        }
    }

    pub fn is_all_acknowledged(&self) -> bool {
        self.outgoing.len() == 0
    }

    /// Whether any packet can be accepted, and the responses to it stored.
    pub fn has_room(&self) -> bool {
        self.gatt.has_room() && self.outgoing.free() >= MAX_RESPONSES
    }

    /// The next fragment to send. It stays the same until it is acknowledged,
    /// and is empty if there is nothing to send.
    pub fn next_fragment(&mut self, max_len: usize) -> Fragment<'_> {
        let are_others_waiting = self.outgoing.len() > 1;
        let Some(message) = self.outgoing.front().filter(|_| !self.is_paused) else {
            self.in_flight = Some(0);
            return Fragment { llid: Llid::Continuation, payload: &[], is_more_waiting: false };
        };
        let rest = usize::from(message.acknowledged)..usize::from(message.len);
        let rest = message.bytes.get(rest).unwrap_or(&[]);
        let len = usize::from(*self.in_flight.get_or_insert(rest.len().min(max_len) as u8));
        let llid = match message {
            // The packet in flight was sent before this message was queued.
            _ if len == 0 => Llid::Continuation,
            Message { is_ll_control: true, .. } => Llid::Control,
            Message { acknowledged: 0, .. } => Llid::Start,
            _ => Llid::Continuation,
        };
        Fragment { llid, payload: &rest[..len], is_more_waiting: len < rest.len() || are_others_waiting }
    }

    /// The fragments that probably come next: the one that `next_fragment` returns, and the one
    /// after it if the phone has to acknowledge the first before.
    pub fn upcoming(&self, max_len: usize) -> [Option<(Llid, &[u8])>; 2] {
        if self.is_paused {
            return [None, None];
        }
        let fragment = |position: usize, start: usize, len: usize| {
            let message = self.outgoing.get(position)?;
            let rest = message.bytes.get(start..usize::from(message.len))?;
            let payload = &rest[..rest.len().min(len)];
            let llid = match message {
                Message { is_ll_control: true, .. } => Llid::Control,
                _ if start == 0 => Llid::Start,
                _ => Llid::Continuation,
            };
            (!payload.is_empty()).then_some((llid, payload))
        };
        let start = self.outgoing.get(0).map_or(0, |message| message.acknowledged.into());
        match self.in_flight {
            None | Some(0) => [fragment(0, start, max_len), None],
            Some(len) => {
                let len = usize::from(len);
                let after = fragment(0, start + len, max_len).or_else(|| fragment(1, 0, max_len));
                [fragment(0, start, len), after]
            }
        }
    }

    /// The phone has received the last fragment. Returns true unless that was
    /// empty.
    pub fn acknowledged(&mut self) -> bool {
        let len = self.in_flight.take().unwrap_or(0);
        let Some(message) = self.outgoing.front().filter(|_| len > 0) else { return false };
        message.acknowledged += len;
        if message.acknowledged == message.len {
            self.is_paused = message.is_ll_control && message.bytes[0] == LL_START_ENC_REQ;
            self.outgoing.pop();
        }
        true
    }

    pub fn send_ll_control(&mut self, pdu: &[u8]) {
        self.outgoing.push(Message::ll_control(pdu));
    }

    /// Both sides encrypt from now on. `response` tells the phone, before
    /// anything else is sent.
    pub fn encrypted(&mut self, radio: &impl Radio, response: &[u8]) {
        self.is_paused = false;
        self.outgoing.push_front(Message::ll_control(response));
        self.gatt.is_encrypted = true;
        if self.pairing.is_bonded(radio) {
            self.gatt.restore_subscriptions();
        }
        if self.pairing.encrypted(radio, &mut self.outgoing) {
            self.outgoing.push(self.gatt.service_changed());
        }
    }

    /// Asks the phone for a connection event every 15 ms. Returns false if
    /// there is no room for the request now.
    pub fn request_short_interval(&mut self) -> bool {
        const IDENTIFIER: u8 = 1;
        const INTERVAL: u16 = 12; // in 1.25 ms
        const LATENCY: u16 = 0;
        const TIMEOUT: u16 = 600; // in 10 ms
        if self.is_paused || self.outgoing.free() <= MAX_RESPONSES {
            return false;
        }
        let mut message = Message::to(CID_LE_SIGNALING, MAX_PAYLOAD);
        message.add(&[CONNECTION_PARAMETER_UPDATE_REQ, IDENTIFIER, 8, 0]);
        message.add([INTERVAL, INTERVAL, LATENCY, TIMEOUT].map(u16::to_le_bytes).as_flattened());
        self.outgoing.push(message);
        true
    }

    // Not inlined, as above.
    #[inline(never)]
    pub fn receive_fragment(&mut self, radio: &mut impl Radio, fragment: &[u8], is_start: bool) {
        if is_start {
            self.incoming_len = 0;
        }
        let end = self.incoming_len + fragment.len();
        let Some(free) = self.incoming.get_mut(self.incoming_len..end) else {
            self.incoming_len = IGNORE;
            return;
        };
        free.copy_from_slice(fragment);
        self.incoming_len = end;

        let message = self.incoming;
        let Some((&[len, len_high, cid, cid_high], payload)) = message[..end].split_first_chunk() else {
            return;
        };
        let len = usize::from(u16::from_le_bytes([len, len_high]));
        if payload.len() < len {
            return;
        }
        self.incoming_len = IGNORE;
        self.handle(radio, u16::from_le_bytes([cid, cid_high]), &payload[..len]);
    }

    fn handle(&mut self, radio: &mut impl Radio, cid: u16, payload: &[u8]) {
        match cid {
            CID_ATT => {
                if payload == [HANDLE_VALUE_CFM] {
                    if self.gatt.is_encrypted {
                        self.pairing.table_is_known(radio);
                    }
                } else if let Some(response) = self.gatt.handle(payload) {
                    self.outgoing.push(response);
                }
            }
            CID_SECURITY_MANAGER => self.pairing.handle(radio, &mut self.outgoing, payload),
            // The response to `request_short_interval` is ignored, too: the
            // link layer sees whether the phone changes the interval.
            _ => {}
        }
    }
}
