//! Network: byte counters from /proc/net/dev, Wi-Fi link quality from
//! /proc/net/wireless, and the addresses (IPv4 through getifaddrs, IPv6
//! from /proc/net/if_inet6), read on the worker thread.
use super::parse::{f64_of, fields, lines, u64_of, Name};
use super::root;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct IfStat {
    pub name: Name,
    pub rx: u64,
    pub tx: u64,
}

pub fn parse_net_dev(buf: &[u8], out: &mut Vec<IfStat>) {
    out.clear();
    for line in lines(buf) {
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            continue;
        };
        let name = super::parse::trim(&line[..colon]);
        if name.contains(&b'|') || name.is_empty() {
            continue;
        }
        let mut it = fields(&line[colon + 1..]).map(|f| u64_of(f).unwrap_or(0));
        let rx = it.next().unwrap_or(0);
        let tx = it.nth(7).unwrap_or(0);
        out.push(IfStat {
            name: Name::new(name),
            rx,
            tx,
        });
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wireless {
    pub name: Name,
    /// Link quality (driver scale, usually of 70).
    pub link: f32,
    /// Signal level in dBm.
    pub level: f32,
}

pub fn parse_wireless(buf: &[u8], out: &mut Vec<Wireless>) {
    out.clear();
    for line in lines(buf) {
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            continue;
        };
        let name = super::parse::trim(&line[..colon]);
        if name.contains(&b'|') {
            continue;
        }
        let mut it = fields(&line[colon + 1..]);
        let _status = it.next();
        let link = it.next().and_then(f64_of).unwrap_or(0.0) as f32;
        let level = it.next().and_then(f64_of).unwrap_or(0.0) as f32;
        out.push(Wireless {
            name: Name::new(name),
            link,
            level,
        });
    }
}

/// The signal as a 0..=100 share: -90 dBm is 0, -30 dBm is 100.
pub fn signal_pct(dbm: f32) -> f32 {
    ((dbm + 90.0) * 100.0 / 60.0).clamp(0.0, 100.0)
}

/// Interfaces hidden by default: loopback and the virtual links of
/// containers and VMs.
pub const DEFAULT_IGNORE: &[&str] = &["lo", "veth*", "br-*", "docker*", "virbr*", "vnet*"];

pub fn operstate(name: &str) -> Option<String> {
    super::rd::read_trim(root::path(format!("/sys/class/net/{name}/operstate")))
}

pub fn is_wireless(name: &str) -> bool {
    root::path(format!("/sys/class/net/{name}/wireless")).exists()
        || root::path(format!("/sys/class/net/{name}/phy80211")).exists()
}

/// (interface, address/prefix) for global IPv6 addresses.
pub fn parse_if_inet6(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 6 || f[0].len() != 32 {
            continue;
        }
        // Scope 00 is global; skip link-local (20) and loopback (10).
        if f[3] != "00" {
            continue;
        }
        let Ok(prefix) = u8::from_str_radix(f[2], 16) else {
            continue;
        };
        let mut groups = [0u16; 8];
        for (i, g) in groups.iter_mut().enumerate() {
            *g = u16::from_str_radix(&f[0][i * 4..i * 4 + 4], 16).unwrap_or(0);
        }
        let addr = std::net::Ipv6Addr::from(groups);
        out.push((f[5].to_string(), format!("{addr}/{prefix}")));
    }
    out
}

/// (interface, address/prefix) for IPv4. With a fake root they come from
/// its `ipv4` file ("IFACE ADDR/PREFIX" lines).
pub fn ipv4_addrs() -> Vec<(String, String)> {
    if root::fake() {
        let t = std::fs::read_to_string(root::path("/ipv4")).unwrap_or_default();
        return t
            .lines()
            .filter_map(|l| {
                let (a, b) = l.split_once(' ')?;
                Some((a.to_string(), b.trim().to_string()))
            })
            .collect();
    }
    let mut out = Vec::new();
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return out;
    }
    let mut p = head;
    while !p.is_null() {
        let ifa = unsafe { &*p };
        p = ifa.ifa_next;
        if ifa.ifa_addr.is_null() || unsafe { (*ifa.ifa_addr).sa_family } as i32 != libc::AF_INET {
            continue;
        }
        let name = unsafe { std::ffi::CStr::from_ptr(ifa.ifa_name) }
            .to_string_lossy()
            .into_owned();
        let sin = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
        let addr = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
        let prefix = if ifa.ifa_netmask.is_null() {
            32
        } else {
            let m = unsafe { &*(ifa.ifa_netmask as *const libc::sockaddr_in) };
            u32::from_be(m.sin_addr.s_addr).count_ones()
        };
        out.push((name, format!("{addr}/{prefix}")));
    }
    unsafe { libc::freeifaddrs(head) };
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NET_DEV: &str = "Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 5688162719 7520350    0    0    0     0          0         0 5688162719 7520350    0    0    0     0       0          0
  eth0: 1000 10 0 0 0 0 0 0 2000 20 0 0 0 0 0 0
wlan0:123456789 1 0 0 0 0 0 0 987654321 1 0 0 0 0 0 0
";

    #[test]
    fn net_dev() {
        let mut v = Vec::new();
        parse_net_dev(NET_DEV.as_bytes(), &mut v);
        assert_eq!(v.len(), 3);
        assert_eq!(v[1].name.as_str(), "eth0");
        assert_eq!((v[1].rx, v[1].tx), (1000, 2000));
        // No space after the colon on big counters.
        assert_eq!(v[2].name.as_str(), "wlan0");
        assert_eq!((v[2].rx, v[2].tx), (123456789, 987654321));
    }

    #[test]
    fn wireless() {
        let t = "Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE
 face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22
wlp0s20f3: 0000   54.  -56.  -256        0      0      0      0 564530        0
";
        let mut v = Vec::new();
        parse_wireless(t.as_bytes(), &mut v);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name.as_str(), "wlp0s20f3");
        assert_eq!(v[0].link, 54.0);
        assert_eq!(v[0].level, -56.0);
        assert!((signal_pct(-56.0) - 56.67).abs() < 0.1);
        assert_eq!(signal_pct(-100.0), 0.0);
    }

    #[test]
    fn if_inet6() {
        let t = "fe800000000000000000000000000001 02 40 20 80 wlan0
20010db8000000000000000000000042 02 40 00 00 wlan0
00000000000000000000000000000001 01 80 10 80 lo
";
        let v = parse_if_inet6(t);
        assert_eq!(
            v,
            vec![("wlan0".to_string(), "2001:db8::42/64".to_string())]
        );
    }
}
