//! Wi-Fi details the /proc files lack (SSID, frequency, bit rates), over
//! generic netlink to nl80211. Asked on the worker thread every few seconds
//! while the network panel is visible; a few hundred bytes each way.

const NLMSG_ERROR: u16 = 2;
const NLMSG_DONE: u16 = 3;
const GENL_ID_CTRL: u16 = 0x10;
const CTRL_CMD_GETFAMILY: u8 = 3;
const CTRL_ATTR_FAMILY_ID: u16 = 1;
const CTRL_ATTR_FAMILY_NAME: u16 = 2;
const NL80211_CMD_GET_INTERFACE: u8 = 5;
const NL80211_CMD_GET_STATION: u8 = 17;
const NL80211_ATTR_IFINDEX: u16 = 3;
const NL80211_ATTR_STA_INFO: u16 = 21;
const NL80211_ATTR_WIPHY_FREQ: u16 = 38;
const NL80211_ATTR_SSID: u16 = 52;
const STA_INFO_SIGNAL: u16 = 7;
const STA_INFO_TX_BITRATE: u16 = 8;
const STA_INFO_RX_BITRATE: u16 = 14;
const RATE_INFO_BITRATE: u16 = 1;
const RATE_INFO_BITRATE32: u16 = 5;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    pub ssid: String,
    pub freq_mhz: u32,
    pub signal_dbm: Option<i32>,
    /// Bit rates in 100 kbit/s.
    pub tx_rate: u32,
    pub rx_rate: u32,
}

/// Attributes (type, payload) of a netlink attribute stream.
pub fn attrs(mut b: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    std::iter::from_fn(move || {
        if b.len() < 4 {
            return None;
        }
        let len = u16::from_ne_bytes([b[0], b[1]]) as usize;
        let ty = u16::from_ne_bytes([b[2], b[3]]) & 0x3fff;
        if len < 4 || len > b.len() {
            return None;
        }
        let payload = &b[4..len];
        let next = (len + 3) & !3;
        b = if next >= b.len() { &[] } else { &b[next..] };
        Some((ty, payload))
    })
}

fn u32_of(p: &[u8]) -> u32 {
    match p.len() {
        n if n >= 4 => u32::from_ne_bytes([p[0], p[1], p[2], p[3]]),
        n if n >= 2 => u16::from_ne_bytes([p[0], p[1]]) as u32,
        1 => p[0] as u32,
        _ => 0,
    }
}

fn rate(p: &[u8]) -> u32 {
    let mut r16 = 0;
    let mut r32 = 0;
    for (t, v) in attrs(p) {
        match t {
            RATE_INFO_BITRATE => r16 = u32_of(v),
            RATE_INFO_BITRATE32 => r32 = u32_of(v),
            _ => {}
        }
    }
    if r32 > 0 {
        r32
    } else {
        r16
    }
}

/// The genetlink payload (after the 4-byte genl header) of a GET_STATION
/// answer into `link`.
pub fn parse_station(payload: &[u8], link: &mut Link) {
    for (t, v) in attrs(payload) {
        if t != NL80211_ATTR_STA_INFO {
            continue;
        }
        for (t, v) in attrs(v) {
            match t {
                STA_INFO_SIGNAL if !v.is_empty() => link.signal_dbm = Some(v[0] as i8 as i32),
                STA_INFO_TX_BITRATE => link.tx_rate = rate(v),
                STA_INFO_RX_BITRATE => link.rx_rate = rate(v),
                _ => {}
            }
        }
    }
}

pub fn parse_interface(payload: &[u8], link: &mut Link) {
    for (t, v) in attrs(payload) {
        match t {
            NL80211_ATTR_SSID => link.ssid = String::from_utf8_lossy(v).into_owned(),
            NL80211_ATTR_WIPHY_FREQ => link.freq_mhz = u32_of(v),
            _ => {}
        }
    }
}

