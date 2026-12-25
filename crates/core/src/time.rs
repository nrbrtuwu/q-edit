//! Time on the timeline: whole ticks, so frames never drift.
use serde::{Deserialize, Serialize};
use std::ops::{Add, AddAssign, Neg, Sub, SubAssign};

/// Ticks in a second. All usual frame rates (also 23.976, 29.97, 59.94) and sample rates divide it.
pub const TICKS: i64 = 705_600_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Time(pub i64);

impl Time {
    pub const ZERO: Time = Time(0);
    pub const SECOND: Time = Time(TICKS);
    /// "No end", still safe to add to.
    pub const MAX: Time = Time(i64::MAX / 8);

    pub fn from_secs(s: f64) -> Time {
        Time((s * TICKS as f64).round() as i64)
    }
    pub fn secs(self) -> f64 {
        self.0 as f64 / TICKS as f64
    }
    pub fn scale(self, k: f64) -> Time {
        Time((self.0 as f64 * k).round() as i64)
    }
    pub fn abs(self) -> Time {
        Time(self.0.abs())
    }
    /// The audio sample playing at this time.
    pub fn samples(self, rate: u32) -> i64 {
        (self.0 as i128 * rate as i128).div_euclid(TICKS as i128) as i64
    }
    pub fn from_samples(n: i64, rate: u32) -> Time {
        Time((n as i128 * TICKS as i128 / rate as i128) as i64)
    }
}

impl Add for Time {
    type Output = Time;
    fn add(self, o: Time) -> Time {
        Time(self.0 + o.0)
    }
}
impl Sub for Time {
    type Output = Time;
    fn sub(self, o: Time) -> Time {
        Time(self.0 - o.0)
    }
}
impl Neg for Time {
    type Output = Time;
    fn neg(self) -> Time {
        Time(-self.0)
    }
}
impl AddAssign for Time {
    fn add_assign(&mut self, o: Time) {
        self.0 += o.0;
    }
}
impl SubAssign for Time {
    fn sub_assign(&mut self, o: Time) {
        self.0 -= o.0;
    }
}

/// Frames per second as a fraction: 30000/1001 is 29.97.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Fps {
    pub num: u32,
    pub den: u32,
}

impl Default for Fps {
    fn default() -> Fps {
        Fps::new(30, 1)
    }
}

