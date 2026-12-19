//! Time: [`RationalTime`], [`TimeRange`] and [`TimeTransform`], with the arithmetic, comparisons
//! and timecode conversions of OpenTimelineIO's `opentime`, ported function by function so that
//! the same inputs give the same numbers.
//!
//! A time is a value counted at a rate (frames at 24 per second: `RationalTime::new(48.0, 24.0)`
//! is two seconds). Both are `f64`, as in the files OTIO writes.

use std::cmp::Ordering;
use std::ops::{Add, AddAssign, Neg, Sub, SubAssign};

use crate::error::{Error, ErrorKind, Result};

/// The tolerance, in seconds, of the range comparisons: half a sample at 192 kHz.
pub const DEFAULT_EPSILON_S: f64 = 1.0 / (2.0 * 192000.0);

const SMPTE_RATES: [f64; 10] = [
    24000.0 / 1001.0,
    24.0,
    25.0,
    30000.0 / 1001.0,
    30.0,
    48000.0 / 1001.0,
    48.0,
    50.0,
    60000.0 / 1001.0,
    60.0,
];

const DROP_FRAME_RATES: [f64; 2] = [30000.0 / 1001.0, 60000.0 / 1001.0];

/// Whether a timecode drops frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DropFrame {
    /// Drop frames at 29.97 and 59.94.
    #[default]
    InferFromRate,
    ForceNo,
    ForceYes,
}

/// A point in time, or a duration: `value` units at `rate` units a second.
#[derive(Clone, Copy, Debug)]
pub struct RationalTime {
    value: f64,
    rate: f64,
}

impl Default for RationalTime {
    fn default() -> Self {
        RationalTime { value: 0.0, rate: 1.0 }
    }
}

impl RationalTime {
    pub const fn new(value: f64, rate: f64) -> Self {
        RationalTime { value, rate }
    }

    pub const fn value(&self) -> f64 {
        self.value
    }

    pub const fn rate(&self) -> f64 {
        self.rate
    }

    pub fn is_invalid_time(&self) -> bool {
        self.rate.is_nan() || self.value.is_nan() || self.rate <= 0.0
    }

    pub fn is_valid_time(&self) -> bool {
        !self.is_invalid_time()
    }

    pub fn value_rescaled_to(&self, new_rate: f64) -> f64 {
        if new_rate == self.rate {
            self.value
        } else if self.rate > 0.0 {
            (self.value * new_rate) / self.rate
        } else {
            0.0
        }
    }

    pub fn rescaled_to(&self, new_rate: f64) -> RationalTime {
        RationalTime::new(self.value_rescaled_to(new_rate), new_rate)
    }

    pub fn almost_equal(&self, other: RationalTime, delta: f64) -> bool {
        (self.value_rescaled_to(other.rate) - other.value).abs() <= delta
    }

    /// The same value at the same rate (`==` compares the instant, across rates).
    pub fn strictly_equal(&self, other: RationalTime) -> bool {
        self.value == other.value && self.rate == other.rate
    }

    pub fn floor(&self) -> RationalTime {
        RationalTime::new(self.value.floor(), self.rate)
    }

    pub fn ceil(&self) -> RationalTime {
        RationalTime::new(self.value.ceil(), self.rate)
    }

    pub fn round(&self) -> RationalTime {
        RationalTime::new(self.value.round(), self.rate)
    }

    pub fn duration_from_start_end_time(start: RationalTime, end_exclusive: RationalTime) -> RationalTime {
        if start.rate == end_exclusive.rate {
            RationalTime::new(end_exclusive.value - start.value, start.rate)
        } else {
            RationalTime::new(end_exclusive.value_rescaled_to(start.rate) - start.value, start.rate)
        }
    }

    pub fn duration_from_start_end_time_inclusive(start: RationalTime, end_inclusive: RationalTime) -> RationalTime {
        if start.rate == end_inclusive.rate {
            RationalTime::new(end_inclusive.value - start.value + 1.0, start.rate)
        } else {
            RationalTime::new(end_inclusive.value_rescaled_to(start.rate) - start.value + 1.0, start.rate)
        }
    }

