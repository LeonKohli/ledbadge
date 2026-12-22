use crate::apps::{Context, MENU, Press, Screen, Text};
use crate::canvas::{Canvas, FRAME_BYTES, FULL, Levels, WIDTH};
use crate::pattern::{Error, MAX_SOURCE_BYTES, Pattern};
use crate::platform::{Battery, Button, Link, Platform, RadioMode};
use crate::protocol::{self, CHUNK, Command, Response, Status};
use crate::settings::Settings;
use crate::storage::Object;
use crate::uploads::Uploads;

/// Settings are saved once they have not changed for this long, to spare the
/// flash while someone tries them out.
const SAVE_DELAY_MILLIS: u32 = 3000;
/// The real-time clock counts days in 14 bits.
const CLOCK_END_MILLIS: u64 = (1 << 14) * 86_400_000;
const BATTERY_INTERVAL_MILLIS: u32 = 10_000;
/// Below `EMPTY` the cell would be damaged, below `NO_CELL` there is none.
const EMPTY_MILLIVOLTS: u16 = 3300;
const NO_CELL_MILLIVOLTS: u16 = 2500;
/// How long a streamed frame stays on the display if no other follows.
const STREAM_MILLIS: u32 = 1000;

/// The whole badge. Whoever runs it calls `tick` for every frame and passes on
/// each button press, packet and radio event.
pub struct Badge {
    canvas: Canvas,
    screen: Screen,
    now: u32,
    settings: Settings,
    saved_settings: Settings,
    settings_changed_at: u32,
    battery: Battery,
    battery_read_at: Option<u32>,
    low_battery_readings: u8,
    radio: RadioMode,
    is_phone_connected: bool,
    uploads: Uploads,
    /// The formula that `Command::Try` sends in pieces.
    formula: [u8; MAX_SOURCE_BYTES],
    stream: Stream,
}

/// The frame that `Command::Show` sends in pieces.
struct Stream {
    frame: [u8; FRAME_BYTES],
    shown_at: Option<u32>,
}

impl Badge {
    pub fn new(platform: &mut dyn Platform) -> Self {
        let settings = Settings::load(platform);
        Self {
            canvas: Canvas::EMPTY,
            screen: Screen::name(),
            now: 0,
            settings,
            saved_settings: settings,
            settings_changed_at: 0,
            battery: Battery::default(),
            battery_read_at: None,
            low_battery_readings: 0,
            radio: RadioMode::Off,
            is_phone_connected: false,
            uploads: Uploads::new(),
            formula: [0; MAX_SOURCE_BYTES],
            stream: Stream { frame: [0; FRAME_BYTES], shown_at: None },
        }
    }

    /// Draws the frame for `now`, in milliseconds since the start. Returns it
    /// and the brightness, to which the display scales a level of 255.
    pub fn tick(&mut self, platform: &mut dyn Platform, now: u32) -> (&Levels, u8) {
        self.now = now;
        if let Some(len) = self.uploads.take_image() {
            self.save_settings(platform);
            platform.install_firmware(len);
        }
        self.check_battery(platform);
        if self.settings == self.saved_settings {
            self.settings_changed_at = now;
        } else if now.wrapping_sub(self.settings_changed_at) > SAVE_DELAY_MILLIS {
            self.save_settings(platform);
        }
        self.update_radio(platform);
        if self.screen.is_off() {
            self.save_settings(platform);
            platform.power_off();
        }
        self.draw(platform);
        (&self.canvas.columns, self.settings.brightness())
    }

    /// A long press means the same on every screen: the top button opens or
    /// closes the menu, the side button changes the brightness, and both switch
    /// the badge off. A short press belongs to the app.
    pub fn press(&mut self, platform: &mut dyn Platform, button: Button) {
        self.stream.shown_at = None;
        let press = match button {
            Button::TopLong => {
                self.screen = if self.screen.is_menu() { Screen::name() } else { Screen::menu() };
                return;
            }
            Button::SideLong => return self.settings.next_brightness(),
            Button::Both => {
                self.screen = Screen::off();
                return;
            }
            Button::Top => Press::Top,
            Button::Side => Press::Side,
        };
        let (screen, mut context) = self.split(platform);
        if let Some(next) = screen.app().press(&mut context, press) {
            self.screen = next;
        }
    }