impl Fps {
    pub const COMMON: [Fps; 11] = [
        Fps::new(24000, 1001),
        Fps::new(24, 1),
        Fps::new(25, 1),
        Fps::new(30000, 1001),
        Fps::new(30, 1),
        Fps::new(48, 1),
        Fps::new(50, 1),
        Fps::new(60000, 1001),
        Fps::new(60, 1),
        Fps::new(120, 1),
        Fps::new(144, 1),
    ];
    pub const fn new(num: u32, den: u32) -> Fps {
        Fps { num, den }
    }
    /// The usual rate next to f, or f itself in thousandths.
    pub fn from_f64(f: f64) -> Fps {
        Fps::COMMON
            .into_iter()
            .find(|c| (c.as_f64() - f).abs() < 0.005)
            .unwrap_or(Fps::new((f.clamp(1.0, 1000.0) * 1000.0).round() as u32, 1000))
    }
    pub fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }
    /// The frame on screen at t.
    pub fn frame(self, t: Time) -> i64 {
        (t.0 as i128 * self.num as i128).div_euclid(TICKS as i128 * self.den as i128) as i64
    }
    /// When a frame starts.
    pub fn time(self, frame: i64) -> Time {
        let (a, b) = (frame as i128 * TICKS as i128 * self.den as i128, self.num as i128);
        Time((a + b - 1).div_euclid(b) as i64)
    }
    pub fn frame_dur(self) -> Time {
        self.time(1)
    }
    /// The frame start nearest to t.
    pub fn round(self, t: Time) -> Time {
        self.time(self.frame(t + Time(self.frame_dur().0 / 2)))
    }
    pub fn floor(self, t: Time) -> Time {
        self.time(self.frame(t))
    }
    /// "29.97", "60"
    pub fn label(self) -> String {
        let s = format!("{:.3}", self.as_f64());
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// 01:02:03:04 (hours, minutes, seconds, frames)
pub fn timecode(t: Time, fps: Fps) -> String {
    let nominal = (fps.as_f64().round() as i64).max(1);
    let (sign, f) = if t.0 < 0 { ("-", -fps.frame(t)) } else { ("", fps.frame(t)) };
    let s = f / nominal;
    format!("{sign}{:02}:{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60, f % nominal)
}

/// 1:02.50, or 1:00:02.50 from an hour on
pub fn clock(t: Time) -> String {
    let (sign, c) = if t.0 < 0 { ("-", -t.0) } else { ("", t.0) };
    let c = c / (TICKS / 100);
    let (h, m, s) = (c / 360_000, c / 6000 % 60, c / 100 % 60);
    if h > 0 {
        format!("{sign}{h}:{m:02}:{s:02}.{:02}", c % 100)
    } else {
        format!("{sign}{m}:{s:02}.{:02}", c % 100)
    }
}

/// What people type: "90" and "1:30.5" are seconds, "1:02:03:04" is a timecode, "48f" are frames;
/// a leading + or - is an amount to add to `from`.
pub fn parse_time(text: &str, fps: Fps, from: Time) -> Option<Time> {
    let text = text.trim();
    let (sign, body) = match text.as_bytes().first()? {
        b'+' => (1, &text[1..]),
        b'-' => (-1, &text[1..]),
        _ => (0, text),
    };
    let body = body.trim().replace(',', ".");
    let t = if let Some(f) = body.strip_suffix(['f', 'F']) {
        fps.time(f.trim().parse().ok()?)
    } else {
        let parts: Vec<&str> = body.split([':', ';']).collect();
        let (parts, frames) = match parts.len() {
            4 => (&parts[..3], parts[3].trim().parse::<i64>().ok()?),
            1..=3 => (&parts[..], 0),
            _ => return None,
        };
        let mut s = 0.0;
        for p in parts {
            let v: f64 = p.trim().parse().ok()?;
            if v < 0.0 || !v.is_finite() {
                return None;
            }
            s = s * 60.0 + v;
        }
        if parts.len() == 3 && body.matches([':', ';']).count() == 3 {
            fps.time((s * fps.as_f64().round()) as i64 + frames)
        } else {
            Time::from_secs(s)
        }
    };
    Some(match sign {
        0 => t,
        1 => from + t,
        _ => from - t,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_and_times_agree_at_every_rate() {
        for fps in Fps::COMMON.into_iter().chain([Fps::new(59_940, 1000), Fps::new(7, 3)]) {
            for f in [-5, 0, 1, 2, 1001, 107_892, 5_000_000] {
                assert_eq!(fps.frame(fps.time(f)), f, "{fps:?}");
                assert_eq!(fps.round(fps.time(f) + Time(3)), fps.time(f));
                assert_eq!(fps.frame(fps.time(f) - Time(1)), f - 1);
            }
        }
    }

    #[test]
    fn times_are_written_and_read() {
        let fps = Fps::new(25, 1);
        let t = Time::from_secs(3723.16);
        assert_eq!(timecode(t, fps), "01:02:03:04");
        assert_eq!(parse_time("01:02:03:04", fps, Time::ZERO), Some(t));
        assert_eq!(clock(Time::from_secs(62.5)), "1:02.50");
        assert_eq!(parse_time("1:02.5", fps, Time::ZERO), Some(Time::from_secs(62.5)));
        assert_eq!(parse_time("+25f", fps, Time::SECOND), Some(Time::from_secs(2.0)));
        assert_eq!(parse_time("-0,5", fps, Time::SECOND), Some(Time::from_secs(0.5)));
        assert_eq!(parse_time("abc", fps, Time::ZERO), None);
        assert_eq!(Fps::from_f64(59.94).label(), "59.94");
    }
}
