use std::cmp::Ordering;

const DATE_TIME_LENGTH: usize = 19;
const SEPARATORS: [(usize, u8); 5] = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
const MILLISECOND_FRACTION_INDEX: usize = 2;
const MIN_MONTH: u32 = 1;
const MAX_MONTH: u32 = 12;
const MIN_DAY: u32 = 1;
const MAX_DAY: u32 = 31;
const MIN_HOUR: u32 = 0;
const MAX_HOUR: u32 = 23;
const MIN_MINUTE: u32 = 0;
const MAX_MINUTE: u32 = 59;
const MIN_SECOND: u32 = 0;
const MAX_SECOND: u32 = 60;
const LAST_SECOND_OF_MINUTE: u32 = 59;
const LAST_MINUTE_OF_HOUR: u32 = 59;
const LAST_HOUR_OF_DAY: u32 = 23;
const LAST_MONTH_OF_YEAR: u32 = 12;
const LAST_DAY_OF_DECEMBER: u32 = 31;
const MIN_FRACTION_SCALE: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TimestampFields<'a> {
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    fraction: &'a str,
}

/// Check one RFC 3339 UTC timestamp with a trailing `Z`.
pub(crate) fn is_valid_timestamp(text: &str) -> bool {
    parse_timestamp(text).is_some()
}

/// Compare two valid timestamps as instants.
pub(crate) fn compare_timestamps(left: &str, right: &str) -> Option<Ordering> {
    let left = parse_timestamp(left)?;
    let right = parse_timestamp(right)?;
    let left_date = (
        left.year,
        left.month,
        left.day,
        left.hour,
        left.minute,
        left.second,
    );
    let right_date = (
        right.year,
        right.month,
        right.day,
        right.hour,
        right.minute,
        right.second,
    );
    match left_date.cmp(&right_date) {
        Ordering::Equal => Some(compare_fractions(left.fraction, right.fraction)),
        order => Some(order),
    }
}

/// Return the timestamp one millisecond before the given valid timestamp.
pub(crate) fn one_millisecond_before(text: &str) -> Option<String> {
    let fields = parse_timestamp(text)?;
    let (fraction, borrow) = subtract_one_millisecond(fields.fraction);
    let date = if borrow {
        previous_second(fields)?
    } else {
        (
            fields.year,
            fields.month,
            fields.day,
            fields.hour,
            fields.minute,
            fields.second,
        )
    };
    Some(format_timestamp(date, &fraction))
}

fn parse_timestamp(text: &str) -> Option<TimestampFields<'_>> {
    let bytes = text.as_bytes();
    if bytes.len() < DATE_TIME_LENGTH || !layout_is_valid(bytes) {
        return None;
    }
    let date_time = text.get(..DATE_TIME_LENGTH)?;
    let suffix = bytes.get(DATE_TIME_LENGTH..)?;
    let fraction = parse_fraction(text, suffix)?;
    let parts: Vec<&str> = date_time.split(['-', 'T', ':']).collect();
    let [year, month, day, hour, minute, second] = parts.as_slice() else {
        return None;
    };
    let year = year.parse::<u32>().ok()?;
    let month = month.parse::<u32>().ok()?;
    let day = day.parse::<u32>().ok()?;
    let hour = hour.parse::<u32>().ok()?;
    let minute = minute.parse::<u32>().ok()?;
    let second = second.parse::<u32>().ok()?;
    let fields_ok = (MIN_MONTH..=MAX_MONTH).contains(&month)
        && (MIN_DAY..=MAX_DAY).contains(&day)
        && (MIN_HOUR..=MAX_HOUR).contains(&hour)
        && (MIN_MINUTE..=MAX_MINUTE).contains(&minute)
        && (MIN_SECOND..=MAX_SECOND).contains(&second);
    if !fields_ok {
        return None;
    }
    Some(TimestampFields {
        year,
        month,
        day,
        hour,
        minute,
        second,
        fraction,
    })
}

fn layout_is_valid(bytes: &[u8]) -> bool {
    let separators_match = SEPARATORS
        .iter()
        .all(|(index, separator)| bytes.get(*index) == Some(separator));
    if !separators_match {
        return false;
    }
    bytes
        .iter()
        .take(DATE_TIME_LENGTH)
        .enumerate()
        .all(|(index, byte)| {
            SEPARATORS.iter().any(|(sep_index, _)| *sep_index == index) || byte.is_ascii_digit()
        })
}

