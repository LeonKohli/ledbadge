//! The patterns in the flash, one formula per line.

use crate::pattern::{self, MAX_SOURCE_BYTES, Pattern};
use crate::platform::Platform;
use crate::storage::Object;

const MAX_LINES: usize = 99;

pub fn count(platform: &dyn Platform) -> u8 {
    let breaks = stored_bytes(platform).filter(|&byte| byte == b'\n').count();
    (breaks + 1).min(MAX_LINES) as u8
}

/// Reads the pattern in line `index`. It is empty if there is no valid one.
pub fn load(platform: &dyn Platform, index: u8, pattern: &mut Pattern) {
    let line = Line::read(platform, index);
    let _ = pattern.parse(line.as_ref().and_then(Line::text).unwrap_or(""));
}

struct Line {
    bytes: [u8; MAX_SOURCE_BYTES],
    len: usize,
}

impl Line {
    fn read(platform: &dyn Platform, index: u8) -> Option<Self> {
        let index = usize::from(index);
        let mut stored = stored_bytes(platform);
        if index > 0 {
            stored.by_ref().filter(|&byte| byte == b'\n').nth(index - 1)?;
        }
        let mut line = Self { bytes: [0; MAX_SOURCE_BYTES], len: 0 };
        for byte in stored.take_while(|&byte| byte != b'\n') {
            *line.bytes.get_mut(line.len)? = byte;
            line.len += 1;
        }
        Some(line)
    }

    fn text(&self) -> Option<&str> {
        core::str::from_utf8(self.bytes.get(..self.len)?).ok()
    }
}

fn stored_bytes(platform: &dyn Platform) -> impl Iterator<Item = u8> {
    (0..Object::Patterns.len(platform)).map(|at| {
        let mut byte = [0];
        Object::Patterns.read(platform, at, &mut byte);
        byte[0]
    })
}

/// Calls `show` with the title of the formula in line `index`, if it has one.
pub fn with_title(platform: &dyn Platform, index: u8, show: impl FnOnce(&str)) {
    if let Some(line) = Line::read(platform, index)
        && let Some(title) = line.text().and_then(|text| pattern::title(text).0)
    {
        show(title);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_patterns_are_valid() {
        for line in include_str!("patterns.txt").lines() {
            assert!(line.len() <= MAX_SOURCE_BYTES);
            assert_eq!(Pattern::new().parse(line), Ok(()), "{line}");
        }
    }
}