    /// Reports a device that was heard in `RadioMode::Scan`.
    pub fn heard(&mut self, address: [u8; 6], rssi: i8) {
        self.screen.app().heard(self.now, address, rssi);
    }

    /// Reports a pointer in front of the simulated badge, see `Eyes::sensed`.
    pub fn sensed(&mut self, at: (i32, i32), is_stroke: bool) {
        if let Screen::Eyes(eyes) = &mut self.screen {
            eyes.sensed(self.now, at, is_stroke);
        }
    }

    /// Reports that a paired phone has connected or disconnected.
    pub fn bluetooth_connected(&mut self, connected: bool) {
        self.is_phone_connected = connected;
        if !connected {
            self.uploads.phone_disconnected();
        } else if self.screen.is_pairing() {
            self.screen = Screen::name();
        }
    }

    /// Handles a request. Returns `None` if the packet is malformed.
    // Not inlined: its buffers would take up stack while a frame is drawn.
    #[inline(never)]
    pub fn request(&mut self, platform: &mut dyn Platform, link: Link, packet: &[u8]) -> Option<Response> {
        let request = protocol::parse(packet)?;
        let mut response = Response::new(request.sequence);
        let status = match Command::from_id(request.command) {
            None => Status::Unknown,
            Some(command) => match self.execute(platform, link, command, request.body, &mut response) {
                Some(()) => Status::Ok,
                None => Status::Invalid,
            },
        };
        Some(response.finish(status))
    }

    /// Returns `None` if the request is invalid.
    fn execute(
        &mut self,
        platform: &mut dyn Platform,
        link: Link,
        command: Command,
        body: &[u8],
        response: &mut Response,
    ) -> Option<()> {
        match command {
            Command::Hello => self.describe(platform, response),
            Command::Scene => self.screen = Screen::scene(*body.first()?),
            Command::SetTime => {
                let millis = u64::from_le_bytes(bytes_at(body, 0)?);
                if millis >= CLOCK_END_MILLIS {
                    return None;
                }
                platform.set_clock(millis);
            }
            Command::Press => self.press(platform, Button::from_id(*body.first()?)?),
            Command::Screen => {
                let offset = usize::from(u16::from_le_bytes(bytes_at(body, 0)?));
                for i in (offset..FRAME_BYTES).take(CHUNK) {
                    response.push(&[self.canvas.packed_byte(i)]);
                }
            }
            Command::GetSettings => response.push(&self.settings.to_bytes()),
            Command::SetSettings => self.settings = Settings::from_bytes(bytes_at(body, 0)?),
            Command::Read => {
                let object = Object::from_id(*body.first()?)?;
                let offset = u32::from_le_bytes(bytes_at(body, 1)?);
                let len = object.len(platform);
                let mut data = [0; CHUNK];
                let count = len.saturating_sub(offset).min(CHUNK as u32) as usize;
                object.read(platform, offset.min(len), &mut data[..count]);
                response.push(&len.to_le_bytes());
                response.push(&data[..count]);
            }
            Command::Begin => {
                let object = Object::from_id(*body.first()?)?;
                return self.uploads.begin(link, object, u32::from_le_bytes(bytes_at(body, 1)?));
            }
            Command::Write => {
                let offset = u32::from_le_bytes(bytes_at(body, 0)?);
                return self.uploads.write(platform, link, offset, &body[4..], self.now);
            }
            Command::Commit => {
                let crc = u32::from_le_bytes(bytes_at(body, 0)?);
                let object = self.uploads.commit(platform, link, crc)?;
                self.stream.shown_at = None;
                if object != Object::Firmware {
                    self.screen = Screen::showing(object);
                }
            }
            Command::Try => return self.try_formula(body, response),
            Command::Open => {
                let entry = MENU.get(usize::from(*body.first()?))?;
                let (_, mut context) = self.split(platform);
                let screen = (entry.open)(&mut context);
                self.screen = screen;
            }
            Command::Show => {
                let (&offset, part) = body.split_first()?;
                let start = usize::from(offset);
                self.stream.frame.get_mut(start..start + part.len())?.copy_from_slice(part);
                if start + part.len() == FRAME_BYTES {
                    self.stream.shown_at = Some(self.now);
                }
            }
        }
        Some(())
    }

