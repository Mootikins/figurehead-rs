//! Minimal hand-rolled civil date math for gantt scheduling
//!
//! Times are represented as whole minutes since the Unix epoch
//! (1970-01-01 00:00). Day arithmetic uses Howard Hinnant's
//! `days_from_civil` / `civil_from_days` algorithms, so no external
//! date crate is required.

/// Minutes in one day
pub const MINUTES_PER_DAY: i64 = 24 * 60;

/// Days since 1970-01-01 for a civil date (proleptic Gregorian)
pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400; // [0, 399]
    let mp = i64::from(if month > 2 { month - 3 } else { month + 9 });
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Civil date (year, month, day) for days since 1970-01-01
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// ISO weekday (Monday = 1 ... Sunday = 7) for days since epoch
pub fn iso_weekday(days: i64) -> u32 {
    // 1970-01-01 was a Thursday (ISO 4)
    ((days + 3).rem_euclid(7) + 1) as u32
}

/// Number of days in a month
fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Add `n` calendar months to a day count, clamping the day-of-month
pub fn add_months(days: i64, n: i64) -> i64 {
    let (y, m, d) = civil_from_days(days);
    let total = y * 12 + i64::from(m) - 1 + n;
    let ny = total.div_euclid(12);
    let nm = (total.rem_euclid(12) + 1) as u32;
    let nd = d.min(days_in_month(ny, nm));
    days_from_civil(ny, nm, nd)
}

/// Format a day count as `YYYY-MM-DD`
pub fn format_iso(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Format a day count as `MM-DD`
pub fn format_month_day(days: i64) -> String {
    let (_, m, d) = civil_from_days(days);
    format!("{m:02}-{d:02}")
}

/// A dayjs-style date format token
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    Year4,
    Year2,
    Month2,
    Month1,
    Day2,
    Day1,
    Hour2,
    Hour1,
    Minute2,
    Minute1,
    Second2,
    Second1,
    UnixMillis,
    UnixSeconds,
    Literal(char),
}

/// A compiled dayjs-style date format (subset of tokens)
///
/// Supports `YYYY`, `YY`, `MM`, `M`, `DD`, `D`, `HH`, `H`, `hh`, `h`,
/// `mm`, `m`, `ss`, `s`, `x` (unix ms), `X` (unix seconds) plus literal
/// separators — enough for the formats seen in real gantt documents
/// (`YYYY-MM-DD`, `DD-MM-YYYY`, `YYYY-MM-DD HH:mm`, `HH:mm`, ...).
#[derive(Debug, Clone)]
pub struct DateFormat {
    tokens: Vec<Token>,
}

impl DateFormat {
    /// Compile a format string into tokens
    pub fn compile(fmt: &str) -> Self {
        let chars: Vec<char> = fmt.trim().chars().collect();
        let mut tokens = Vec::new();
        let mut i = 0;
        while i < chars.len() {
            let rest = &chars[i..];
            let (tok, len) = match rest {
                ['Y', 'Y', 'Y', 'Y', ..] => (Token::Year4, 4),
                ['Y', 'Y', ..] => (Token::Year2, 2),
                ['M', 'M', ..] => (Token::Month2, 2),
                ['M', ..] => (Token::Month1, 1),
                ['D', 'D', ..] => (Token::Day2, 2),
                ['D', ..] => (Token::Day1, 1),
                ['H', 'H', ..] | ['h', 'h', ..] => (Token::Hour2, 2),
                ['H', ..] | ['h', ..] => (Token::Hour1, 1),
                ['m', 'm', ..] => (Token::Minute2, 2),
                ['m', ..] => (Token::Minute1, 1),
                ['s', 's', ..] => (Token::Second2, 2),
                ['s', ..] => (Token::Second1, 1),
                ['x', ..] => (Token::UnixMillis, 1),
                ['X', ..] => (Token::UnixSeconds, 1),
                [c, ..] => (Token::Literal(*c), 1),
                [] => break,
            };
            tokens.push(tok);
            i += len;
        }
        Self { tokens }
    }

