//! What the badge keeps in its program flash.
//!
//! | Address   | Size    | Content                      |
//! |-----------|---------|------------------------------|
//! | `0x00000` | 120 KiB | the running firmware         |
//! | `0x20000` | 120 KiB | staging area                 |
//! | `0x3E000` | 4 KiB   | settings, second place       |
//! | `0x3F000` | 4 KiB   | Bluetooth keys, second place |
//! | `0x40000` | 160 KiB | film                         |
//! | `0x68000` | 8 KiB   | name                         |
//! | `0x6A000` | 4 KiB   | patterns                     |
//! | `0x6B000` | 4 KiB   | settings                     |
//! | `0x6C000` | 4 KiB   | Bluetooth keys               |
//! | `0x6D000` | 8 KiB   | name, second place           |
//! | `0x6F000` | 4 KiB   | patterns, second place       |
//!
//! Every object but the firmware starts with a header of 8 bytes, `MAGIC` and
//! its length. An object with two places goes to the one that is not in use, and
//! the old one counts until the new one is complete.
//!
//! A new firmware is written to the staging area, checked there against its
//! checksum and with `is_firmware`, and then copied over the running one. The
//! checks find errors of the transfer, incomplete files and files for another
//! device, but they are no signature. If the power fails during the copy, only
//! the chip's boot loader can install a firmware (`just rescue`).

use crate::platform::Platform;

pub const FLASH_SIZE: u32 = 0x70000;
/// The smallest part of the flash that can be erased.
pub const BLOCK: u32 = 4096;
/// The most space that a firmware may take. `firmware/board/badge.ld` has the
/// same limit.
pub const FIRMWARE_MAX: u32 = 0x1e000;
pub const STAGING: u32 = 0x20000;

const HEADER: u32 = 8;
const MAGIC: u32 = 0x3043_3430;
const FIRMWARE_MARK: [u8; 4] = *b"LEDB";
/// The first instruction of a firmware, `FIRMWARE_MARK` and the length of the
/// image, see `firmware/wch/startup_CH583.S`.
pub const FIRMWARE_HEAD: usize = 12;

/// Whether an image of `len` bytes that starts with `head` is a whole firmware for
/// this badge. Up to version 1.4.0, images did not contain their length.
pub fn is_firmware(head: &[u8; FIRMWARE_HEAD], len: u32) -> bool {
    len >= FIRMWARE_HEAD as u32 && head[4..8] == FIRMWARE_MARK && head[8..] == len.to_le_bytes()
}

/// Something that is stored on the badge. The numbers are part of the protocol,
/// which cannot reach the last two this way.
#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
pub enum Object {
    Firmware = 0,
    /// See `name_pages.rs`.
    Name = 1,
    /// Formulas, one per line.
    Patterns = 2,
    /// See `film.rs`.
    Film = 3,
    Settings = 4,
    /// Lets paired phones connect. They must never leave the badge.
    BluetoothKeys = 5,
}

impl Object {
    pub fn from_id(id: u8) -> Option<Self> {
        [Self::Firmware, Self::Name, Self::Patterns, Self::Film]
            .into_iter()
            .find(|object| *object as u8 == id)
    }

    /// The addresses where the object can be, and its size, all whole blocks.
    const fn places(self) -> (&'static [u32], u32) {
        match self {
            Self::Firmware => (&[STAGING], FIRMWARE_MAX),
            Self::Film => (&[0x40000], 0x28000),
            Self::Name => (&[0x68000, 0x6d000], 0x2000),
            Self::Patterns => (&[0x6a000, 0x6f000], 0x1000),
            Self::Settings => (&[0x6b000, 0x3e000], 0x1000),
            Self::BluetoothKeys => (&[0x6c000, 0x3f000], 0x1000),
        }
    }

    /// The firmware has no header, because it is copied to its place as it is.
    const fn header(self) -> u32 {
        if matches!(self, Self::Firmware) { 0 } else { HEADER }
    }

    /// What the object contains before anything is stored.
    const fn built_in(self) -> &'static [u8] {
        match self {
            Self::Patterns => include_bytes!("patterns.txt").trim_ascii_end(),
            _ => &[],
        }
    }

    /// The address and length of what is stored. If the power failed before the
    /// old one of two was invalidated, both are complete and either will do.
    fn stored(self, platform: &dyn Platform) -> Option<(u32, u32)> {
        if self.header() == 0 {
            return None;
        }
        let (places, size) = self.places();
        places.iter().find_map(|&start| {
            let mut header = [0; HEADER as usize];
            platform.flash_read(start, &mut header);
            let [a, b, c, d, len @ ..] = header;
            let len = u32::from_le_bytes(len);
            (u32::from_le_bytes([a, b, c, d]) == MAGIC && len <= size - HEADER).then_some((start, len))
        })
    }

    pub fn len(self, platform: &dyn Platform) -> u32 {
        self.stored(platform).map_or(self.built_in().len() as u32, |(_, len)| len)
    }

    /// Fills the buffer from `offset`. Both have to lie within the length.
    pub fn read(self, platform: &dyn Platform, offset: u32, buffer: &mut [u8]) {
        if let Some((start, _)) = self.stored(platform) {
            platform.flash_read(start + self.header() + offset, buffer);
        } else {
            buffer.copy_from_slice(&self.built_in()[offset as usize..][..buffer.len()]);
        }
    }
}

