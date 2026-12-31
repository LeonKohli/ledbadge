use crate::apps::{Context, ENTRIES, Press, Screen, Text, draw_steps};
use crate::canvas::{Canvas, FRAME_BYTES, FULL, Levels, WIDTH};
use crate::message::Message;
use crate::pattern::{Error, INPUTS, MAX_SOURCE_BYTES, Pattern};
use crate::platform::{Battery, Beacon, Button, Link, Platform, RadioMode};
use crate::protocol::{self, CHUNK, Command, Response, Status};
use crate::scene::{self, ALL_IN_TURN, FIRST_PATTERN, NOTHING};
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
/// About a tenth of the charge is left.
const LOW_MILLIVOLTS: u16 = 3670;
/// With less, the power could fail while a new firmware replaces the old one.
const INSTALL_MILLIVOLTS: u16 = 3600;
/// The menu closes when nobody uses it, because a jacket can open it.
const MENU_MILLIS: u32 = 15_000;
/// How long a streamed frame stays on the display if no other follows.
const STREAM_MILLIS: u32 = 1000;
/// How long the display shows the brightness after the side button has changed it.
const BRIGHTNESS_MILLIS: u32 = 1000;
/// A low battery limits the brightness to this.
const LOW_BATTERY_BRIGHTNESS: u8 = 75;

/// The whole badge. Whoever runs it calls `tick` for every frame and passes on
/// each button press, packet and radio event.
pub struct Badge {
    canvas: Canvas,
    screen: Screen,
    now: u32,
    pressed_at: u32,
    settings: Settings,
    saved_settings: Settings,
    /// The settings at the last frame.
    last_settings: Settings,
    settings_changed_at: u32,
    battery: Battery,
    battery_read_at: Option<u32>,
    empty_readings: u8,
    /// Stays true until the badge is charged, as the voltage rises again when the
    /// display gets darker.
    is_battery_low: bool,
    radio: RadioMode,
    is_phone_connected: bool,
    menu_places: [usize; 2],
    /// Whether the app was opened from the second menu.
    is_from_more: bool,
    uploads: Uploads,
    /// The formula that `Command::Try` sends in pieces.
    formula: [u8; MAX_SOURCE_BYTES],
    stream: Stream,
    message: Message,
    brightness_changed_at: Option<u32>,
    inputs: [i32; INPUTS],
    /// When the inputs came and for how many milliseconds they count.
    inputs_since: Option<(u32, u32)>,
}

/// The frame that `Command::Show` sends in pieces.
struct Stream {
    frame: [u8; FRAME_BYTES],
    shown_at: Option<u32>,
}

