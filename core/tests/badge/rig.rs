use badge_core::protocol::{CHUNK, Command, Status};
use badge_core::storage::{BLOCK, FLASH_SIZE, Object, crc32};
use badge_core::{Badge, Battery, Beacon, Button, Levels, Link, Platform, RadioMode};

pub const FRAME_MILLIS: u32 = 20;
/// `leds_show` rounds lower levels down to dark, even at full brightness.
const VISIBLE_LEVEL: u8 = 12;

pub struct Board {
    flash: Vec<u8>,
    now: u32,
    clock_offset: Option<u64>,
    random_state: u32,
    pub radio: RadioMode,
    pub beacon: Option<Beacon>,
    pub pairing_code: Option<u32>,
    pub pairing_answer: Option<bool>,
    pub installed: Option<u32>,
    pub millivolts: u16,
    /// The power fails during the last of this many flash accesses.
    pub power_fails_after: Option<u32>,
    /// The flash does not take this write, counted from 0.
    pub lost_write: Option<u32>,
}

impl Board {
    /// How many of `len` bytes a flash access still reaches.
    fn powered(&mut self, len: usize) -> usize {
        match &mut self.power_fails_after {
            None => len,
            Some(0) => 0,
            Some(left) => {
                *left -= 1;
                if *left == 0 { len / 8 * 4 } else { len }
            }
        }
    }
}

impl Platform for Board {
    fn version(&self) -> &str {
        "test"
    }

    fn flash_read(&self, address: u32, buffer: &mut [u8]) {
        buffer.copy_from_slice(&self.flash[address as usize..][..buffer.len()]);
    }

    fn flash_erase(&mut self, address: u32) {
        assert!(address.is_multiple_of(BLOCK));
        let len = self.powered(BLOCK as usize);
        // An erase that is cut short can leave any part of the block as it was.
        self.flash[address as usize..][..BLOCK as usize][BLOCK as usize - len..].fill(0xff);
    }

    fn flash_write(&mut self, address: u32, data: &[u8]) {
        assert!(address.is_multiple_of(4));
        if let Some(left) = self.lost_write {
            self.lost_write = left.checked_sub(1);
            if left == 0 {
                return;
            }
        }
        let data = &data[..self.powered(data.len())];
        for (stored, byte) in self.flash[address as usize..].iter_mut().zip(data) {
            // As in real flash, writing can only clear bits.
            *stored &= byte;
        }
    }

    fn clock(&self) -> Option<u64> {
        self.clock_offset.map(|offset| offset + u64::from(self.now))
    }

    fn set_clock(&mut self, millis: u64) {
        self.clock_offset = Some(millis.saturating_sub(u64::from(self.now)));
    }

    fn battery(&mut self) -> Battery {
        Battery { millivolts: self.millivolts, charging: false }
    }

    fn random(&mut self) -> u32 {
        self.random_state ^= self.random_state << 13;
        self.random_state ^= self.random_state >> 17;
        self.random_state ^= self.random_state << 5;
        self.random_state
    }

    fn set_radio(&mut self, mode: RadioMode) {
        self.radio = mode;
    }

    fn set_beacon(&mut self, beacon: Beacon) {
        self.beacon = Some(beacon);
    }

    fn pairing_number(&mut self) -> Option<u8> {
        None
    }

    fn pairing_code(&mut self) -> Option<u32> {
        self.pairing_code
    }

    fn confirm_pairing(&mut self, are_same: bool) {
        self.pairing_answer = Some(are_same);
    }

    fn disconnect(&mut self) {}

    fn power_off(&mut self) {}

    fn install_firmware(&mut self, len: u32) {
        self.installed = Some(len);
    }
}

pub struct Rig {
    pub board: Board,
    pub badge: Box<Badge>,
}

impl Rig {
    pub fn new() -> Self {
        let mut board = Board {
            flash: vec![0xff; FLASH_SIZE as usize],
            now: 0,
            clock_offset: None,
            random_state: 0x2f6e_2b1d,
            radio: RadioMode::Off,
            beacon: None,
            pairing_code: None,
            pairing_answer: None,
            installed: None,
            millivolts: 4000,
            power_fails_after: None,
            lost_write: None,
        };
        let badge = Box::new(Badge::new(&mut board));
        Self { board, badge }
    }