/// An object on its way into the flash. `commit` writes the header last, so an
/// interrupted upload never leaves a damaged object: the old one stays if there
/// is a second place, and otherwise the object is empty.
pub struct Upload {
    object: Object,
    start: u32,
    /// Where the object is that this one replaces, if that is another place.
    old: Option<u32>,
    total: u32,
    written: u32,
    erased_to: u32,
}

impl Upload {
    pub fn begin(platform: &dyn Platform, object: Object, total: u32) -> Option<Self> {
        let (places, size) = object.places();
        let stored = object.stored(platform).map(|(start, _)| start);
        let start = *places.iter().find(|&&start| Some(start) != stored).or(places.first())?;
        let old = stored.filter(|&old| old != start);
        (total <= size - object.header()).then_some(Self {
            object,
            start,
            old,
            total,
            written: 0,
            erased_to: start,
        })
    }

    /// Takes the pieces in order. All but the last have a multiple of 4 bytes.
    pub fn write(&mut self, platform: &mut dyn Platform, offset: u32, data: &[u8]) -> bool {
        if offset != self.written {
            return false;
        }
        let end = offset + data.len() as u32;
        if end > self.total || (!end.is_multiple_of(4) && end != self.total) {
            return false;
        }
        let address = self.start + self.object.header() + offset;
        self.erase_to(platform, address + data.len() as u32);
        platform.flash_write(address, data);
        self.written = end;
        true
    }

    /// Checks what the flash contains and makes the object valid.
    pub fn commit(mut self, platform: &mut dyn Platform, crc: u32) -> bool {
        let start = self.start;
        if self.written != self.total || (self.object == Object::Firmware && !self.is_firmware(platform)) {
            return false;
        }
        self.erase_to(platform, start + self.object.header());
        let mut sum = Crc::new();
        let mut buffer = [0; 64];
        let mut at = 0;
        while at < self.total {
            let piece = &mut buffer[..(self.total - at).min(64) as usize];
            platform.flash_read(start + self.object.header() + at, piece);
            sum.add(piece);
            at += piece.len() as u32;
        }
        if sum.finish() != crc {
            return false;
        }
        if self.object.header() > 0 {
            let header = (u64::from(self.total) << 32 | u64::from(MAGIC)).to_le_bytes();
            platform.flash_write(start, &header);
            let mut stored = [0; HEADER as usize];
            platform.flash_read(start, &mut stored);
            if stored != header {
                return false;
            }
        }
        if let Some(old) = self.old {
            invalidate(platform, old);
        }
        true
    }

    fn is_firmware(&self, platform: &dyn Platform) -> bool {
        let mut head = [0; FIRMWARE_HEAD];
        platform.flash_read(self.start, &mut head);
        is_firmware(&head, self.total)
    }

    pub fn object(&self) -> Object {
        self.object
    }

    pub fn written(&self) -> u32 {
        self.written
    }

    pub fn total(&self) -> u32 {
        self.total
    }

    fn erase_to(&mut self, platform: &mut dyn Platform, end: u32) {
        if self.erased_to == self.start && self.object.header() > 0 {
            invalidate(platform, self.start);
        }
        while self.erased_to < end {
            platform.flash_erase(self.erased_to);
            self.erased_to += BLOCK;
        }
    }
}

/// Clears the `MAGIC` of an object. Erasing alone could leave a valid header in
/// front of damaged content if the power fails meanwhile.
fn invalidate(platform: &mut dyn Platform, start: u32) {
    platform.flash_write(start, &[0; 4]);
}

pub fn store(platform: &mut dyn Platform, object: Object, data: &[u8]) {
    if let Some(mut upload) = Upload::begin(platform, object, data.len() as u32) {
        upload.write(platform, 0, data);
        upload.commit(platform, crc32(data));
    }
}

/// CRC-32 as in zip and Ethernet.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.add(data);
    crc.finish()
}

struct Crc(u32);

impl Crc {
    fn new() -> Self {
        Self(!0)
    }

    fn add(&mut self, data: &[u8]) {
        for &byte in data {
            self.0 ^= u32::from(byte);
            for _ in 0..8 {
                self.0 = self.0 >> 1 ^ (0xedb8_8320 & (self.0 & 1).wrapping_neg());
            }
        }
    }

    fn finish(self) -> u32 {
        !self.0
    }
}