    /// One of the SMPTE rates: 23.976, 24, 25, 29.97, 30, 47.952, 48, 50, 59.94, 60 (the
    /// 1001 rates exactly, as `24000.0 / 1001.0`).
    pub fn is_smpte_timecode_rate(rate: f64) -> bool {
        SMPTE_RATES.contains(&rate)
    }

    /// The SMPTE rate nearest `rate`.
    pub fn nearest_smpte_timecode_rate(rate: f64) -> f64 {
        let mut nearest = 0.0;
        let mut min_diff = f64::MAX;
        for r in SMPTE_RATES {
            if r == rate {
                return rate;
            }
            let diff = (rate - r).abs();
            if diff >= min_diff {
                continue;
            }
            min_diff = diff;
            nearest = r;
        }
        nearest
    }

    /// Whole frames: the value truncated toward zero, as OTIO's `int(value)`.
    pub fn from_frames(frame: f64, rate: f64) -> RationalTime {
        RationalTime::new(frame.trunc(), rate)
    }

    pub fn from_seconds(seconds: f64, rate: f64) -> RationalTime {
        RationalTime::new(seconds, 1.0).rescaled_to(rate)
    }

    /// The frame `HH:MM:SS:FF` (or `HH:MM:SS;FF`, drop frame) labels at a SMPTE `rate`.
    pub fn from_timecode(timecode: &str, rate: f64) -> Result<RationalTime> {
        if !Self::is_smpte_timecode_rate(rate) {
            return Err(Error::new(ErrorKind::InvalidTimecodeRate, format!("{rate} is not a SMPTE timecode rate")));
        }
        let mut drop = DROP_FRAME_RATES.contains(&rate);
        if timecode.contains(';') {
            if !drop {
                return Err(Error::new(
                    ErrorKind::InvalidRateForDropFrameTimecode,
                    format!(
                        "Timecode '{timecode}' indicates drop frame rate due to the ';' frame divider. Passed in rate {rate} is not a valid drop frame rate."
                    ),
                ));
            }
        } else {
            drop = false;
        }
        let bad = || {
            Error::new(
                ErrorKind::InvalidTimecodeString,
                format!("Input timecode '{timecode}' is an invalid timecode"),
            )
        };
        let bytes = timecode.as_bytes();
        let mut fields = [0i64; 4];
        for (i, f) in fields.iter_mut().enumerate() {
            let a = (i * 3).min(bytes.len());
            let b = (a + 2).min(bytes.len());
            *f = stoi(&timecode[a..b]).ok_or_else(bad)?;
        }
        let [hours, minutes, seconds, frames] = fields;
        let nominal_fps = rate.ceil() as i64;
        if frames >= nominal_fps {
            return Err(Error::new(
                ErrorKind::TimecodeRateMismatch,
                format!("Frame rate mismatch.  Timecode '{timecode}' has frames beyond {}", nominal_fps - 1),
            ));
        }
        let mut dropframes = 0;
        if drop {
            if rate == 29.97 || rate == 30000.0 / 1001.0 {
                dropframes = 2;
            } else if rate == 59.94 || rate == 60000.0 / 1001.0 {
                dropframes = 4;
            }
        }
        let total_minutes = hours * 60 + minutes;
        let value = ((total_minutes * 60) + seconds) * nominal_fps + frames - dropframes * (total_minutes - total_minutes / 10);
        Ok(RationalTime::new(value as f64, rate))
    }

    /// A time from `HH:MM:SS.sss`, `MM:SS.sss` or `SS.sss`, at `rate`. Each field digits with an
    /// optional fraction; minutes and seconds under 60; no sign.
    pub fn from_time_string(time_string: &str, rate: f64) -> Result<RationalTime> {
        if !Self::is_smpte_timecode_rate(rate) {
            return Err(Error::new(
                ErrorKind::InvalidTimecodeRate,
                format!("Error: '{time_string}' - invalid timecode rate"),
            ));
        }
        let bad = || Error::new(ErrorKind::InvalidTimeString, format!("Error: '{time_string}' - invalid time string"));
        let parts: Vec<&str> = time_string.split(':').collect();
        if parts.len() > 3 {
            return Err(bad());
        }
        let power = [1.0, 60.0, 3600.0];
        let mut accumulator = 0.0;
        for (radix, part) in parts.iter().rev().enumerate() {
            let first = radix + 1 == parts.len();
            let v = parse_time_field(part).ok_or_else(bad)?;
            if !first && v >= 60.0 {
                return Err(bad());
            }
            accumulator += v * power[radix];
        }
        Ok(RationalTime::from_seconds(accumulator, 1.0).rescaled_to(rate))
    }

