//! `badge`: the badge from the command line, over USB.

use badge_core::protocol::{CHUNK, Command, FORMULA_TOO_LONG, PACKET, Stream, VERSION};
use badge_core::storage::{FIRMWARE_HEAD, Object, crc32, is_firmware};
use badge_core::{FRAME_BYTES, HEIGHT, INPUTS, MAX_SOURCE_BYTES, WIDTH};
use serialport::{SerialPort, SerialPortType};
use std::io::{ErrorKind, Read, Write};
use std::process::ExitCode;
use std::time::{Duration, Instant};
use std::{env, fs, thread};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const USAGE: &str = "\
badge status             show firmware version, battery and clock
badge update FILE        install a firmware image
badge try FORMULA        show a pattern without storing it
badge input SECONDS      send the numbers from each line of the standard input
                         to in(0), in(1)... and keep them for SECONDS
badge say TEXT           show a text once, then go on
badge press BUTTON       0 top, 1 top long, 2 side, 3 side long, 4 off
badge screen             print what the badge shows
badge stream FRAMES      send test frames and measure the frame rate";

/// How long to wait while another `badge` uses the port.
const BUSY: Duration = Duration::from_secs(2);

/// The ids in firmware/src/usb.rs.
const USB_IDS: (u16, u16) = (0x0416, 0x5020);

struct Badge {
    port: Box<dyn SerialPort>,
    number: u8,
}

impl Badge {
    fn open() -> Result<Self> {
        let is_badge = |port: &serialport::SerialPortInfo| {
            // macOS lists each port as cu and tty. Opening the tty one waits for a modem.
            !port.port_name.starts_with("/dev/tty.")
                && matches!(&port.port_type, SerialPortType::UsbPort(usb) if (usb.vid, usb.pid) == USB_IDS)
        };
        let info = serialport::available_ports()?.into_iter().find(is_badge).ok_or("no badge on USB")?;
        let port = serialport::new(info.port_name, 115_200).timeout(Duration::from_millis(100));
        let deadline = Instant::now() + BUSY;
        loop {
            match port.clone().open() {
                Ok(port) => return Ok(Self { port, number: 0 }),
                Err(error) if Instant::now() > deadline => {
                    return Err(format!("cannot open the badge, does the web app use it? {error}").into());
                }
                Err(_) => thread::sleep(Duration::from_millis(10)),
            }
        }
    }

    /// Sends a request and returns the status and body of its answer.
    fn send(&mut self, command: Command, body: &[u8]) -> Result<(u8, Vec<u8>)> {
        // The length, the number and the command come before it.
        if body.len() > PACKET - 3 {
            return Err(format!("too long: {} of at most {} bytes", body.len(), PACKET - 3).into());
        }
        self.number = self.number.wrapping_add(1);
        self.port.write_all(&[&[body.len() as u8 + 2, self.number, command as u8], body].concat())?;

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut stream = Stream::new();
        while Instant::now() < deadline {
            let mut piece = [0; 64];
            let len = match self.port.read(&mut piece) {
                Err(error) if error.kind() == ErrorKind::TimedOut => 0,
                result => result?,
            };
            // The time stands still, because the deadline already ends a pause.
            stream.add(0, &piece[..len]);
            while let Some(answer) = stream.next_packet() {
                // Others belong to requests that were given up.
                if answer[1] == self.number {
                    return Ok((answer[2], answer[3..=usize::from(answer[0])].to_vec()));
                }
            }
        }
        Err(format!("the badge does not answer to {command:?}, does it run this firmware?").into())
    }

    /// Like `send`, but a refusal is an error.
    fn request(&mut self, command: Command, body: &[u8]) -> Result<Vec<u8>> {
        match self.send(command, body)? {
            (0, answer) => Ok(answer),
            (status, _) => Err(format!("the badge refused {command:?} with status {status}").into()),
        }
    }

    fn status(&mut self) -> Result<String> {
        let answer = self.request(Command::Hello, &[])?;
        let [VERSION, percent, charging, low, high, clock, version @ ..] = &answer[..] else {
            return Err("this firmware speaks another protocol version".into());
        };
        Ok(format!(
            "firmware {}, battery {percent}% ({:.2} V{}), clock {}",
            String::from_utf8_lossy(version),
            f32::from(u16::from_le_bytes([*low, *high])) / 1000.0,
            if *charging == 1 { ", charging" } else { "" },
            if *clock == 1 { "set" } else { "not set" },
        ))
    }

    fn update(&mut self, image: &[u8]) -> Result<()> {
        let started = Instant::now();
        let begin = [&[Object::Firmware as u8], &(image.len() as u32).to_le_bytes()[..]].concat();
        if self.send(Command::Begin, &begin)?.0 != 0 {
            return Err("the badge refused it: the battery is too low, or the image is too large".into());
        }
        for (i, piece) in image.chunks(CHUNK).enumerate() {
            let offset = i * CHUNK;
            self.request(Command::Write, &[&(offset as u32).to_le_bytes(), piece].concat())?;
            if i % 100 == 0 {
                print!("\r{} %", offset * 100 / image.len());
                std::io::stdout().flush()?;
            }
        }
        self.request(Command::Commit, &crc32(image).to_le_bytes())?;
        println!("\rsent in {:.1} s, installing", started.elapsed().as_secs_f32());
        Ok(())
    }