fn parse_fraction<'a>(text: &'a str, suffix: &[u8]) -> Option<&'a str> {
    if suffix == b"Z" {
        return Some("");
    }
    let fraction = suffix.strip_prefix(b".")?;
    let digits = fraction.strip_suffix(b"Z")?;
    if digits.is_empty() || !digits.iter().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let start = DATE_TIME_LENGTH.checked_add(1)?;
    let end = text.len().checked_sub(1)?;
    text.get(start..end)
}

fn compare_fractions(left: &str, right: &str) -> Ordering {
    let left = left.trim_end_matches('0');
    let right = right.trim_end_matches('0');
    let scale = left.len().max(right.len());
    let left_bytes = left.as_bytes();
    let right_bytes = right.as_bytes();
    for index in 0..scale {
        let left_digit = left_bytes.get(index).copied().unwrap_or(b'0');
        let right_digit = right_bytes.get(index).copied().unwrap_or(b'0');
        match left_digit.cmp(&right_digit) {
            Ordering::Equal => {}
            order => return order,
        }
    }
    Ordering::Equal
}

fn subtract_one_millisecond(fraction: &str) -> (String, bool) {
    let scale = fraction.len().max(MIN_FRACTION_SCALE);
    let mut digits: Vec<u8> = Vec::with_capacity(scale);
    digits.extend(fraction.bytes().take(scale));
    while digits.len() < scale {
        digits.push(b'0');
    }
    let mut borrow = 0_u8;
    for (index, digit) in digits.iter_mut().enumerate().rev() {
        let subtract: u8 = if index == MILLISECOND_FRACTION_INDEX {
            1
        } else {
            0
        };
        let total = subtract.saturating_add(borrow);
        let value = digit.saturating_sub(b'0');
        if value >= total {
            *digit = b'0'.saturating_add(value.saturating_sub(total));
            borrow = 0;
        } else {
            *digit = b'0'.saturating_add(value.saturating_add(10).saturating_sub(total));
            borrow = 1;
        }
    }
    let mut text = String::with_capacity(digits.len());
    for digit in digits {
        text.push(char::from(digit));
    }
    while text.ends_with('0') {
        text.pop();
    }
    (text, borrow == 1)
}

fn previous_second(fields: TimestampFields<'_>) -> Option<(u32, u32, u32, u32, u32, u32)> {
    if fields.second > MIN_SECOND {
        return Some((
            fields.year,
            fields.month,
            fields.day,
            fields.hour,
            fields.minute,
            fields.second.saturating_sub(1),
        ));
    }
    let second = LAST_SECOND_OF_MINUTE;
    if fields.minute > MIN_MINUTE {
        return Some((
            fields.year,
            fields.month,
            fields.day,
            fields.hour,
            fields.minute.saturating_sub(1),
            second,
        ));
    }
    let minute = LAST_MINUTE_OF_HOUR;
    if fields.hour > MIN_HOUR {
        return Some((
            fields.year,
            fields.month,
            fields.day,
            fields.hour.saturating_sub(1),
            minute,
            second,
        ));
    }
    let hour = LAST_HOUR_OF_DAY;
    let (year, month, day) = previous_day(fields.year, fields.month, fields.day)?;
    Some((year, month, day, hour, minute, second))
}

fn previous_day(year: u32, month: u32, day: u32) -> Option<(u32, u32, u32)> {
    if day > MIN_DAY {
        return Some((year, month, day.saturating_sub(1)));
    }
    if month > MIN_MONTH {
        let previous_month = month.saturating_sub(1);
        let day_before = days_in_month(year, previous_month)?;
        return Some((year, previous_month, day_before));
    }
    let previous_year = year.checked_sub(1)?;
    Some((previous_year, LAST_MONTH_OF_YEAR, LAST_DAY_OF_DECEMBER))
}

fn days_in_month(year: u32, month: u32) -> Option<u32> {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Some(31),
        4 | 6 | 9 | 11 => Some(30),
        2 => Some(if is_leap_year(year) { 29 } else { 28 }),
        _ => None,
    }
}

fn is_leap_year(year: u32) -> bool {
    year.checked_rem(4) == Some(0)
        && (year.checked_rem(100) != Some(0) || year.checked_rem(400) == Some(0))
}

fn format_timestamp(date: (u32, u32, u32, u32, u32, u32), fraction: &str) -> String {
    let (year, month, day, hour, minute, second) = date;
    if fraction.is_empty() {
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
    } else {
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{fraction}Z")
    }
}