    /// The value as whole frames, truncated toward zero.
    pub fn to_frames(&self) -> i64 {
        self.value as i64
    }

    pub fn to_frames_at(&self, rate: f64) -> i64 {
        self.value_rescaled_to(rate) as i64
    }

    pub fn to_seconds(&self) -> f64 {
        self.value_rescaled_to(1.0)
    }

    /// `HH:MM:SS:FF` at `rate` (the nearest SMPTE rate within 0.1), `;` before the frames when it
    /// drops frames. Refused for a negative time and a rate far from any SMPTE rate.
    pub fn to_timecode(&self, rate: f64, drop_frame: DropFrame) -> Result<String> {
        let frames_in_target_rate = self.value_rescaled_to(rate);
        if frames_in_target_rate < 0.0 {
            return Err(Error::new(ErrorKind::NegativeValue, "a negative time has no timecode"));
        }
        let nearest = Self::nearest_smpte_timecode_rate(rate);
        if (nearest - rate).abs() > 0.1 {
            return Err(Error::new(
                ErrorKind::InvalidTimecodeRate,
                format!("{rate} is not near a SMPTE timecode rate"),
            ));
        }
        let mut rate = nearest;
        let mut drop = DROP_FRAME_RATES.contains(&rate);
        if drop_frame == DropFrame::ForceYes && !drop {
            return Err(Error::new(
                ErrorKind::InvalidRateForDropFrameTimecode,
                format!("{rate} does not drop frames"),
            ));
        }
        match drop_frame {
            DropFrame::ForceYes => drop = true,
            DropFrame::ForceNo => drop = false,
            DropFrame::InferFromRate => {}
        }
        let mut dropframes = 0.0;
        let mut div = ':';
        if !drop {
            if rate.round() == 24.0 {
                rate = 24.0;
            }
        } else {
            if rate == 30000.0 / 1001.0 {
                dropframes = 2.0;
            } else if rate == 60000.0 / 1001.0 {
                dropframes = 4.0;
            }
            div = ';';
        }
        let frames_per_hour = (rate * 60.0 * 60.0).round() as i64;
        let frames_per_24_hours = (frames_per_hour * 24) as f64;
        let frames_per_10_minutes = (rate * 60.0 * 10.0).round() as i64 as f64;
        let frames_per_minute = ((rate.round() * 60.0) - dropframes) as i64 as f64;
        let mut value = frames_in_target_rate % frames_per_24_hours;
        if drop {
            let ten_minute_chunks = (value / frames_per_10_minutes).floor() as i64 as f64;
            let frames_over_ten_minutes = (value % frames_per_10_minutes) as i64 as f64;
            if frames_over_ten_minutes > dropframes {
                value += (dropframes * 9.0 * ten_minute_chunks) + dropframes * ((frames_over_ten_minutes - dropframes) / frames_per_minute).floor();
            } else {
                value += dropframes * 9.0 * ten_minute_chunks;
            }
        }
        let nominal_fps = rate.ceil() as i64 as f64;
        let frames = (value % nominal_fps) as i64;
        let seconds_total = (value / nominal_fps).floor() as i64;
        let seconds = seconds_total % 60;
        let minutes = (seconds_total / 60) % 60;
        let hours = (seconds_total / 60) / 60;
        Ok(format!("{hours:02}:{minutes:02}:{seconds:02}{div}{frames:02}"))
    }

    /// The timecode at the time's own rate.
    pub fn to_timecode_at_own_rate(&self) -> Result<String> {
        self.to_timecode(self.rate, DropFrame::InferFromRate)
    }

