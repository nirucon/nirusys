//! When this operating system was installed. Several witnesses are asked
//! once (on the worker thread: the xbps database can be megabytes) and the
//! earliest plausible answer wins:
//!
//! - the birth time of `/` (statx STATX_BTIME; ext4, XFS, btrfs and others
//!   record when the root directory, i.e. the file system, was made),
//! - `/lost+found` (made by mkfs.ext*), `/etc/machine-id` (written at
//!   install), `/var/log/installer` (the Debian installer's logs),
//! - the first line of `/var/log/pacman.log` (Arch: pacstrap),
//! - the oldest `install-date` in xbps's package database (Void).
//!
//! `tune2fs -l` would know too, but needs root, so it is not asked.
use crate::sys::info::days_from_civil;
use crate::sys::root;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Witness {
    pub source: &'static str,
    pub time: i64,
}

/// Earliest believable time: after 1995 (no Linux file system older) and
/// not in the future.
pub fn plausible(t: i64, now: i64) -> bool {
    t >= 788_918_400 && t <= now + 86_400
}

/// The earliest plausible witness.
pub fn choose(ws: &[Witness], now: i64) -> Option<Witness> {
    ws.iter()
        .filter(|w| plausible(w.time, now))
        .min_by_key(|w| w.time)
        .cloned()
}

/// statx birth time of a path (None when the file system has none).
pub fn btime(p: &Path) -> Option<i64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statx = unsafe { std::mem::zeroed() };
    let r = unsafe {
        libc::syscall(
            libc::SYS_statx,
            libc::AT_FDCWD,
            c.as_ptr(),
            libc::AT_STATX_SYNC_AS_STAT | libc::AT_SYMLINK_NOFOLLOW,
            libc::STATX_BTIME,
            &mut st as *mut libc::statx,
        )
    };
    if r != 0 || st.stx_mask & libc::STATX_BTIME == 0 {
        return None;
    }
    Some(st.stx_btime.tv_sec)
}

fn mtime(p: &Path) -> Option<i64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(p).ok().map(|m| m.mtime())
}

/// "YYYY-MM-DD[T ]HH:MM[:SS]..." as Unix seconds (the zone is ignored: a
/// day either way does not matter for an install date).
pub fn parse_stamp(s: &str) -> Option<i64> {
    let (y, m, d) = crate::sys::info::parse_ymd(s.get(..10)?)?;
    let mut t = days_from_civil(y, m, d) * 86_400;
    if let (Some(h), Some(mi)) = (s.get(11..13), s.get(14..16)) {
        if let (Ok(h), Ok(mi)) = (h.parse::<i64>(), mi.parse::<i64>()) {
            t += h * 3600 + mi * 60;
        }
    }
    Some(t)
}

/// The first line of pacman.log: "[2024-03-02T10:15:23+0100] [PACMAN] ..."
/// (or the older "[2019-04-03 14:23] ...").
pub fn pacman_first(line: &str) -> Option<i64> {
    parse_stamp(line.strip_prefix('[')?)
}

/// The oldest `<key>install-date</key><string>2024-03-02 10:15 CET</string>`
/// of an xbps pkgdb plist.
pub fn xbps_oldest(plist: &str) -> Option<i64> {
    let mut best: Option<i64> = None;
    let mut rest = plist;
    while let Some(at) = rest.find("<key>install-date</key>") {
        rest = &rest[at + 23..];
        let Some(open) = rest.find("<string>") else {
            break;
        };
        let v = &rest[open + 8..];
        if let Some(t) = parse_stamp(v) {
            best = Some(best.map_or(t, |b| b.min(t)));
        }
    }
    best
}

/// Ask every witness. With a fake root the birth times of real paths are
/// not used (they would be the test's temporary folder); a `btime` file
/// in the fake root stands in for statx on `/`.
pub fn witnesses() -> Vec<Witness> {
    let mut v = Vec::new();
    let mut push = |source: &'static str, t: Option<i64>| {
        if let Some(time) = t {
            v.push(Witness { source, time });
        }
    };
    if root::fake() {
        push(
            "root file system birth time (statx /)",
            crate::sys::rd::read_num(root::path("/btime")),
        );
    } else {
        push(
            "root file system birth time (statx /)",
            btime(Path::new("/")),
        );
        push("/lost+found birth time", btime(Path::new("/lost+found")));
        push(
            "/etc/machine-id birth time",
            btime(Path::new("/etc/machine-id")),
        );
    }
    let inst = root::path("/var/log/installer");
    if inst.is_dir() {
        push(
            "Debian installer logs (/var/log/installer)",
            if root::fake() {
                mtime(&inst)
            } else {
                btime(&inst).or_else(|| mtime(&inst))
            },
        );
    }
    if let Ok(f) = std::fs::File::open(root::path("/var/log/pacman.log")) {
        let mut line = String::new();
        let _ = std::io::BufRead::read_line(&mut std::io::BufReader::new(f), &mut line);
        push("first line of /var/log/pacman.log", pacman_first(&line));
    }
    if let Ok(rd) = std::fs::read_dir(root::path("/var/db/xbps")) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with("pkgdb-") && n.ends_with(".plist") {
                if let Ok(t) = std::fs::read_to_string(e.path()) {
                    push("oldest xbps package install-date", xbps_oldest(&t));
                }
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_795_000_000;

    #[test]
    fn earliest_plausible_wins() {
        let w = |s, t| Witness { source: s, time: t };
        let ws = [
            w("a", 0),
            w("b", 1_709_374_523),
            w("c", 1_700_000_000),
            w("future", NOW + 10 * 86_400),
        ];
        assert_eq!(choose(&ws, NOW).unwrap().source, "c");
        assert!(choose(&[w("zero", 0)], NOW).is_none());
        assert!(choose(&[], NOW).is_none());
    }

    #[test]
    fn pacman_log_first_lines() {
        let t =
            pacman_first("[2024-03-02T10:15:23+0100] [PACMAN] Running 'pacman -r /mnt -S base'\n")
                .unwrap();
        assert_eq!(
            t,
            days_from_civil(2024, 3, 2) * 86_400 + 10 * 3600 + 15 * 60
        );
        assert!(pacman_first("[2019-04-03 14:23] [PACMAN] synchronizing").is_some());
        assert!(pacman_first("garbage").is_none());
    }

    #[test]
    fn xbps_plist_oldest_date() {
        let p = "<plist><dict>
<key>base-system</key><dict><key>install-date</key>
<string>2024-03-02 10:15 CET</string><key>pkgver</key><string>base-system-0.114_1</string></dict>
<key>zstd</key><dict><key>install-date</key><string>2025-01-20 08:00 CET</string></dict>
<key>glibc</key><dict><key>install-date</key><string>2024-03-02 10:14 CET</string></dict>
</dict></plist>";
        let t = xbps_oldest(p).unwrap();
        assert_eq!(
            t,
            days_from_civil(2024, 3, 2) * 86_400 + 10 * 3600 + 14 * 60
        );
        assert!(xbps_oldest("<plist/>").is_none());
    }

    #[test]
    fn statx_on_this_machine_does_not_fail() {
        // Not every file system records a birth time; when it does, it is
        // plausible.
        if let Some(t) = btime(Path::new("/")) {
            assert!(plausible(t, crate::sys::info::now()));
        }
    }
}
