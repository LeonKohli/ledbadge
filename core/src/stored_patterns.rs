//! The patterns in the flash, one formula per line.

use crate::pattern::{self, Error, MAX_SOURCE_BYTES, Pattern};
use crate::platform::Platform;
use crate::storage::Object;

const MAX_LINES: usize = 99;

/// The number of the next app, or of the next pattern that is none, after number
/// `after`. The first line is number 1.
pub fn next(platform: &dyn Platform, after: u8, is_app: bool) -> Option<u8> {
    let mut numbered = (1..).zip(lines(platform).take(MAX_LINES)).skip(usize::from(after));
    let (number, _) = numbered.find(|(_, line)| pattern::is_app(line.text().unwrap_or("")) == is_app)?;
    Some(number)
}

/// Reads the pattern in line `index`. Fails if there is no valid one.
pub fn load(platform: &dyn Platform, index: u8, pattern: &mut Pattern) -> Result<(), Error> {
    let line = lines(platform).nth(usize::from(index));
    pattern.parse(line.as_ref().and_then(Line::text).unwrap_or(""))
}

/// Whether the pattern in line `index` is made of the name.
// Not inlined: its line would take up stack while its caller reads the next one.
#[inline(never)]
pub fn uses_name(platform: &dyn Platform, index: u8) -> bool {
    let line = lines(platform).nth(usize::from(index));
    line.as_ref().and_then(Line::text).is_some_and(pattern::uses_name)
}

struct Line {
    bytes: [u8; MAX_SOURCE_BYTES],
    /// More than fits if the line is too long.
    len: usize,
}

impl Line {
    fn text(&self) -> Option<&str> {
        core::str::from_utf8(self.bytes.get(..self.len)?).ok()
    }
}

fn lines(platform: &dyn Platform) -> impl Iterator<Item = Line> {
    // Every read looks for the object again, which would be slow for single bytes.
    const PIECE: usize = 64;
    let len = Object::Patterns.len(platform);
    let mut stored = (0..len).step_by(PIECE).flat_map(move |at| {
        let mut piece = [0; PIECE];
        let count = PIECE.min((len - at) as usize);
        Object::Patterns.read(platform, at, &mut piece[..count]);
        piece.into_iter().take(count)
    });
    let mut has_more = len > 0;
    core::iter::from_fn(move || {
        if !has_more {
            return None;
        }
        has_more = false;
        let mut line = Line { bytes: [0; MAX_SOURCE_BYTES], len: 0 };
        for byte in stored.by_ref() {
            if byte == b'\n' {
                has_more = true;
                break;
            }
            if let Some(place) = line.bytes.get_mut(line.len) {
                *place = byte;
            }
            line.len += 1;
        }
        Some(line)
    })
}

/// Calls `show` with the title of the formula in line `index`, if there is such a line.
pub fn with_title(platform: &dyn Platform, index: u8, show: impl FnOnce(&str)) {
    if let Some(line) = lines(platform).nth(usize::from(index))
        && let Some(text) = line.text()
    {
        show(pattern::title(text).0.unwrap_or("Pattern"));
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
