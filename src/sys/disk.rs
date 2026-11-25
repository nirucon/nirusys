//! Disks: throughput from /proc/diskstats (whole disks only), the mounted
//! real file systems from /proc/self/mounts and their usage (statvfs, on
//! the worker thread: a stuck mount must never block drawing).
use super::parse::{fields, lines, u64_of, Name};
use super::root;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DiskStat {
    pub name: Name,
    pub sectors_read: u64,
    pub sectors_written: u64,
    /// Milliseconds the disk was busy (field 13).
    pub io_ms: u64,
}

/// Every line of /proc/diskstats, in file order, into `out` (reused).
pub fn parse_diskstats(buf: &[u8], out: &mut Vec<DiskStat>) {
    out.clear();
    for line in lines(buf) {
        let mut it = fields(line);
        let (Some(_maj), Some(_min), Some(name)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        let v: [u64; 10] = {
            let mut a = [0u64; 10];
            for slot in a.iter_mut() {
                *slot = it.next().and_then(u64_of).unwrap_or(0);
            }
            a
        };
        out.push(DiskStat {
            name: Name::new(name),
            sectors_read: v[2],
            sectors_written: v[6],
            io_ms: v[9],
        });
    }
}

/// Disks worth showing: whole block devices that are not loop, ram, zram,
/// floppy, optical or device-mapper layers (their I/O shows on the disk
/// below them).
pub fn is_real_disk(name: &str) -> bool {
    const SKIP: [&str; 7] = ["loop", "ram", "zram", "fd", "sr", "dm-", "nbd"];
    !SKIP.iter().any(|p| name.starts_with(p)) && root::path(format!("/sys/block/{name}")).exists()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mount {
    pub device: String,
    pub point: String,
    pub fstype: String,
}

const REAL_FS: &[&str] = &[
    "ext2", "ext3", "ext4", "xfs", "btrfs", "f2fs", "vfat", "exfat", "ntfs", "ntfs3", "fuseblk",
    "zfs", "jfs", "reiserfs", "bcachefs", "nilfs2", "hfsplus",
];

/// Octal escapes in /proc/self/mounts ("\040" is a space).
pub fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 3 < b.len()
            && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c))
        {
            let v = (b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0');
            out.push(v);
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Real file systems, one per device (the first, i.e. shortest mount point
/// of a btrfs device with many subvolumes), without snap squashfs and the
/// like.
pub fn parse_mounts(text: &str, ignore: &[String]) -> Vec<Mount> {
    let mut out: Vec<Mount> = Vec::new();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let (Some(dev), Some(point), Some(fs)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        if !REAL_FS.contains(&fs) || !(dev.starts_with("/dev/") || fs == "zfs") {
            continue;
        }
        let point = unescape(point);
        if ignore.iter().any(|g| super::parse::glob(g, &point)) {
            continue;
        }
        if let Some(m) = out.iter_mut().find(|m| m.device == dev) {
            if point.len() < m.point.len() {
                m.point = point;
            }
            continue;
        }
        out.push(Mount {
            device: dev.to_string(),
            point,
            fstype: fs.to_string(),
        });
    }
    out.sort_by(|a, b| {
        (a.point != "/")
            .cmp(&(b.point != "/"))
            .then_with(|| a.point.cmp(&b.point))
    });
    out
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    pub total: u64,
    pub used: u64,
    pub avail: u64,
}

impl Usage {
    /// Used share as `df` shows it: used / (used + available).
    pub fn pct(&self) -> f32 {
        let d = self.used + self.avail;
        if d == 0 {
            0.0
        } else {
            (self.used as f64 * 100.0 / d as f64) as f32
        }
    }
}

pub fn statvfs(point: &str) -> Option<Usage> {
    if root::fake() {
        return fake_statvfs(point);
    }
    let c = std::ffi::CString::new(point).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let f = s.f_frsize as u64;
    let total = s.f_blocks as u64 * f;
    let free = s.f_bfree as u64 * f;
    Some(Usage {
        total,
        used: total.saturating_sub(free),
        avail: s.f_bavail as u64 * f,
    })
}

/// With a fake root: `statvfs` lines "MOUNTPOINT TOTAL USED AVAIL" (bytes).
fn fake_statvfs(point: &str) -> Option<Usage> {
    let t = std::fs::read_to_string(root::path("/statvfs")).ok()?;
    parse_fake_statvfs(&t, point)
}

pub fn parse_fake_statvfs(t: &str, point: &str) -> Option<Usage> {
    t.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        (it.next()? == point).then_some(())?;
        Some(Usage {
            total: it.next()?.parse().ok()?,
            used: it.next()?.parse().ok()?,
            avail: it.next()?.parse().ok()?,
        })
    })
}

/// The whole disk a partition device belongs to ("/dev/nvme0n1p2" gives
/// "nvme0n1", "/dev/sda1" gives "sda"), by sysfs where it can.
pub fn parent_disk(dev: &str) -> Option<String> {
    let name = dev.strip_prefix("/dev/")?;
    let name = name.rsplit('/').next()?;
    if root::path(format!("/sys/block/{name}")).exists() {
        return Some(name.to_string());
    }
    if let Ok(link) = std::fs::read_link(root::path(format!("/sys/class/block/{name}"))) {
        let parent = link.parent()?.file_name()?.to_str()?;
        return Some(parent.to_string());
    }
    let t = name.trim_end_matches(|c: char| c.is_ascii_digit());
    Some(
        t.strip_suffix('p')
            .filter(|s| s.ends_with(|c: char| c.is_ascii_digit()))
            .unwrap_or(t)
            .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const DISKSTATS: &str = "   7       0 loop0 127 0 2946 7 0 0 0 0 0 7 7 0 0 0 0 0 0
 259       0 nvme0n1 1000 10 204800 500 2000 20 409600 900 0 1500 1400 0 0 0 0 0 0
 259       1 nvme0n1p1 10 0 100 5 0 0 0 0 0 5 5 0 0 0 0 0 0
   8       0 sda 50 0 1000 30 60 0 2000 40 0 70 70
";

    #[test]
    fn diskstats() {
        let mut v = Vec::new();
        parse_diskstats(DISKSTATS.as_bytes(), &mut v);
        assert_eq!(v.len(), 4);
        assert_eq!(v[1].name.as_str(), "nvme0n1");
        assert_eq!(v[1].sectors_read, 204800);
        assert_eq!(v[1].sectors_written, 409600);
        assert_eq!(v[1].io_ms, 1500);
        // Old kernels have only 14 fields.
        assert_eq!(v[3].sectors_written, 2000);
        assert_eq!(v[3].io_ms, 70);
    }

    #[test]
    fn mounts_keep_real_file_systems_once() {
        let t = "sysfs /sys sysfs rw 0 0
/dev/nvme0n1p2 / btrfs rw,subvol=/@ 0 0
/dev/nvme0n1p2 /home btrfs rw,subvol=/@home 0 0
/dev/nvme0n1p1 /boot/efi vfat rw 0 0
/dev/loop3 /snap/core/1 squashfs ro 0 0
tmpfs /tmp tmpfs rw 0 0
/dev/sdb1 /media/usb\\040disk ext4 rw 0 0
/dev/sdc1 /var/lib/docker ext4 rw 0 0
";
        let m = parse_mounts(t, &["/var/lib/docker*".to_string()]);
        let points: Vec<&str> = m.iter().map(|m| m.point.as_str()).collect();
        assert_eq!(points, ["/", "/boot/efi", "/media/usb disk"]);
        assert_eq!(m[0].fstype, "btrfs");
    }

    #[test]
    fn usage_and_fake_statvfs() {
        let u = parse_fake_statvfs("/ 1000 600 300\n/home 10 1 9\n", "/").unwrap();
        assert_eq!(u.total, 1000);
        assert!((u.pct() - 66.666).abs() < 0.01);
        assert!(parse_fake_statvfs("/ 1 2 3", "/x").is_none());
        assert_eq!(unescape("a\\040b\\011c"), "a b\tc");
    }

    #[test]
    fn parent_disk_by_name() {
        assert_eq!(parent_disk("/dev/nvme9n1p2").unwrap(), "nvme9n1");
        assert_eq!(parent_disk("/dev/sdz1").unwrap(), "sdz");
        assert_eq!(parent_disk("/dev/mmcblk9p1").unwrap(), "mmcblk9");
    }
}