    /// `HH:MM:SS.ssssss`, negative with a leading `-`.
    pub fn to_time_string(&self) -> String {
        let mut total = self.to_seconds();
        let negative = total.is_sign_negative();
        if negative {
            total = total.abs();
        }
        let hour_units = total % (3600.0 * 24.0);
        let hours = (hour_units / 3600.0).floor() as i64;
        let minute_units = hour_units % 3600.0;
        let minutes = (minute_units / 60.0).floor() as i64;
        let seconds = minute_units % 60.0;
        let int_part = seconds.trunc();
        let frac = seconds - int_part;
        // "%.7g" of the fraction without its first character (the 0 before the point), at most 7
        // characters, as OTIO does.
        let mut micro: String = format_g7(frac).chars().skip(1).collect();
        if micro.is_empty() {
            micro = ".0".into();
        } else {
            micro.truncate(7);
        }
        format!("{}{hours:02}:{minutes:02}:{:02}{micro}", if negative { "-" } else { "" }, int_part as i64)
    }
}

/// C's `std::stoi` on a short field: leading spaces, a sign, then at least one digit.
fn stoi(s: &str) -> Option<i64> {
    let t = s.trim_start();
    let (neg, t) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let digits: String = t.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return None;
    }
    let v: i64 = digits.parse().ok()?;
    Some(if neg { -v } else { v })
}

/// One field of a time string: digits with an optional fraction.
fn parse_time_field(t: &str) -> Option<f64> {
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit() || b == b'.') || t.bytes().filter(|b| *b == b'.').count() > 1 {
        return None;
    }
    let (int, frac) = t.split_once('.').unwrap_or((t, ""));
    let mut v: f64 = if int.is_empty() { 0.0 } else { int.parse::<u64>().ok()? as f64 };
    let mut scale = 0.1;
    for c in frac.bytes() {
        v += (c - b'0') as f64 * scale;
        scale *= 0.1;
    }
    Some(v)
}