    fn try_formula(&mut self, formula: &str) -> Result<()> {
        if formula.len() > MAX_SOURCE_BYTES {
            return Err("the formula is too long".into());
        }
        // The badge parses after every piece. Only the answer to the last one counts. An
        // empty formula ends the one that is shown.
        let mut last = (0, Vec::new());
        for offset in (0..formula.len().max(1)).step_by(CHUNK) {
            let piece = &formula.as_bytes()[offset..formula.len().min(offset + CHUNK)];
            last = self.send(Command::Try, &[&[offset as u8], piece].concat())?;
        }
        let at = match last {
            (0, _) => return Ok(()),
            (_, answer) => answer.try_into().map_or(FORMULA_TOO_LONG, u16::from_le_bytes),
        };
        match formula.get(usize::from(at)..) {
            Some("") => Err("the formula is not complete".into()),
            Some(rest) => Err(format!("cannot read the formula from here: {rest}").into()),
            None => Err("the formula is too long".into()),
        }
    }

    fn print_screen(&mut self) -> Result<()> {
        let mut frame = Vec::new();
        while frame.len() < FRAME_BYTES {
            frame.extend(self.request(Command::Screen, &(frame.len() as u16).to_le_bytes())?);
        }
        for y in 0..HEIGHT {
            let level = |x: usize| {
                let pixel = x * HEIGHT + y;
                frame[pixel / 2] >> (pixel % 2 * 4) & 15
            };
            let row = (0..WIDTH).map(|x| [' ', '░', '▒', '▓', '█'][usize::from(level(x).div_ceil(4))]);
            println!("{}", row.collect::<String>());
        }
        Ok(())
    }

    /// Lets bright columns run across the display.
    fn stream(&mut self, frames: usize) -> Result<()> {
        let started = Instant::now();
        for t in 0..frames {
            let bright = |i: usize| (i * 2 / HEIGHT + t).is_multiple_of(HEIGHT);
            let frame: Vec<u8> = (0..FRAME_BYTES).map(|i| if bright(i) { 0xff } else { 0x11 }).collect();
            for (i, part) in frame.chunks(CHUNK).enumerate() {
                self.request(Command::Show, &[&[(i * CHUNK) as u8], part].concat())?;
            }
        }
        println!("{:.0} frames per second", frames as f32 / started.elapsed().as_secs_f32());
        Ok(())
    }
}

/// Opens the port for each line, so that other commands get their turn in between.
fn input(seconds: u8) -> Result<()> {
    for line in std::io::stdin().lines() {
        let mut body = vec![seconds];
        for number in line?.split_whitespace().take(INPUTS) {
            body.extend(((number.parse::<f64>()? * 65_536.0) as i32).to_le_bytes());
        }
        // The next line may get through, after an update for example.
        if let Err(error) = Badge::open().and_then(|mut badge| badge.request(Command::Input, &body)) {
            eprintln!("{error}");
        }
    }
    Ok(())
}

fn wait_for_restart() -> Result<Badge> {
    // Until the restart, the old firmware can still answer.
    thread::sleep(Duration::from_secs(1));
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(mut badge) = Badge::open()
            && badge.status().is_ok()
        {
            return Ok(badge);
        }
        if Instant::now() > deadline {
            return Err("the badge did not come back".into());
        }
        thread::sleep(Duration::from_millis(300));
    }
}

fn main() -> Result<ExitCode> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["status"] => println!("{}", Badge::open()?.status()?),
        ["update", file] => {
            let image = fs::read(file)?;
            let is_whole = image
                .first_chunk::<FIRMWARE_HEAD>()
                .is_some_and(|head| is_firmware(head, image.len() as u32));
            if !is_whole {
                return Err(
                    "not a whole firmware of this badge, or one before 1.5.0: use wchisp for those".into()
                );
            }
            Badge::open()?.update(&image)?;
            println!("{}", wait_for_restart()?.status()?);
        }
        ["try", formula] => Badge::open()?.try_formula(formula)?,
        ["input", seconds] => input(seconds.parse()?)?,
        ["say", text] => {
            Badge::open()?.request(Command::Say, text.as_bytes())?;
        }
        ["press", button] => {
            Badge::open()?.request(Command::Press, &[button.parse()?])?;
        }
        ["screen"] => Badge::open()?.print_screen()?,
        ["stream", frames] => Badge::open()?.stream(frames.parse()?)?,
        _ => {
            eprintln!("{USAGE}");
            return Ok(ExitCode::from(2));
        }
    }
    Ok(ExitCode::SUCCESS)
}