    pub fn restart(&mut self) {
        *self.badge = Badge::new(&mut self.board);
    }

    pub fn frame(&mut self, now: u32) -> Levels {
        self.board.now = now;
        *self.badge.tick(&mut self.board, now).0
    }

    /// Draws a frame and counts the pixels that are not dark.
    pub fn lit(&mut self, now: u32) -> usize {
        self.frame(now).as_flattened().iter().filter(|&&level| level >= VISIBLE_LEVEL).count()
    }

    pub fn now(&self) -> u32 {
        self.board.now
    }

    /// Lets `millis` pass without drawing the frames in between.
    pub fn wait(&mut self, millis: u32) {
        self.frame(self.board.now + millis);
    }

    pub fn press(&mut self, button: Button) {
        self.badge.press(&mut self.board, button);
    }

    pub fn phone_connected(&mut self, connected: bool) {
        self.badge.bluetooth_connected(connected);
    }

    /// Returns the status and the body of the response.
    pub fn send(&mut self, link: Link, command: Command, body: &[u8]) -> (Status, Vec<u8>) {
        const SEQUENCE: u8 = 7;
        let packet = [&[body.len() as u8 + 2, SEQUENCE, command as u8], body].concat();
        let response = self.badge.request(&mut self.board, link, &packet).unwrap();
        let [len, SEQUENCE, status, body @ ..] = response.as_bytes() else { panic!("malformed response") };
        assert_eq!(usize::from(*len), body.len() + 2);
        let statuses = [Status::Ok, Status::Unknown, Status::Invalid];
        let status = statuses.into_iter().find(|known| *known as u8 == *status).unwrap();
        (status, body.to_vec())
    }

    /// Sends a request over USB that has to succeed.
    pub fn usb(&mut self, command: Command, body: &[u8]) -> Vec<u8> {
        let (status, body) = self.send(Link::Usb, command, body);
        assert_eq!(status, Status::Ok, "{command:?}");
        body
    }

    pub fn begin(&mut self, link: Link, object: Object, len: usize) -> Status {
        let body = [&[object as u8][..], &(len as u32).to_le_bytes()].concat();
        self.send(link, Command::Begin, &body).0
    }

    pub fn write(&mut self, link: Link, offset: usize, piece: &[u8]) -> Status {
        self.send(link, Command::Write, &[&(offset as u32).to_le_bytes(), piece].concat()).0
    }

    pub fn upload_with_crc(&mut self, link: Link, object: Object, data: &[u8], crc: u32) -> Status {
        assert_eq!(self.begin(link, object, data.len()), Status::Ok);
        for (i, piece) in data.chunks(CHUNK).enumerate() {
            assert_eq!(self.write(link, i * CHUNK, piece), Status::Ok);
        }
        self.send(link, Command::Commit, &crc.to_le_bytes()).0
    }

    pub fn upload(&mut self, link: Link, object: Object, data: &[u8]) -> Status {
        self.upload_with_crc(link, object, data, crc32(data))
    }

    /// Stores an object over USB.
    pub fn store(&mut self, object: Object, data: &[u8]) {
        assert_eq!(self.upload(Link::Usb, object, data), Status::Ok);
    }

    pub fn read(&mut self, object: Object) -> Vec<u8> {
        let mut data = Vec::new();
        loop {
            let offset = (data.len() as u32).to_le_bytes();
            let response = self.usb(Command::Read, &[&[object as u8][..], &offset].concat());
            if response.len() == 4 {
                return data;
            }
            data.extend_from_slice(&response[4..]);
        }
    }

    /// Shows `scene` with the name, at full brightness.
    pub fn set_backdrop(&mut self, scene: u8) {
        self.usb(Command::SetSettings, &[3, scene, 0, 0, 0, 0, 0, 0]);
    }
}

pub const LIT_COLUMN: [u8; 6] = [0xff; 6];
pub const DARK_COLUMN: [u8; 6] = [0; 6];

/// A name of a single page, see `name_pages.rs`.
pub fn name(columns: &[[u8; 6]], entrance: u8, seconds: u8) -> Vec<u8> {
    let [width, width_high] = (columns.len() as u16).to_le_bytes();
    [&[1, width, width_high, entrance << 4, seconds], columns.as_flattened()].concat()
}