impl Badge {
    pub fn new(platform: &mut dyn Platform) -> Self {
        let mut settings = Settings::load(platform);
        // An upload that broke off leaves no film.
        if !scene::exists(platform, settings.start_scene) {
            settings.start_scene = NOTHING;
        }
        Self {
            canvas: Canvas::EMPTY,
            screen: Screen::start(settings.start_scene),
            now: 0,
            pressed_at: 0,
            settings,
            saved_settings: settings,
            last_settings: settings,
            settings_changed_at: 0,
            battery: Battery::default(),
            battery_read_at: None,
            empty_readings: 0,
            is_battery_low: false,
            radio: RadioMode::Off,
            is_phone_connected: false,
            menu_places: [0; 2],
            is_from_more: false,
            uploads: Uploads::new(),
            formula: [0; MAX_SOURCE_BYTES],
            stream: Stream { frame: [0; FRAME_BYTES], shown_at: None },
            message: Message::new(),
            brightness_changed_at: None,
            inputs: [0; INPUTS],
            inputs_since: None,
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
        if self.screen.is_menu() && now.wrapping_sub(self.pressed_at) > MENU_MILLIS {
            self.show(Screen::start(self.settings.start_scene));
        }
        if matches!(self.screen, Screen::Name(_)) {
            self.menu_places = [0; 2];
            self.is_from_more = false;
        }
        if let Some(scene) = self.screen.start_scene() {
            self.settings.start_scene = scene;
        }
        if self.settings != self.last_settings {
            self.last_settings = self.settings;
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
        let limit = if self.is_battery_low { LOW_BATTERY_BRIGHTNESS } else { u8::MAX };
        let brightness = self.settings.brightness().min(limit);
        (&self.canvas.columns, brightness)
    }

    /// A long press means the same on every screen: the top button goes back, from an
    /// app to the menu that it was opened from, and from there to the name. Held for
    /// longer, it switches the badge off. The side button changes the brightness. A
    /// short press belongs to the app.
    pub fn press(&mut self, platform: &mut dyn Platform, button: Button) {
        self.stream.shown_at = None;
        let had_message = self.message.end();
        self.brightness_changed_at = None;
        self.pressed_at = self.now;
        let press = match button {
            Button::TopLong => {
                self.screen = match self.screen {
                    Screen::Menu(_) => Screen::name(),
                    Screen::More(_) => Screen::menu(),
                    _ if self.is_from_more => Screen::more(),
                    _ => Screen::menu(),
                };
                return;
            }
            Button::SideLong => {
                self.settings.next_brightness();
                self.brightness_changed_at = Some(self.now);
                return;
            }
            Button::Off => {
                self.screen = Screen::off();
                return;
            }
            // The press was meant for the message.
            Button::Top | Button::Side if had_message => return,
            Button::Top => Press::Top,
            Button::Side => Press::Side,
        };
        if self.screen.is_menu() {
            self.is_from_more = matches!(self.screen, Screen::More(_));
        }
        let (screen, mut context) = self.split(platform);
        if let Some(next) = screen.app().press(&mut context, press) {
            self.screen = next;
        }
    }

    /// Reports a device that was heard in `RadioMode::Scan`.
    pub fn heard(&mut self, address: [u8; 6], rssi: i8) {
        self.screen.app().heard(self.now, address, rssi);
    }

    /// Reports a beacon of another badge, heard in `RadioMode::Together`.
    pub fn heard_beacon(&mut self, address: [u8; 6], beacon: Beacon) {
        self.screen.app().heard_beacon(self.now, address, beacon);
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
            self.show(Screen::start(self.settings.start_scene));
            let _ = self.message.show("Paired", self.now);
        }
    }

    /// Goes to a screen that the user did not open through the menu.
    fn show(&mut self, screen: Screen) {
        self.screen = screen;
        self.menu_places = [0; 2];
        self.is_from_more = false;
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
            Command::Scene => self.show(Screen::scene(*body.first()?)),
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
                if object == Object::Firmware && self.is_battery_below(INSTALL_MILLIVOLTS) {
                    return None;
                }
                return self.uploads.begin(platform, link, object, u32::from_le_bytes(bytes_at(body, 1)?));
            }
            Command::Write => {
                let offset = u32::from_le_bytes(bytes_at(body, 0)?);
                return self.uploads.write(platform, link, offset, &body[4..], self.now);
            }
            Command::Commit => {
                let crc = u32::from_le_bytes(bytes_at(body, 0)?);
                let object = self.uploads.commit(platform, link, crc)?;
                self.stream.shown_at = None;
                // The number may now stand for another pattern.
                if object == Object::Patterns
                    && (FIRST_PATTERN..ALL_IN_TURN).contains(&self.settings.start_scene)
                {
                    self.settings.start_scene = NOTHING;
                }
                if object != Object::Firmware {
                    self.show(Screen::showing(object));
                }
            }
            Command::Try => return self.try_formula(body, response),
            Command::Open => {
                let entry = ENTRIES.get(usize::from(*body.first()?))?;
                // The user did not come through the menu.
                self.menu_places = [0; 2];
                self.is_from_more = false;
                let (_, mut context) = self.split(platform);
                let screen = (entry.open)(&mut context);
                self.screen = screen;
            }
            Command::Input => {
                let (&seconds, numbers) = body.split_first()?;
                self.inputs =
                    core::array::from_fn(|n| bytes_at(numbers, n * 4).map_or(0, i32::from_le_bytes));
                self.inputs_since = Some((self.now, u32::from(seconds) * 1000));
            }
            Command::Say => return self.message.show(core::str::from_utf8(body).ok()?, self.now),
            Command::Show => {
                let (&offset, part) = body.split_first()?;
                let start = usize::from(offset);
                self.stream.frame.get_mut(start..start + part.len())?.copy_from_slice(part);
                if start + part.len() == FRAME_BYTES {
                    self.stream.shown_at = Some(self.now);
                    self.canvas.unpack(&self.stream.frame);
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
            self.show(Screen::name());
            return Some(());
        }
        let end = start + text.len();
        self.formula.get_mut(start..end)?.copy_from_slice(text);
        let mut pattern = Pattern::new();
        match pattern.parse(core::str::from_utf8(self.formula.get(..end)?).ok()?) {
            Ok(()) => {
                self.show(Screen::trying(pattern, self.now));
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
        self.stream.shown_at.take_if(|at| self.now.wrapping_sub(*at) > STREAM_MILLIS);
        if self.stream.shown_at.is_some() {
            // The canvas keeps the frame while the pieces of the next one arrive.
            return;
        }
        if self.inputs_since.take_if(|(at, valid)| self.now.wrapping_sub(*at) > *valid).is_some() {
            self.inputs = [0; INPUTS];
        }
        self.canvas.clear();
        self.brightness_changed_at.take_if(|at| self.now.wrapping_sub(*at) > BRIGHTNESS_MILLIS);
        if let Some((written, total)) = self.uploads.firmware_progress(self.now) {
            // Drawing an animation would slow the upload down.
            draw_progress(&mut self.canvas, written, total);
        } else if self.brightness_changed_at.is_some() {
            draw_steps(&mut self.canvas, self.settings.brightness_step);
        } else if !self.message.draw(&mut self.canvas, self.now) {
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
            menu_places: &mut self.menu_places,
            inputs: &self.inputs,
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

    fn is_battery_below(&self, millivolts: u16) -> bool {
        !self.battery.charging && (NO_CELL_MILLIVOLTS..millivolts).contains(&self.battery.millivolts)
    }

    /// Saves power when the battery is low. When it is empty, shows the charge for a
    /// moment and switches the badge off.
    fn check_battery(&mut self, platform: &mut dyn Platform) {
        if self.battery_read_at.is_some_and(|at| self.now.wrapping_sub(at) < BATTERY_INTERVAL_MILLIS) {
            return;
        }
        self.battery_read_at = Some(self.now);
        self.battery = platform.battery();
        self.is_battery_low =
            !self.battery.charging && (self.is_battery_low || self.is_battery_below(LOW_MILLIVOLTS));
        self.empty_readings =
            if self.is_battery_below(EMPTY_MILLIVOLTS) { self.empty_readings + 1 } else { 0 };
        match self.empty_readings {
            0 | 1 => {}
            2 => self.screen = Screen::info(),
            _ => {
                self.empty_readings = 0;
                self.screen = Screen::off();
            }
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