/// `printf("%.7g", x)` for `0 <= x < 1`.
fn format_g7(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    let exp = x.abs().log10().floor() as i32;
    if exp < -4 {
        // Scientific: d.dddddde-XX, trailing zeros removed.
        let s = format!("{:.6e}", x);
        let (m, e) = s.split_once('e').unwrap();
        let m = m.trim_end_matches('0').trim_end_matches('.');
        let e: i32 = e.parse().unwrap();
        return format!("{m}e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs());
    }
    let decimals = (6 - exp).max(0) as usize;
    let s = format!("{:.*}", decimals, x);
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

impl PartialEq for RationalTime {
    /// The same instant: `other` rescaled to this rate.
    fn eq(&self, other: &Self) -> bool {
        self.value_rescaled_to(other.rate) == other.value
    }
}

impl PartialOrd for RationalTime {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        (self.value / self.rate).partial_cmp(&(other.value / other.rate))
    }
    fn lt(&self, other: &Self) -> bool {
        !(self >= other)
    }
    fn le(&self, other: &Self) -> bool {
        !(self > other)
    }
    fn gt(&self, other: &Self) -> bool {
        (self.value / self.rate) > (other.value / other.rate)
    }
    fn ge(&self, other: &Self) -> bool {
        (self.value / self.rate) >= (other.value / other.rate)
    }
}

impl Add for RationalTime {
    type Output = RationalTime;
    /// At the higher of the two rates.
    fn add(self, rhs: RationalTime) -> RationalTime {
        if self.rate < rhs.rate {
            RationalTime::new(self.value_rescaled_to(rhs.rate) + rhs.value, rhs.rate)
        } else {
            RationalTime::new(rhs.value_rescaled_to(self.rate) + self.value, self.rate)
        }
    }
}

impl Sub for RationalTime {
    type Output = RationalTime;
    fn sub(self, rhs: RationalTime) -> RationalTime {
        if self.rate < rhs.rate {
            RationalTime::new(self.value_rescaled_to(rhs.rate) - rhs.value, rhs.rate)
        } else {
            RationalTime::new(self.value - rhs.value_rescaled_to(self.rate), self.rate)
        }
    }
}

impl AddAssign for RationalTime {
    fn add_assign(&mut self, rhs: RationalTime) {
        *self = *self + rhs;
    }
}

impl SubAssign for RationalTime {
    fn sub_assign(&mut self, rhs: RationalTime) {
        *self = *self - rhs;
    }
}

impl Neg for RationalTime {
    type Output = RationalTime;
    fn neg(self) -> RationalTime {
        RationalTime::new(-self.value, self.rate)
    }
}

/// The larger of two times (the first when equal), as `std::max`.
pub fn max_time(a: RationalTime, b: RationalTime) -> RationalTime {
    if a < b { b } else { a }
}

/// The smaller of two times (the first when equal), as `std::min`.
pub fn min_time(a: RationalTime, b: RationalTime) -> RationalTime {
    if b < a { b } else { a }
}

/// A span of time: where it starts and how long it lasts.
#[derive(Clone, Copy, Debug, Default)]
pub struct TimeRange {
    start_time: RationalTime,
    duration: RationalTime,
}

impl TimeRange {
    pub const fn new(start_time: RationalTime, duration: RationalTime) -> Self {
        TimeRange { start_time, duration }
    }

    /// `duration` frames from `start` at `rate`.
    pub const fn from_frames(start: f64, duration: f64, rate: f64) -> Self {
        TimeRange {
            start_time: RationalTime::new(start, rate),
            duration: RationalTime::new(duration, rate),
        }
    }

    /// An empty range at `start`.
    pub const fn at(start: RationalTime) -> Self {
        TimeRange {
            start_time: start,
            duration: RationalTime::new(0.0, start.rate),
        }
    }

    pub const fn start_time(&self) -> RationalTime {
        self.start_time
    }

    pub const fn duration(&self) -> RationalTime {
        self.duration
    }

    pub fn is_invalid_range(&self) -> bool {
        self.start_time.is_invalid_time() || self.duration.is_invalid_time() || self.duration.value < 0.0
    }

    pub fn is_valid_range(&self) -> bool {
        self.start_time.is_valid_time() && self.duration.is_valid_time() && self.duration.value >= 0.0
    }

    /// The last whole frame inside the range (the start, for a range of a frame or less).
    pub fn end_time_inclusive(&self) -> RationalTime {
        let et = self.end_time_exclusive();
        if (et - self.start_time.rescaled_to(self.duration.rate)).value > 1.0 {
            if self.duration.value != self.duration.value.floor() {
                et.floor()
            } else {
                et - RationalTime::new(1.0, self.duration.rate)
            }
        } else {
            self.start_time
        }
    }

    /// The first time past the range, at the duration's rate.
    pub fn end_time_exclusive(&self) -> RationalTime {
        self.duration + self.start_time.rescaled_to(self.duration.rate)
    }

    pub fn duration_extended_by(&self, other: RationalTime) -> TimeRange {
        TimeRange::new(self.start_time, self.duration + other)
    }

    pub fn extended_by(&self, other: TimeRange) -> TimeRange {
        let start = min_time(self.start_time, other.start_time);
        let end = max_time(self.end_time_exclusive(), other.end_time_exclusive());
        TimeRange::new(start, RationalTime::duration_from_start_end_time(start, end))
    }

    /// `t` moved inside the range.
    pub fn clamped(&self, t: RationalTime) -> RationalTime {
        min_time(max_time(t, self.start_time), self.end_time_inclusive())
    }

    /// `other` cut to fit inside the range.
    pub fn clamped_range(&self, other: TimeRange) -> TimeRange {
        let r = TimeRange::new(max_time(other.start_time, self.start_time), other.duration);
        let end = min_time(r.end_time_exclusive(), self.end_time_exclusive());
        TimeRange::new(r.start_time, end - r.start_time)
    }

    /// `start <= t < end`.
    pub fn contains(&self, t: RationalTime) -> bool {
        self.start_time <= t && t < self.end_time_exclusive()
    }

    pub fn contains_range(&self, other: TimeRange, epsilon_s: f64) -> bool {
        let (ts, te) = (self.start_time.to_seconds(), self.end_time_exclusive().to_seconds());
        let (os, oe) = (other.start_time.to_seconds(), other.end_time_exclusive().to_seconds());
        gt(os, ts, epsilon_s) && lt(oe, te, epsilon_s)
    }

    pub fn overlaps(&self, t: RationalTime) -> bool {
        self.contains(t)
    }

    pub fn overlaps_range(&self, other: TimeRange, epsilon_s: f64) -> bool {
        let (ts, te) = (self.start_time.to_seconds(), self.end_time_exclusive().to_seconds());
        let (os, oe) = (other.start_time.to_seconds(), other.end_time_exclusive().to_seconds());
        lt(ts, os, epsilon_s) && gt(te, os, epsilon_s) && gt(oe, te, epsilon_s)
    }

    pub fn before(&self, other: TimeRange, epsilon_s: f64) -> bool {
        gt(other.start_time.to_seconds(), self.end_time_exclusive().to_seconds(), epsilon_s)
    }

    pub fn before_time(&self, t: RationalTime, epsilon_s: f64) -> bool {
        lt(self.end_time_exclusive().to_seconds(), t.to_seconds(), epsilon_s)
    }

    pub fn meets(&self, other: TimeRange, epsilon_s: f64) -> bool {
        let d = other.start_time.to_seconds() - self.end_time_exclusive().to_seconds();
        d <= epsilon_s && d >= 0.0
    }

    pub fn begins(&self, other: TimeRange, epsilon_s: f64) -> bool {
        let (ts, te) = (self.start_time.to_seconds(), self.end_time_exclusive().to_seconds());
        let (os, oe) = (other.start_time.to_seconds(), other.end_time_exclusive().to_seconds());
        (os - ts).abs() <= epsilon_s && lt(te, oe, epsilon_s)
    }

    pub fn begins_time(&self, t: RationalTime, epsilon_s: f64) -> bool {
        (t.to_seconds() - self.start_time.to_seconds()).abs() <= epsilon_s
    }

    pub fn finishes(&self, other: TimeRange, epsilon_s: f64) -> bool {
        let (ts, te) = (self.start_time.to_seconds(), self.end_time_exclusive().to_seconds());
        let (os, oe) = (other.start_time.to_seconds(), other.end_time_exclusive().to_seconds());
        (te - oe).abs() <= epsilon_s && gt(ts, os, epsilon_s)
    }

    pub fn finishes_time(&self, t: RationalTime, epsilon_s: f64) -> bool {
        (self.end_time_exclusive().to_seconds() - t.to_seconds()).abs() <= epsilon_s
    }

    pub fn intersects(&self, other: TimeRange, epsilon_s: f64) -> bool {
        let (ts, te) = (self.start_time.to_seconds(), self.end_time_exclusive().to_seconds());
        let (os, oe) = (other.start_time.to_seconds(), other.end_time_exclusive().to_seconds());
        lt(ts, oe, epsilon_s) && gt(te, os, epsilon_s)
    }

    pub fn range_from_start_end_time(start: RationalTime, end_exclusive: RationalTime) -> TimeRange {
        TimeRange::new(start, RationalTime::duration_from_start_end_time(start, end_exclusive))
    }

    pub fn range_from_start_end_time_inclusive(start: RationalTime, end_inclusive: RationalTime) -> TimeRange {
        TimeRange::new(start, RationalTime::duration_from_start_end_time_inclusive(start, end_inclusive))
    }
}

fn gt(lhs: f64, rhs: f64, eps: f64) -> bool {
    lhs - rhs >= eps
}

fn lt(lhs: f64, rhs: f64, eps: f64) -> bool {
    rhs - lhs >= eps
}

impl PartialEq for TimeRange {
    /// Start and duration within [`DEFAULT_EPSILON_S`].
    fn eq(&self, other: &Self) -> bool {
        let start = self.start_time - other.start_time;
        let duration = self.duration - other.duration;
        start.to_seconds().abs() < DEFAULT_EPSILON_S && duration.to_seconds().abs() < DEFAULT_EPSILON_S
    }
}

/// `t × scale + offset`, rescaled to `rate` when it is positive.
#[derive(Clone, Copy, Debug)]
pub struct TimeTransform {
    offset: RationalTime,
    scale: f64,
    rate: f64,
}

impl Default for TimeTransform {
    fn default() -> Self {
        TimeTransform {
            offset: RationalTime::default(),
            scale: 1.0,
            rate: -1.0,
        }
    }
}

impl TimeTransform {
    pub const fn new(offset: RationalTime, scale: f64, rate: f64) -> Self {
        TimeTransform { offset, scale, rate }
    }

    pub const fn offset(&self) -> RationalTime {
        self.offset
    }

    pub const fn scale(&self) -> f64 {
        self.scale
    }

    pub const fn rate(&self) -> f64 {
        self.rate
    }

    pub fn applied_to_time(&self, t: RationalTime) -> RationalTime {
        let result = RationalTime::new(t.value * self.scale, t.rate) + self.offset;
        let target = if self.rate > 0.0 { self.rate } else { t.rate };
        if target > 0.0 { result.rescaled_to(target) } else { result }
    }

    pub fn applied_to_range(&self, r: TimeRange) -> TimeRange {
        TimeRange::range_from_start_end_time(self.applied_to_time(r.start_time), self.applied_to_time(r.end_time_exclusive()))
    }

    pub fn applied_to_transform(&self, other: TimeTransform) -> TimeTransform {
        TimeTransform::new(
            self.offset + other.offset,
            self.scale * other.scale,
            if self.rate > 0.0 { self.rate } else { other.rate },
        )
    }
}

impl PartialEq for TimeTransform {
    fn eq(&self, other: &Self) -> bool {
        self.offset == other.offset && self.scale == other.scale && self.rate == other.rate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt(v: f64, r: f64) -> RationalTime {
        RationalTime::new(v, r)
    }

    #[test]
    fn arithmetic_takes_the_higher_rate() {
        let a = rt(10.0, 24.0) + rt(1.0, 48.0);
        assert_eq!((a.value(), a.rate()), (21.0, 48.0));
        let b = rt(10.0, 48.0) - rt(1.0, 24.0);
        assert_eq!((b.value(), b.rate()), (8.0, 48.0));
        assert_eq!(rt(1.0, 24.0), rt(2.0, 48.0));
        assert!(rt(1.0, 24.0) < rt(3.0, 48.0));
    }

    #[test]
    fn timecodes() {
        assert_eq!(rt(86400.0, 24.0).to_timecode(24.0, DropFrame::InferFromRate).unwrap(), "01:00:00:00");
        assert_eq!(RationalTime::from_timecode("01:00:00:00", 24.0).unwrap().value(), 86400.0);
        let df = 30000.0 / 1001.0;
        assert_eq!(RationalTime::from_timecode("01:00:00;00", df).unwrap().value(), 107892.0);
        assert_eq!(rt(107892.0, df).to_timecode(df, DropFrame::InferFromRate).unwrap(), "01:00:00;00");
        assert_eq!(rt(1800.0, df).to_timecode(df, DropFrame::InferFromRate).unwrap(), "00:01:00;02");
        assert!(RationalTime::from_timecode("00:00:00:24", 24.0).is_err());
        assert!(RationalTime::from_timecode("00:00:00;00", 24.0).is_err());
        assert!(rt(-1.0, 24.0).to_timecode(24.0, DropFrame::InferFromRate).is_err());
    }

    #[test]
    fn time_strings() {
        assert_eq!(RationalTime::from_time_string("00:00:01.5", 24.0).unwrap().value(), 36.0);
        assert_eq!(rt(36.0, 24.0).to_time_string(), "00:00:01.5");
        assert_eq!(rt(0.0, 24.0).to_time_string(), "00:00:00.0");
        assert!(RationalTime::from_time_string("00:61:00", 24.0).is_err());
    }

    #[test]
    fn ranges() {
        let r = TimeRange::from_frames(10.0, 5.0, 24.0);
        assert_eq!(r.end_time_exclusive().value(), 15.0);
        assert_eq!(r.end_time_inclusive().value(), 14.0);
        assert!(r.contains(rt(14.0, 24.0)) && !r.contains(rt(15.0, 24.0)));
        let ext = r.extended_by(TimeRange::from_frames(20.0, 2.0, 24.0));
        assert_eq!((ext.start_time().value(), ext.duration().value()), (10.0, 12.0));
        assert!(r.intersects(TimeRange::from_frames(14.0, 3.0, 24.0), DEFAULT_EPSILON_S));
        assert!(!r.intersects(TimeRange::from_frames(15.0, 3.0, 24.0), DEFAULT_EPSILON_S));
    }
}
