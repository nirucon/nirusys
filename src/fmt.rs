//! Number formatting into a reused `String` (no allocation once it has
//! grown): sizes, rates, durations.
use std::fmt::Write;

const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];

fn scaled(v: f64) -> (f64, usize) {
    let mut v = v.max(0.0);
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    (v, i)
}

/// "512 B", "4.2 GiB", "120 GiB".
pub fn bytes(out: &mut String, v: f64) {
    let (x, i) = scaled(v);
    let _ = if i == 0 {
        write!(out, "{x:.0} B")
    } else if x < 10.0 {
        write!(out, "{x:.1} {}", UNITS[i])
    } else {
        write!(out, "{x:.0} {}", UNITS[i])
    };
}

/// A rate: "0 B/s", "34 KiB/s", "1.2 MiB/s".
pub fn rate(out: &mut String, v: f64) {
    bytes(out, v);
    out.push_str("/s");
}

/// Compact for narrow places: "34K", "1.2M", "512".
pub fn short(out: &mut String, v: f64) {
    let (x, i) = scaled(v);
    let _ = if i == 0 {
        write!(out, "{x:.0}")
    } else if x < 10.0 {
        write!(out, "{x:.1}{}", &UNITS[i][..1])
    } else {
        write!(out, "{x:.0}{}", &UNITS[i][..1])
    };
}

/// "42 s", "5 m 12 s", "3 h 4 m", "12 d 3 h".
pub fn duration(out: &mut String, secs: f64) {
    let s = secs.max(0.0) as u64;
    let _ = match s {
        0..=59 => write!(out, "{s} s"),
        60..=3599 => write!(out, "{} m {} s", s / 60, s % 60),
        3600..=86_399 => write!(out, "{} h {} m", s / 3600, s / 60 % 60),
        _ => write!(out, "{} d {} h", s / 86_400, s / 3600 % 24),
    };
}

/// "3:12" hours and minutes.
pub fn hm(out: &mut String, hours: f32) {
    let m = (hours.max(0.0) * 60.0).round() as u32;
    let _ = write!(out, "{}:{:02}", m / 60, m % 60);
}

/// Frequency from kHz: "2.40 GHz", "800 MHz".
pub fn khz(out: &mut String, k: u32) {
    let _ = if k >= 1_000_000 {
        write!(out, "{:.2} GHz", k as f64 / 1e6)
    } else {
        write!(out, "{} MHz", k / 1000)
    };
}

/// A temperature in the configured unit.
pub fn temp(out: &mut String, c: f64, fahrenheit: bool) {
    let _ = if fahrenheit {
        write!(out, "{:.0} °F", c * 9.0 / 5.0 + 32.0)
    } else {
        write!(out, "{c:.0} °C")
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(g: fn(&mut String, f64), v: f64) -> String {
        let mut s = String::new();
        g(&mut s, v);
        s
    }

    #[test]
    fn formats() {
        assert_eq!(f(bytes, 512.0), "512 B");
        assert_eq!(f(bytes, 4.2 * 1024.0 * 1024.0 * 1024.0), "4.2 GiB");
        assert_eq!(f(bytes, 120.0 * 1024.0 * 1024.0 * 1024.0), "120 GiB");
        assert_eq!(f(rate, 1.25 * 1048576.0), "1.2 MiB/s");
        assert_eq!(f(short, 34.0 * 1024.0), "34K");
        assert_eq!(f(duration, 42.0), "42 s");
        assert_eq!(f(duration, 3.0 * 86400.0 + 4.0 * 3600.0), "3 d 4 h");
        assert_eq!(f(duration, 312.0), "5 m 12 s");
        let mut s = String::new();
        hm(&mut s, 3.2);
        assert_eq!(s, "3:12");
        s.clear();
        khz(&mut s, 2_400_000);
        assert_eq!(s, "2.40 GHz");
        s.clear();
        temp(&mut s, 100.0, true);
        assert_eq!(s, "212 °F");
    }
}
