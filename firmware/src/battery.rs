//! The battery's voltage, and whether it charges.
use crate::chip::{self, PORT_A, Pull, Register};

/// Port A, behind a voltage divider.
const PIN_VOLTAGE: u32 = 1 << 5;
/// Port A, low while charging.
pub const PIN_CHARGING: u32 = 1;

const CHANNEL: u8 = 1;
const SAMPLES: u32 = 16;
const STEPS: u32 = 4096;
const RANGE_MILLIVOLTS: u32 = 2100;
/// In kiloohms, from the battery to the pin and from there to ground.
const DIVIDER_HIGH: u32 = 182;
const DIVIDER_LOW: u32 = 100;

const TOUCH_KEYS: Register<u8> = Register::at(0x4000_1057);
const ADC_CHANNEL: Register<u8> = Register::at(0x4000_1058);
const ADC_CONFIG: Register<u8> = Register::at(0x4000_1059);
const ADC_CONVERT: Register<u8> = Register::at(0x4000_105A);
const ADC_DATA: Register<u16> = Register::at(0x4000_105C);
const POWER_ON: u8 = 0x01;
const BUFFER: u8 = 0x02;
/// None: the ADC gets the voltage as it is.
const GAIN: u8 = 0x20;
const OFFSET_TEST: u8 = 0x08;
const START: u8 = 0x01;
const DATA: u16 = 0x0FFF;

/// Measures once.
pub fn convert() -> u16 {
    ADC_CONVERT.write(START);
    while ADC_CONVERT.has(START) {}
    ADC_DATA.read() & DATA
}

pub struct Battery {
    /// What the ADC measures too little.
    offset: i32,
}

impl Battery {
    pub fn new() -> Self {
        PORT_A.make_inputs(PIN_VOLTAGE, Pull::None);
        PORT_A.make_inputs(PIN_CHARGING, Pull::Up);
        TOUCH_KEYS.clear(1);
        ADC_CONFIG.write(POWER_ON | BUFFER | GAIN);
        ADC_CHANNEL.write(CHANNEL);
        ADC_CONFIG.set(OFFSET_TEST);
        convert();
        let sum: u32 = (0..SAMPLES).map(|_| u32::from(DATA - convert())).sum();
        ADC_CONFIG.clear(OFFSET_TEST);
        Self { offset: (STEPS / 2) as i32 - ((sum + SAMPLES / 2) / SAMPLES) as i32 }
    }

    /// The ADC only gets power while it is needed. `noise` gets each sample.
    pub fn millivolts(&self, mut noise: impl FnMut(u32)) -> u16 {
        ADC_CONFIG.set(POWER_ON);
        // Until it has settled.
        chip::wait_micros(100);
        let sum: i32 = (0..SAMPLES)
            .map(|_| {
                let sample = convert();
                noise(sample.into());
                i32::from(sample) + self.offset
            })
            .sum();
        ADC_CONFIG.clear(POWER_ON);
        let at_pin = u64::from(sum.max(0).cast_unsigned()) * u64::from(RANGE_MILLIVOLTS);
        (at_pin * u64::from(DIVIDER_HIGH + DIVIDER_LOW) / u64::from(DIVIDER_LOW * STEPS * SAMPLES)) as u16
    }
}

pub fn is_charging() -> bool {
    !PORT_A.is_high(PIN_CHARGING)
}
