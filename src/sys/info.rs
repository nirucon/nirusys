//! The header facts: host name, distribution, kernel, NIRUX version and
//! last update, uptime, load, and the calendar arithmetic for the clock,
//! the ISO week and ages.
use super::parse::{f64_of, fields};
use super::root;
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OsRelease {
    pub pretty: String,
    pub id: String,
    pub version_id: String,
}

pub fn parse_os_release(text: &str) -> OsRelease {
    let mut o = OsRelease::default();
    let mut name = String::new();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = v.trim().trim_matches(['"', '\'']).to_string();
        match k.trim() {
            "PRETTY_NAME" => o.pretty = v,
            "NAME" => name = v,
            "ID" => o.id = v,
            "VERSION_ID" => o.version_id = v,
            _ => {}
        }
    }
    if o.pretty.is_empty() {
        o.pretty = if o.version_id.is_empty() {
            name
        } else {
            format!("{name} {}", o.version_id)
        };
    }
    if o.pretty.is_empty() {
        o.pretty = "Linux".into();
    }
    o
}

pub fn os_release() -> OsRelease {
    for p in ["/etc/os-release", "/usr/lib/os-release"] {
        if let Ok(t) = std::fs::read_to_string(root::path(p)) {
            return parse_os_release(&t);
        }
    }
    parse_os_release("")
}

pub fn hostname() -> String {
    super::rd::read_trim(root::path("/proc/sys/kernel/hostname"))
        .unwrap_or_else(|| "localhost".into())
}

pub fn kernel() -> String {
    super::rd::read_trim(root::path("/proc/sys/kernel/osrelease")).unwrap_or_default()
}

/// Seconds since boot from /proc/uptime.
pub fn parse_uptime(b: &[u8]) -> Option<f64> {
    fields(b).next().and_then(f64_of)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    pub one: f32,
    pub five: f32,
    pub fifteen: f32,
    pub running: u32,
    pub tasks: u32,
}

/// "0.52 0.58 0.59 2/1234 5678"
pub fn parse_loadavg(b: &[u8]) -> Option<Load> {
    let mut it = fields(b);
    let one = f64_of(it.next()?)? as f32;
    let five = f64_of(it.next()?)? as f32;
    let fifteen = f64_of(it.next()?)? as f32;
    let (mut running, mut tasks) = (0, 0);
    if let Some(rt) = it.next() {
        if let Some(slash) = rt.iter().position(|&c| c == b'/') {
            running = super::parse::u64_of(&rt[..slash]).unwrap_or(0) as u32;
            tasks = super::parse::u64_of(&rt[slash + 1..]).unwrap_or(0) as u32;
        }
    }
    Some(Load {
        one,
        five,
        fifteen,
        running,
        tasks,
    })
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn nirux_prefix() -> PathBuf {
    std::env::var_os("NIRUX_PREFIX")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".local"))
}

/// The `VERSION=` line near the top of the nirux script.
pub fn parse_nirux_script(head: &str) -> Option<String> {
    head.lines()
        .take(40)
        .find_map(|l| l.strip_prefix("VERSION="))
        .map(|v| v.trim().trim_matches(['"', '\'']).to_string())
        .filter(|v| !v.is_empty())
}

/// The installed NIRUX version, read from the script itself (no process).
pub fn nirux_version() -> Option<String> {
    let p = nirux_prefix().join("bin/nirux");
    let mut f = std::fs::File::open(p).ok()?;
    let mut buf = vec![0u8; 4096];
    let n = std::io::Read::read(&mut f, &mut buf).ok()?;
    parse_nirux_script(&String::from_utf8_lossy(&buf[..n]))
}

/// The last NIRUX update in Unix seconds: when the `current` generation
/// link changed (an interactive `nirux update`), or the nightly updater's
/// `last-day`, whichever is later.
pub fn nirux_last_update() -> Option<i64> {
    use std::os::unix::fs::MetadataExt;
    let link = nirux_prefix().join("share/nirux/current");
    let a = std::fs::symlink_metadata(link).ok().map(|m| m.mtime());
    let b = super::rd::read_trim(root::path("/var/lib/nirux/autoupdate/last-day"))
        .and_then(|d| parse_ymd(&d))
        .map(|(y, m, d)| days_from_civil(y, m, d) * 86400);
    a.max(b)
}

/// "2024-03-02" (anything after the day is ignored).
pub fn parse_ymd(s: &str) -> Option<(i64, u32, u32)> {
    let s = s.trim();
    let y: i64 = s.get(0..4)?.parse().ok()?;
    if s.get(4..5)? != "-" || s.get(7..8)? != "-" {
        return None;
    }
    let m: u32 = s.get(5..7)?.parse().ok()?;
    let d: u32 = s.get(8..10)?.parse().ok()?;
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d))
}

/// Days since 1970-01-01 (proleptic Gregorian; Howard Hinnant's method).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 1 = Monday .. 7 = Sunday.
pub fn weekday(days: i64) -> u32 {
    ((days + 3).rem_euclid(7) + 1) as u32
}