/// Append one attribute (aligned).
pub fn put_attr(buf: &mut Vec<u8>, ty: u16, data: &[u8]) {
    let len = 4 + data.len();
    buf.extend_from_slice(&(len as u16).to_ne_bytes());
    buf.extend_from_slice(&ty.to_ne_bytes());
    buf.extend_from_slice(data);
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

fn message(family: u16, flags: u16, seq: u32, cmd: u8, attrs: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(20 + attrs.len());
    let len = (20 + attrs.len()) as u32;
    m.extend_from_slice(&len.to_ne_bytes());
    m.extend_from_slice(&family.to_ne_bytes());
    m.extend_from_slice(&flags.to_ne_bytes());
    m.extend_from_slice(&seq.to_ne_bytes());
    m.extend_from_slice(&0u32.to_ne_bytes());
    m.extend_from_slice(&[cmd, 1, 0, 0]);
    m.extend_from_slice(attrs);
    m
}

/// Netlink messages of a receive buffer: (type, genl payload).
pub fn messages(mut b: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    std::iter::from_fn(move || {
        if b.len() < 16 {
            return None;
        }
        let len = u32::from_ne_bytes([b[0], b[1], b[2], b[3]]) as usize;
        let ty = u16::from_ne_bytes([b[4], b[5]]);
        if len < 16 || len > b.len() {
            return None;
        }
        let body = &b[16..len];
        let payload = if body.len() >= 4 { &body[4..] } else { &[][..] };
        let next = (len + 3) & !3;
        b = if next >= b.len() { &[] } else { &b[next..] };
        Some((ty, payload))
    })
}

struct Sock(i32);

impl Drop for Sock {
    fn drop(&mut self) {
        unsafe { libc::close(self.0) };
    }
}

impl Sock {
    fn open() -> Option<Sock> {
        let fd = unsafe {
            libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_RAW | libc::SOCK_CLOEXEC,
                libc::NETLINK_GENERIC,
            )
        };
        if fd < 0 {
            return None;
        }
        let tv = libc::timeval {
            tv_sec: 1,
            tv_usec: 0,
        };
        unsafe {
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_RCVTIMEO,
                &tv as *const _ as *const libc::c_void,
                std::mem::size_of::<libc::timeval>() as u32,
            )
        };
        Some(Sock(fd))
    }

    /// Send a request and collect every answer until DONE (or the single
    /// answer of a non-dump request).
    fn ask(&self, msg: &[u8], dump: bool, mut each: impl FnMut(&[u8])) -> bool {
        let mut sa: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
        sa.nl_family = libc::AF_NETLINK as u16;
        let sent = unsafe {
            libc::sendto(
                self.0,
                msg.as_ptr() as *const libc::c_void,
                msg.len(),
                0,
                &sa as *const _ as *const libc::sockaddr,
                std::mem::size_of::<libc::sockaddr_nl>() as u32,
            )
        };
        if sent < 0 {
            return false;
        }
        let mut buf = vec![0u8; 16384];
        loop {
            let n =
                unsafe { libc::recv(self.0, buf.as_mut_ptr() as *mut libc::c_void, buf.len(), 0) };
            if n <= 0 {
                return false;
            }
            for (ty, payload) in messages(&buf[..n as usize]) {
                match ty {
                    NLMSG_DONE => return true,
                    NLMSG_ERROR => return false,
                    _ => each(payload),
                }
            }
            if !dump {
                return true;
            }
        }
    }
}

/// SSID, frequency, signal and bit rates of a Wi-Fi interface.
pub fn link(ifname: &str) -> Option<Link> {
    let c = std::ffi::CString::new(ifname).ok()?;
    let ifindex = unsafe { libc::if_nametoindex(c.as_ptr()) };
    if ifindex == 0 {
        return None;
    }
    let s = Sock::open()?;
    let mut a = Vec::new();
    put_attr(&mut a, CTRL_ATTR_FAMILY_NAME, b"nl80211\0");
    let mut family = 0u16;
    s.ask(
        &message(
            GENL_ID_CTRL,
            libc::NLM_F_REQUEST as u16,
            1,
            CTRL_CMD_GETFAMILY,
            &a,
        ),
        false,
        |p| {
            for (t, v) in attrs(p) {
                if t == CTRL_ATTR_FAMILY_ID {
                    family = u32_of(v) as u16;
                }
            }
        },
    );
    if family == 0 {
        return None;
    }
    let mut a = Vec::new();
    put_attr(&mut a, NL80211_ATTR_IFINDEX, &ifindex.to_ne_bytes());
    let mut l = Link::default();
    let req = libc::NLM_F_REQUEST as u16;
    s.ask(
        &message(family, req, 2, NL80211_CMD_GET_INTERFACE, &a),
        false,
        |p| parse_interface(p, &mut l),
    );
    s.ask(
        &message(
            family,
            req | libc::NLM_F_DUMP as u16,
            3,
            NL80211_CMD_GET_STATION,
            &a,
        ),
        true,
        |p| parse_station(p, &mut l),
    );
    (!l.ssid.is_empty() || l.signal_dbm.is_some()).then_some(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn station_and_interface_answers() {
        // A GET_STATION answer: STA_INFO { SIGNAL -52, TX { BITRATE32 8667 },
        // RX { BITRATE 2400 } }.
        let mut tx = Vec::new();
        put_attr(&mut tx, RATE_INFO_BITRATE32, &8667u32.to_ne_bytes());
        let mut rx = Vec::new();
        put_attr(&mut rx, RATE_INFO_BITRATE, &2400u16.to_ne_bytes());
        let mut info = Vec::new();
        put_attr(&mut info, STA_INFO_SIGNAL, &[(-52i8) as u8]);
        put_attr(&mut info, STA_INFO_TX_BITRATE, &tx);
        put_attr(&mut info, STA_INFO_RX_BITRATE, &rx);
        let mut payload = Vec::new();
        put_attr(&mut payload, NL80211_ATTR_IFINDEX, &3u32.to_ne_bytes());
        put_attr(&mut payload, NL80211_ATTR_STA_INFO, &info);
        let mut l = Link::default();
        parse_station(&payload, &mut l);
        assert_eq!(l.signal_dbm, Some(-52));
        assert_eq!(l.tx_rate, 8667);
        assert_eq!(l.rx_rate, 2400);

        let mut p = Vec::new();
        put_attr(&mut p, NL80211_ATTR_SSID, b"Mainframe-5G");
        put_attr(&mut p, NL80211_ATTR_WIPHY_FREQ, &5180u32.to_ne_bytes());
        parse_interface(&p, &mut l);
        assert_eq!(l.ssid, "Mainframe-5G");
        assert_eq!(l.freq_mhz, 5180);

        // Wrapped in netlink messages.
        let m = message(28, 0, 1, NL80211_CMD_GET_INTERFACE, &p);
        let all: Vec<_> = messages(&m).collect();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].0, 28);
        assert_eq!(all[0].1, &p[..]);
    }

    #[test]
    fn broken_attributes_stop_cleanly() {
        assert_eq!(attrs(&[200, 0, 1, 0, 9]).count(), 0);
        assert_eq!(attrs(&[]).count(), 0);
    }
}
