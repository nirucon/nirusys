//! Byte-slice parsing without allocation: lines, whitespace fields and
//! numbers, as the /proc and /sys formats need them.

pub fn lines(s: &[u8]) -> impl Iterator<Item = &[u8]> {
    s.split(|&b| b == b'\n').filter(|l| !l.is_empty())
}

pub fn fields(s: &[u8]) -> impl Iterator<Item = &[u8]> {
    s.split(|b| b.is_ascii_whitespace())
        .filter(|f| !f.is_empty())
}

/// An unsigned decimal number (the leading digits of `s`).
pub fn u64_of(s: &[u8]) -> Option<u64> {
    let mut v: u64 = 0;
    let mut any = false;
    for &b in s {
        if !b.is_ascii_digit() {
            break;
        }
        v = v.wrapping_mul(10).wrapping_add((b - b'0') as u64);
        any = true;
    }
    any.then_some(v)
}

pub fn i64_of(s: &[u8]) -> Option<i64> {
    match s.first() {
        Some(b'-') => u64_of(&s[1..]).map(|v| -(v as i64)),
        Some(b'+') => u64_of(&s[1..]).map(|v| v as i64),
        _ => u64_of(s).map(|v| v as i64),
    }
}

/// A decimal number with an optional fraction ("54.", "-56.", "0.52").
pub fn f64_of(s: &[u8]) -> Option<f64> {
    let (neg, s) = match s.first() {
        Some(b'-') => (true, &s[1..]),
        _ => (false, s),
    };
    let mut mant: u64 = 0;
    let mut frac = 0i32;
    let mut any = false;
    let mut dot = false;
    for &c in s {
        if c.is_ascii_digit() {
            if mant < (1 << 52) {
                mant = mant * 10 + (c - b'0') as u64;
                if dot {
                    frac += 1;
                }
            } else if !dot {
                frac -= 1;
            }
            any = true;
        } else if c == b'.' && !dot {
            dot = true;
        } else {
            break;
        }
    }
    let v = mant as f64 / 10f64.powi(frac);
    any.then_some(if neg { -v } else { v })
}

/// The first integer in a buffer, skipping leading white space.
pub fn first_i64(s: &[u8]) -> Option<i64> {
    fields(s).next().and_then(i64_of)
}

/// `key` followed by `sep`: the rest of the line after it.
pub fn after<'a>(line: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    line.strip_prefix(key)
}

pub fn trim(s: &[u8]) -> &[u8] {
    let start = s
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(s.len());
    let end = s
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map_or(start, |e| e + 1);
    &s[start..end.max(start)]
}

/// A short name kept inline (interface, disk and process names).
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Name {
    len: u8,
    b: [u8; 31],
}

impl Name {
    pub fn new(s: &[u8]) -> Name {
        let mut n = Name::default();
        let len = s.len().min(31);
        n.b[..len].copy_from_slice(&s[..len]);
        n.len = len as u8;
        n
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.b[..self.len as usize]
    }
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(self.as_bytes()).unwrap_or("?")
    }
}

impl std::fmt::Debug for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:?}", self.as_str())
    }
}

/// A shell-style pattern with `*` (any run) only, for ignore lists.
pub fn glob(pat: &str, s: &str) -> bool {
    let parts: Vec<&str> = pat.split('*').collect();
    if parts.len() == 1 {
        return pat == s;
    }
    let mut rest = s;
    for (i, p) in parts.iter().enumerate() {
        if i == 0 {
            match rest.strip_prefix(p) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(p);
        } else if let Some(at) = rest.find(p) {
            rest = &rest[at + p.len()..];
        } else {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(u64_of(b"123abc"), Some(123));
        assert_eq!(u64_of(b"x"), None);
        assert_eq!(i64_of(b"-56."), Some(-56));
        assert_eq!(f64_of(b"-56."), Some(-56.0));
        assert!((f64_of(b"0.52").unwrap() - 0.52).abs() < 1e-9);
        assert_eq!(first_i64(b"  45000\n"), Some(45000));
        assert_eq!(trim(b"  a b \n"), b"a b");
        assert_eq!(fields(b" a  b\tc\n").count(), 3);
    }

    #[test]
    fn globs_and_names() {
        assert!(glob("veth*", "veth12ab"));
        assert!(glob("*docker*", "br-docker0"));
        assert!(glob("lo", "lo"));
        assert!(!glob("lo", "lo0"));
        assert!(!glob("br-*", "eth0"));
        assert_eq!(Name::new(b"wlan0").as_str(), "wlan0");
    }
}