    fn describe(&self, platform: &dyn Platform, response: &mut Response) {
        response.push(&[protocol::VERSION, self.battery.percent(), u8::from(self.battery.charging)]);
        response.push(&self.battery.millivolts.to_le_bytes());
        response.push(&[u8::from(platform.clock().is_some())]);
        response.push(platform.version().as_bytes());
    }

    /// Takes the next piece of a formula and shows the formula as far as it has
    /// come. An empty first piece goes back to the name.
    fn try_formula(&mut self, body: &[u8], response: &mut Response) -> Option<()> {
        let (&start, text) = body.split_first()?;
        let start = usize::from(start);
        if start == 0 && text.is_empty() {
            self.screen = Screen::name();
            return Some(());
        }
        let end = start + text.len();
        self.formula.get_mut(start..end)?.copy_from_slice(text);
        let mut pattern = Pattern::new();
        match pattern.parse(core::str::from_utf8(self.formula.get(..end)?).ok()?) {
            Ok(()) => {
                self.screen = Screen::trying(pattern, self.now);
                Some(())
            }
            Err(error) => {
                let position = match error {
                    Error::Unexpected(position) => position as u16,
                    Error::TooLong => protocol::FORMULA_TOO_LONG,
                };
                response.push(&position.to_le_bytes());
                None
            }
        }
    }

    fn draw(&mut self, platform: &mut dyn Platform) {
        self.canvas.clear();
        self.stream.shown_at.take_if(|at| self.now.wrapping_sub(*at) > STREAM_MILLIS);
        if self.stream.shown_at.is_some() {
            self.canvas.unpack(&self.stream.frame);
        } else if let Some((written, total)) = self.uploads.firmware_progress(self.now) {
            // Drawing an animation would slow the upload down.
            draw_progress(&mut self.canvas, written, total);
        } else {
            let (screen, mut context) = self.split(platform);
            screen.app().draw(&mut context);
        }
    }

    /// Borrows the screen and what it works with at the same time.
    fn split<'a>(&'a mut self, platform: &'a mut dyn Platform) -> (&'a mut Screen, Context<'a>) {
        let context = Context {
            now: self.now,
            canvas: &mut self.canvas,
            settings: &mut self.settings,
            battery: self.battery,
            is_phone_connected: self.is_phone_connected,
            platform,
        };
        (&mut self.screen, context)
    }

    fn update_radio(&mut self, platform: &mut dyn Platform) {
        let mode = self.screen.radio_mode(self.settings.is_bluetooth_off);
        if mode == RadioMode::Off && self.is_phone_connected {
            platform.disconnect();
        }
        if mode != self.radio {
            self.radio = mode;
            platform.set_radio(mode);
        }
    }

    fn save_settings(&mut self, platform: &mut dyn Platform) {
        if self.settings != self.saved_settings {
            self.settings.save(platform);
            self.saved_settings = self.settings;
        }
    }

    /// Switches the badge off when the battery is empty.
    fn check_battery(&mut self, platform: &mut dyn Platform) {
        if self.battery_read_at.is_some_and(|at| self.now.wrapping_sub(at) < BATTERY_INTERVAL_MILLIS) {
            return;
        }
        self.battery_read_at = Some(self.now);
        self.battery = platform.battery();
        let is_empty = (NO_CELL_MILLIVOLTS..EMPTY_MILLIVOLTS).contains(&self.battery.millivolts);
        self.low_battery_readings =
            if is_empty && !self.battery.charging { self.low_battery_readings + 1 } else { 0 };
        if self.low_battery_readings >= 3 {
            self.low_battery_readings = 0;
            self.screen = Screen::off();
        }
    }
}

fn draw_progress(canvas: &mut Canvas, written: u32, total: u32) {
    let total = total.max(1);
    canvas.text_centered(Text::new(format_args!("{}%", written * 100 / total)).as_str(), 0, FULL);
    canvas.fill(0, 9, WIDTH as i32, 2, FULL / 4);
    canvas.fill(0, 9, (written * WIDTH as u32 / total) as i32, 2, FULL);
}

fn bytes_at<const N: usize>(body: &[u8], offset: usize) -> Option<[u8; N]> {
    body.get(offset..offset + N)?.try_into().ok()
}