    /// Parse an input string against this format into minutes since epoch
    ///
    /// Returns `None` when the input does not match the format.
    pub fn parse(&self, input: &str) -> Option<i64> {
        let chars: Vec<char> = input.trim().chars().collect();
        let mut pos = 0;
        let mut year: i64 = 1970;
        let mut month: u32 = 1;
        let mut day: u32 = 1;
        let mut hour: i64 = 0;
        let mut minute: i64 = 0;

        let read_number = |pos: &mut usize, min_len: usize, max_len: usize| -> Option<i64> {
            let start = *pos;
            let mut end = start;
            while end < chars.len() && end - start < max_len && chars[end].is_ascii_digit() {
                end += 1;
            }
            if end - start < min_len {
                return None;
            }
            let value: i64 = chars[start..end].iter().collect::<String>().parse().ok()?;
            *pos = end;
            Some(value)
        };

        for tok in &self.tokens {
            match tok {
                Token::Year4 => year = read_number(&mut pos, 4, 4)?,
                Token::Year2 => year = 2000 + read_number(&mut pos, 2, 2)?,
                Token::Month2 => month = read_number(&mut pos, 2, 2)? as u32,
                Token::Month1 => month = read_number(&mut pos, 1, 2)? as u32,
                Token::Day2 => day = read_number(&mut pos, 2, 2)? as u32,
                Token::Day1 => day = read_number(&mut pos, 1, 2)? as u32,
                Token::Hour2 => hour = read_number(&mut pos, 2, 2)?,
                Token::Hour1 => hour = read_number(&mut pos, 1, 2)?,
                Token::Minute2 => minute = read_number(&mut pos, 2, 2)?,
                Token::Minute1 => minute = read_number(&mut pos, 1, 2)?,
                Token::Second2 => {
                    read_number(&mut pos, 2, 2)?;
                }
                Token::Second1 => {
                    read_number(&mut pos, 1, 2)?;
                }
                Token::UnixMillis => {
                    let ms = read_number(&mut pos, 1, 17)?;
                    if pos != chars.len() {
                        return None;
                    }
                    return Some(ms / 60_000);
                }
                Token::UnixSeconds => {
                    let secs = read_number(&mut pos, 1, 14)?;
                    if pos != chars.len() {
                        return None;
                    }
                    return Some(secs / 60);
                }
                Token::Literal(c) => {
                    if pos < chars.len() && chars[pos] == *c {
                        pos += 1;
                    } else {
                        return None;
                    }
                }
            }
        }
        if pos != chars.len() {
            return None;
        }
        if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
            return None;
        }
        if !(0..24).contains(&hour) || !(0..60).contains(&minute) {
            return None;
        }
        Some(days_from_civil(year, month, day) * MINUTES_PER_DAY + hour * 60 + minute)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_roundtrip() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        for days in [-1000, -1, 0, 1, 365, 16_000, 20_000] {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
    }

    #[test]
    fn known_dates() {
        assert_eq!(days_from_civil(2014, 1, 1), 16_071);
        assert_eq!(format_iso(16_071), "2014-01-01");
        assert_eq!(format_month_day(16_071), "01-01");
    }

    #[test]
    fn weekday_epoch_is_thursday() {
        assert_eq!(iso_weekday(0), 4); // 1970-01-01 = Thursday
        assert_eq!(iso_weekday(days_from_civil(2014, 1, 6)), 1); // Monday
        assert_eq!(iso_weekday(days_from_civil(2014, 1, 12)), 7); // Sunday
    }

    #[test]
    fn month_addition_clamps() {
        let jan31 = days_from_civil(2014, 1, 31);
        assert_eq!(civil_from_days(add_months(jan31, 1)), (2014, 2, 28));
        assert_eq!(civil_from_days(add_months(jan31, 13)), (2015, 2, 28));
        let leap = days_from_civil(2016, 1, 31);
        assert_eq!(civil_from_days(add_months(leap, 1)), (2016, 2, 29));
    }

    #[test]
    fn iso_format_parses() {
        let fmt = DateFormat::compile("YYYY-MM-DD");
        assert_eq!(
            fmt.parse("2014-01-06"),
            Some(days_from_civil(2014, 1, 6) * MINUTES_PER_DAY)
        );
        assert_eq!(fmt.parse("06-01-2014"), None);
        assert_eq!(fmt.parse("2014-13-01"), None);
        assert_eq!(fmt.parse("2014-02-30"), None);
        assert_eq!(fmt.parse("2014-01-06 extra"), None);
    }

    #[test]
    fn dd_mm_yyyy_format_parses() {
        let fmt = DateFormat::compile("DD-MM-YYYY");
        assert_eq!(
            fmt.parse("06-01-2014"),
            Some(days_from_civil(2014, 1, 6) * MINUTES_PER_DAY)
        );
        assert_eq!(fmt.parse("2014-01-06"), None);
    }

    #[test]
    fn datetime_format_parses() {
        let fmt = DateFormat::compile("YYYY-MM-DD HH:mm");
        assert_eq!(
            fmt.parse("2014-01-06 09:30"),
            Some(days_from_civil(2014, 1, 6) * MINUTES_PER_DAY + 9 * 60 + 30)
        );
    }

    #[test]
    fn hour_only_format_parses() {
        let fmt = DateFormat::compile("HH:mm");
        assert_eq!(fmt.parse("14:00"), Some(14 * 60));
    }

    #[test]
    fn unix_formats_parse() {
        let fmt = DateFormat::compile("x");
        assert_eq!(fmt.parse("86400000"), Some(MINUTES_PER_DAY));
        let fmt = DateFormat::compile("X");
        assert_eq!(fmt.parse("86400"), Some(MINUTES_PER_DAY));
    }
}