/// The ISO 8601 week number (and its year) of a date.
pub fn iso_week(y: i64, m: u32, d: u32) -> (i64, u32) {
    let days = days_from_civil(y, m, d);
    let wd = weekday(days) as i64;
    // The Thursday of this week decides the year.
    let thu = days - wd + 4;
    let (ty, _, _) = civil_from_days(thu);
    let jan1 = days_from_civil(ty, 1, 1);
    (ty, ((thu - jan1) / 7 + 1) as u32)
}

/// Whole years (by anniversary) and the days after the last one.
pub fn age(from: (i64, u32, u32), to: (i64, u32, u32)) -> (i64, i64) {
    let mut years = to.0 - from.0;
    let anniversary = |n: i64| {
        let y = from.0 + n;
        // 29 February counts on 28 February in other years.
        let d = if from.1 == 2
            && from.2 == 29
            && days_from_civil(y, 3, 1) - days_from_civil(y, 2, 1) == 28
        {
            28
        } else {
            from.2
        };
        days_from_civil(y, from.1, d)
    };
    let t = days_from_civil(to.0, to.1, to.2);
    while years > 0 && anniversary(years) > t {
        years -= 1;
    }
    (years.max(0), t - anniversary(years.max(0)))
}

/// Local time parts of a Unix time: (y, m, d, hh, mm, ss, offset seconds).
pub fn local(t: i64) -> (i64, u32, u32, u32, u32, u32, i64) {
    let tt = t as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&tt, &mut tm) }.is_null() {
        let (y, m, d) = civil_from_days(t.div_euclid(86400));
        let s = t.rem_euclid(86400) as u32;
        return (y, m, d, s / 3600, s / 60 % 60, s % 60, 0);
    }
    (
        tm.tm_year as i64 + 1900,
        tm.tm_mon as u32 + 1,
        tm.tm_mday as u32,
        tm.tm_hour as u32,
        tm.tm_min as u32,
        tm.tm_sec as u32,
        tm.tm_gmtoff as i64,
    )
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The window manager's name: `_NET_WM_NAME` of the supporting window is
/// asked by the GUI; this is the fallback from the session variables.
pub fn wm_from_env() -> Option<String> {
    [
        "XDG_CURRENT_DESKTOP",
        "DESKTOP_SESSION",
        "XDG_SESSION_DESKTOP",
    ]
    .iter()
    .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_release_files() {
        let deb = "PRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\nNAME=\"Debian GNU/Linux\"\nVERSION_ID=\"13\"\nID=debian\n";
        let o = parse_os_release(deb);
        assert_eq!(o.pretty, "Debian GNU/Linux 13 (trixie)");
        assert_eq!(o.id, "debian");
        let arch = "NAME=\"Arch Linux\"\nPRETTY_NAME=\"Arch Linux\"\nID=arch\nBUILD_ID=rolling\n";
        assert_eq!(parse_os_release(arch).pretty, "Arch Linux");
        let void = "NAME=\"Void\"\nID=\"void\"\nDISTRIB_ID=\"void\"\n";
        let v = parse_os_release(void);
        assert_eq!((v.pretty.as_str(), v.id.as_str()), ("Void", "void"));
        assert_eq!(parse_os_release("").pretty, "Linux");
    }

    #[test]
    fn uptime_and_load() {
        assert_eq!(parse_uptime(b"350735.47 234388.90\n"), Some(350735.47));
        let l = parse_loadavg(b"0.52 0.58 0.59 2/1234 5678\n").unwrap();
        assert!((l.one - 0.52).abs() < 1e-6);
        assert_eq!((l.running, l.tasks), (2, 1234));
        assert!(parse_loadavg(b"x").is_none());
    }

    #[test]
    fn nirux_script_version() {
        let s = "#!/usr/bin/env bash\n# NIRUX\nset -euo pipefail\n\nVERSION=0.12.371\nPREFIX=x\n";
        assert_eq!(parse_nirux_script(s).unwrap(), "0.12.371");
        assert!(parse_nirux_script("echo hi\n").is_none());
    }

    #[test]
    fn calendar() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
        assert_eq!(weekday(days_from_civil(2026, 11, 25)), 3);
        assert_eq!(iso_week(2026, 11, 25), (2026, 48));
        assert_eq!(iso_week(2021, 1, 3), (2020, 53));
        assert_eq!(iso_week(2024, 12, 30), (2025, 1));
        assert_eq!(age((2024, 3, 2), (2025, 11, 25)), (1, 268));
        assert_eq!(age((2024, 3, 2), (2024, 3, 2)), (0, 0));
        assert_eq!(age((2020, 2, 29), (2021, 2, 28)), (1, 0));
        assert_eq!(age((2025, 12, 1), (2026, 11, 30)), (0, 364));
        assert_eq!(parse_ymd("2026-11-25\n"), Some((2026, 11, 25)));
        assert_eq!(parse_ymd("2026/11/25"), None);
    }
}
