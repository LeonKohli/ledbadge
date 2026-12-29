//! The packets that computers, phones and the simulator exchange with the badge.
//!
//! A request is `[length, sequence, command, body...]`, its response
//! `[length, sequence, status, body...]`. The length does not count itself, and
//! the response repeats the sequence number of the request. A request has at
//! most 64 bytes, a response 63, because a USB transfer only ends with a packet
//! of less than 64. Numbers are little-endian.
//!
//! For example, `[3, 7, 1, 200]` starts scene 200, and `[2, 7, 0]` reports
//! success.

/// The most bytes in a packet.
pub const PACKET: usize = 64;
/// The most bytes of an object or a picture in a packet.
pub const CHUNK: usize = 56;
pub const VERSION: u8 = 1;
/// The position that `Command::Try` reports for a formula that is too long.
pub const FORMULA_TOO_LONG: u16 = u16::MAX;

/// Numbers in brackets are sizes in bytes. Objects are numbered as in
/// `storage::Object`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
pub enum Command {
    /// Response: protocol version (1), battery percent (1), charging (1),
    /// battery millivolts (2), clock is set (1), firmware version
    /// as text
    Hello = 0,
    /// Scene (1), see `scene.rs`
    Scene = 1,
    /// Local time in milliseconds since 2020 (8)
    SetTime = 2,
    /// Button (1), see `Button`
    Press = 3,
    /// Offset (2). Response: up to `CHUNK` bytes from there of the picture on
    /// display, packed as in `Canvas::packed_byte`
    Screen = 4,
    /// Response: brightness from 0 to 3 (1), scene behind the name (1), best
    /// score in Snake (2), Bluetooth is off (1), scene that the badge starts with
    /// or 0 for the name (1), zeros (2)
    GetSettings = 5,
    /// The 8 bytes that `GetSettings` returns
    SetSettings = 6,
    /// Object (1), offset (4). Response: total length (4), data
    Read = 7,
    /// Object (1), length (4)
    Begin = 8,
    /// Offset (4), data. The pieces come in order, and all but the last have a
    /// multiple of 4 bytes.
    Write = 9,
    /// CRC-32 (4). Makes the object valid and shows it. A firmware is installed
    /// after the response.
    Commit = 10,
    /// Offset (1), text. Shows the formula sent so far without storing it. An
    /// empty text at offset 0 ends that. Response to an invalid formula: the
    /// position of the error (2) or `FORMULA_TOO_LONG`
    Try = 11,
    /// Offset (1), data. A picture as `Screen` returns it. It appears with its
    /// last byte and stays for a second.
    Show = 12,
    /// App (1), see `ENTRIES` in `apps/mod.rs`
    Open = 13,
    /// Seconds until they expire (1), up to 15 numbers in 65536ths (4 each).
    /// Formulas read them with `in(n)`. Those left out are 0.
    Input = 14,
    /// Text. Shows it once, then goes on with what was there. An empty one ends it.
    Say = 15,
}

impl Command {
    pub fn from_id(id: u8) -> Option<Self> {
        use Command::*;
        [
            Hello,
            Scene,
            SetTime,
            Press,
            Screen,
            GetSettings,
            SetSettings,
            Read,
            Begin,
            Write,
            Commit,
            Try,
            Show,
            Open,
            Input,
            Say,
        ]
        .into_iter()
        .find(|command| *command as u8 == id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
pub enum Status {
    Ok = 0,
    /// There is no such command.
    Unknown = 1,
    /// The body is wrong, or the badge cannot do this now.
    Invalid = 2,
}

/// A response under construction.
pub struct Response {
    bytes: [u8; PACKET],
    len: usize,
}

impl Response {
    pub(crate) fn new(sequence: u8) -> Self {
        let mut bytes = [0; PACKET];
        bytes[1] = sequence;
        Self { bytes, len: 3 }
    }

    /// Cuts off what does not fit.
    pub(crate) fn push(&mut self, data: &[u8]) {
        for (to, &from) in self.bytes[self.len..PACKET - 1].iter_mut().zip(data) {
            *to = from;
            self.len += 1;
        }
    }

    pub(crate) fn finish(mut self, status: Status) -> Self {
        self.bytes[0] = self.len as u8 - 1;
        self.bytes[2] = status as u8;
        self
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

/// Finds the packets in the bytes from a serial port.
pub struct Stream {
    bytes: [u8; 2 * PACKET],
    len: usize,
    added_at: u32,
}

/// After a pause of this length, an unfinished packet is dropped.
const PAUSE_MILLIS: u32 = 200;

impl Default for Stream {
    fn default() -> Self {
        Self::new()
    }
}

impl Stream {
    pub const fn new() -> Self {
        Self { bytes: [0; 2 * PACKET], len: 0, added_at: 0 }
    }

    /// Adds up to `PACKET` bytes. Call `next_packet` until it returns `None`
    /// before adding more, or bytes that do not fit are lost.
    pub fn add(&mut self, now: u32, piece: &[u8]) {
        if piece.is_empty() {
            return;
        }
        if now.wrapping_sub(self.added_at) > PAUSE_MILLIS {
            self.len = 0;
        }
        self.added_at = now;
        for (to, &from) in self.bytes[self.len..].iter_mut().zip(piece) {
            *to = from;
            self.len += 1;
        }
    }

    pub fn next_packet(&mut self) -> Option<[u8; PACKET]> {
        let (&first, _) = self.bytes.get(..self.len)?.split_first()?;
        let size = usize::from(first) + 1;
        if !(3..=PACKET).contains(&size) {
            self.len = 0;
            return None;
        }
        if size > self.len {
            return None;
        }
        let mut packet = [0; PACKET];
        packet[..size].copy_from_slice(&self.bytes[..size]);
        self.bytes.copy_within(size..self.len, 0);
        self.len -= size;
        Some(packet)
    }
}

pub struct Request<'a> {
    pub sequence: u8,
    pub command: u8,
    pub body: &'a [u8],
}

pub fn parse(packet: &[u8]) -> Option<Request<'_>> {
    let (&len, rest) = packet.split_first()?;
    match rest.get(..len as usize)? {
        [sequence, command, body @ ..] => Some(Request { sequence: *sequence, command: *command, body }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_packets_in_a_stream() {
        let mut stream = Stream::new();
        let mut sequences = |now, piece: &[u8]| {
            stream.add(now, piece);
            core::iter::from_fn(|| stream.next_packet()).map(|packet| packet[1]).collect::<Vec<_>>()
        };
        assert_eq!(sequences(1000, &[2, 1, 0, 3, 2]), [1]);
        assert_eq!(sequences(1100, &[0, 9, 2, 3, 0, 2, 4]), [2, 3]);
        assert_eq!(sequences(1400, &[2, 5, 0]), [5], "the unfinished 4 is dropped");
        assert_eq!(sequences(1410, b"AT\r"), [], "a modem check");
        assert_eq!(sequences(1420, &[2, 6, 0]), [6]);
    }
}
