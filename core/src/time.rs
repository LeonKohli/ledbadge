/// Local time in milliseconds since the start of 2020, where the chip's calendar
/// begins too.
#[derive(Clone, Copy)]
pub struct Time(pub u64);

impl Time {
    pub fn seconds_of_day(self) -> u32 {
        (self.0 / 1000 % 86_400) as u32
    }

    /// Day and month, both from 1.
    pub fn date(self) -> (u32, u32) {
        let mut days = (self.0 / 86_400_000) as u32;
        let mut year = 2020;
        loop {
            // The next exception is the year 2100, and the clock ends in 2064.
            let leap = year % 4 == 0;
            let length = 365 + u32::from(leap);
            if days >= length {
                days -= length;
                year += 1;
                continue;
            }
            let february = 28 + u32::from(leap);
            for (month, length) in
                [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31].into_iter().enumerate()
            {
                if days < length {
                    return (days + 1, month as u32 + 1);
                }
                days -= length;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_calendar() {
        let day = 86_400_000;
        assert_eq!(Time(0).date(), (1, 1));
        assert_eq!(Time(59 * day).date(), (29, 2));
        assert_eq!(Time(366 * day).date(), (1, 1));
        assert_eq!(Time(2552 * day).date(), (27, 12));
    }
}
