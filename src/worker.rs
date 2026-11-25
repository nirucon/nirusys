//! The one worker thread: everything that may be slow or needs another
//! program. The main thread never waits for it; it reads the latest
//! results from [`Slow`] when the worker wakes it. Programs run with a
//! timeout and are killed after it.
use crate::birth::{self, Witness};
use crate::sys::{disk, gpu, hwmon, net, nl80211, root, services, tailscale, updates};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Panel bits for [`Shared::visible`].
pub const V_DISKS: u32 = 1 << 2;
pub const V_NET: u32 = 1 << 3;
pub const V_GPU: u32 = 1 << 4;
pub const V_SENSORS: u32 = 1 << 5;
pub const V_BATTERY: u32 = 1 << 6;
pub const V_SYSTEM: u32 = 1 << 8;
/// Failed services are wanted for an alert even while hidden.
pub const V_SERVICES_ALERT: u32 = 1 << 16;

#[derive(Clone, Debug, Default)]
pub struct FsInfo {
    pub mount: disk::Mount,
    pub usage: Option<disk::Usage>,
    pub disk: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Slow {
    pub birth: Option<Witness>,
    pub birth_all: Vec<Witness>,
    pub birth_done: bool,
    pub nirux_version: Option<String>,
    pub nirux_updated: Option<i64>,
    pub gpu_names: Vec<(u16, u16, String)>,
    pub filesystems: Vec<FsInfo>,
    pub fs_done: bool,
    pub addrs: Vec<(String, String)>,
    pub wifi: Vec<(String, nl80211::Link)>,
    pub tailscale: Option<tailscale::Status>,
    pub tailscale_state: &'static str,
    pub init: &'static str,
    pub failed: Option<Vec<String>>,
    pub updates: Option<(u32, i64)>,
    pub nvidia: Vec<gpu::Nvidia>,
    pub smart: Vec<(String, String)>,
    pub smart_note: Option<String>,
    /// (sensor index, value) of the slow sensors.
    pub slow_sensors: Vec<(usize, Option<f64>)>,
    pub bats: Vec<crate::sys::power::Battery>,
    pub on_ac: Option<bool>,
    pub gen: u64,
}

pub enum Cmd {
    Notify {
        title: String,
        body: String,
        critical: bool,
    },
    /// Do the jobs of a panel that just became visible now.
    Refresh,
    Quit,
}

pub struct Setup {
    pub wireless: Vec<String>,
    pub disks: Vec<String>,
    pub gpu_ids: Vec<(u16, u16)>,
    pub nvidia: bool,
    pub slow_sensors: Vec<(usize, hwmon::Sensor)>,
    /// The CPU temperature's index, when it is among the slow sensors.
    pub cpu_temp: Option<usize>,
    pub supplies: Vec<crate::sys::power::Supply>,
    pub mains: Vec<std::path::PathBuf>,
    pub fs_ignore: Vec<String>,
}

pub struct Shared {
    pub slow: Mutex<Slow>,
    pub visible: AtomicU32,
}

pub struct Handle {
    pub shared: Arc<Shared>,
    pub tx: Sender<Cmd>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Handle {
    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub fn which(p: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|d| d.join(p).is_file()))
}

/// Run a program and return its standard output, or None when it failed
/// to start, exited with an error (unless `any_status`) or ran out of
/// time (it is killed then).
pub fn run(
    prog: &str,
    args: &[&str],
    timeout: Duration,
    any_status: bool,
) -> Option<(String, i32)> {
    let mut child = Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let fd = out.as_raw_fd();
    unsafe {
        let fl = libc::fcntl(fd, libc::F_GETFL);
        libc::fcntl(fd, libc::F_SETFL, fl | libc::O_NONBLOCK);
    }
    let deadline = Instant::now() + timeout;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        loop {
            match out.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                Err(_) => break,
            }
            if buf.len() > 4 << 20 {
                break;
            }
        }
        match child.try_wait() {
            Ok(Some(st)) => {
                while let Ok(n) = out.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                let code = st.code().unwrap_or(-1);
                if !st.success() && !any_status {
                    return None;
                }
                return Some((String::from_utf8_lossy(&buf).into_owned(), code));
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

struct Job {
    next: Instant,
}

impl Job {
    fn due(&self, now: Instant) -> bool {
        now >= self.next
    }
}

pub fn spawn(setup: Setup, wake: Box<dyn Fn() + Send>) -> Handle {
    let shared = Arc::new(Shared {
        slow: Mutex::new(Slow::default()),
        visible: AtomicU32::new(u32::MAX),
    });
    let (tx, rx) = std::sync::mpsc::channel();
    let s = shared.clone();
    let thread = std::thread::Builder::new()
        .name("nirusys-worker".into())
        .stack_size(256 * 1024)
        .spawn(move || main(setup, s, rx, wake))
        .ok();
    Handle { shared, tx, thread }
}

fn publish(shared: &Shared, wake: &dyn Fn(), f: impl FnOnce(&mut Slow)) {
    if let Ok(mut s) = shared.slow.lock() {
        f(&mut s);
        s.gen += 1;
    }
    wake();
}

/// The SMART line of NIRUX's weekly checkup report (readable by anyone).
pub fn checkup_smart(report: &str) -> Option<String> {
    report.lines().find_map(|l| {
        let t = l.trim_start_matches(['⚠', ' ']);
        t.strip_prefix("SMART").map(|r| r.trim().to_string())
    })
}

/// smartctl's JSON health answer: Some(true) for PASSED.
pub fn parse_smart_json(t: &str) -> Option<bool> {
    let v: serde_json::Value = serde_json::from_str(t).ok()?;
    v.get("smart_status")?.get("passed")?.as_bool()
}

fn main(mut setup: Setup, shared: Arc<Shared>, rx: Receiver<Cmd>, wake: Box<dyn Fn() + Send>) {
    let wake: &dyn Fn() = &*wake;
    let now = Instant::now();
    let soon = now;
    let mut fs_job = Job { next: soon };
    let mut addr_job = Job { next: soon };
    let mut wifi_job = Job { next: soon };
    let mut ts_job = Job { next: soon };
    let mut svc_job = Job { next: soon };
    let mut upd_job = Job { next: soon };
    let mut nv_job = Job { next: soon };
    let mut smart_job = Job {
        next: now + Duration::from_secs(3),
    };
    let mut sensor_job = Job { next: soon };
    let mut bat_job = Job { next: soon };
    let have_ts = which("tailscale");
    let have_smartctl = which("smartctl");
    let mut smart_ok = have_smartctl;
    let init: &'static str = if services::has_systemd() {
        "systemd"
    } else if services::runit_dir().is_some() {
        "runit"
    } else {
        "unknown"
    };

    // The facts that are read once.
    {
        let v = crate::sys::info::nirux_version();
        let u = crate::sys::info::nirux_last_update();
        publish(&shared, wake, |s| {
            s.nirux_version = v;
            s.nirux_updated = u;
            s.init = init;
            s.tailscale_state = if have_ts { "" } else { "not installed" };
        });
    }
    let mut once_done = false;

    loop {
        let now = Instant::now();
        let vis = shared.visible.load(Ordering::Relaxed);
        let net_v = vis & V_NET != 0;

        if fs_job.due(now) {
            fs_job.next = now + Duration::from_secs(15);
            let text = std::fs::read_to_string(root::path("/proc/self/mounts")).unwrap_or_default();
            let fss: Vec<FsInfo> = disk::parse_mounts(&text, &setup.fs_ignore)
                .into_iter()
                .map(|m| FsInfo {
                    usage: disk::statvfs(&m.point),
                    disk: disk::parent_disk(&m.device),
                    mount: m,
                })
                .collect();
            publish(&shared, wake, |s| {
                s.filesystems = fss;
                s.fs_done = true;
            });
        }
        if !setup.slow_sensors.is_empty() && sensor_job.due(now) {
            sensor_job.next = now + Duration::from_secs(10);
            // All of them while a panel shows them; otherwise only a CPU
            // temperature that has to come from here (ACPI), for the
            // history and the alert.
            let all = vis & (V_SENSORS | V_DISKS) != 0;
            let cpu = setup.cpu_temp;
            let vals: Vec<(usize, Option<f64>)> = setup
                .slow_sensors
                .iter_mut()
                .filter(|(i, _)| all || Some(*i) == cpu)
                .map(|(i, s)| (*i, s.read()))
                .collect();
            if !vals.is_empty() {
                publish(&shared, wake, |s| {
                    for (i, v) in vals {
                        match s.slow_sensors.iter_mut().find(|(k, _)| *k == i) {
                            Some(e) => e.1 = v,
                            None => s.slow_sensors.push((i, v)),
                        }
                    }
                });
            }
        }
        let have_power = !setup.supplies.is_empty() || !setup.mains.is_empty();
        if have_power && bat_job.due(now) {
            // Every 10 s while shown, every minute for the history
            // otherwise: on most laptops each read is an ACPI evaluation.
            bat_job.next = now + Duration::from_secs(if vis & V_BATTERY != 0 { 10 } else { 60 });
            let bats: Vec<crate::sys::power::Battery> = setup
                .supplies
                .iter_mut()
                .map(|s| {
                    let mut b = crate::sys::power::Battery::default();
                    s.read(&mut b);
                    b
                })
                .collect();
            let ac = (!setup.mains.is_empty()).then(|| {
                setup
                    .mains
                    .iter()
                    .any(|p| crate::sys::rd::read_num(p) == Some(1))
            });
            publish(&shared, wake, |s| {
                s.bats = bats;
                s.on_ac = ac;
            });
        }
        if !once_done {
            once_done = true;
            // Birth date and GPU names: read once, after the first
            // results above are out.
            let ws = birth::witnesses();
            let best = birth::choose(&ws, crate::sys::info::now());
            let names: Vec<(u16, u16, String)> = if setup.gpu_ids.is_empty() {
                Vec::new()
            } else {
                let ids = gpu::pci_ids_text().unwrap_or_default();
                setup
                    .gpu_ids
                    .iter()
                    .filter_map(|&(v, d)| Some((v, d, gpu::pci_name(&ids, v, d)?)))
                    .collect()
            };
            publish(&shared, wake, |s| {
                s.birth = best;
                s.birth_all = ws;
                s.birth_done = true;
                s.gpu_names = names;
            });
        }
        if net_v && addr_job.due(now) {
            addr_job.next = now + Duration::from_secs(30);
            let mut a = net::ipv4_addrs();
            let v6 = std::fs::read_to_string(root::path("/proc/net/if_inet6")).unwrap_or_default();
            a.extend(net::parse_if_inet6(&v6));
            publish(&shared, wake, |s| s.addrs = a);
        }
        if net_v && !setup.wireless.is_empty() && wifi_job.due(now) {
            wifi_job.next = now + Duration::from_secs(5);
            let links: Vec<(String, nl80211::Link)> = if root::fake() {
                fake_wifi()
            } else {
                setup
                    .wireless
                    .iter()
                    .filter_map(|n| Some((n.clone(), nl80211::link(n)?)))
                    .collect()
            };
            publish(&shared, wake, |s| s.wifi = links);
        }
        if net_v && have_ts && ts_job.due(now) {
            ts_job.next = now + Duration::from_secs(60);
            let st = run(
                "tailscale",
                &["status", "--json"],
                Duration::from_secs(5),
                true,
            )
            .and_then(|(o, _)| tailscale::parse(&o));
            publish(&shared, wake, |s| {
                s.tailscale_state = if st.is_some() { "" } else { "no answer" };
                s.tailscale = st;
            });
        }
        if vis & (V_SYSTEM | V_SERVICES_ALERT) != 0 && svc_job.due(now) {
            svc_job.next = now + Duration::from_secs(60);
            let failed = match init {
                "systemd" => run(
                    "systemctl",
                    &["--failed", "--no-legend", "--plain"],
                    Duration::from_secs(5),
                    true,
                )
                .map(|(o, _)| services::parse_systemctl_failed(&o)),
                "runit" => services::runit_dir().map(|d| services::runit_down(&d)),
                _ => None,
            };
            publish(&shared, wake, |s| s.failed = failed);
        }
        if vis & V_SYSTEM != 0 && upd_job.due(now) {
            upd_job.next = now + Duration::from_secs(60);
            let u = updates::read();
            let nu = crate::sys::info::nirux_last_update();
            publish(&shared, wake, |s| {
                s.updates = u;
                s.nirux_updated = nu;
            });
        }
        if vis & V_GPU != 0 && setup.nvidia && nv_job.due(now) {
            nv_job.next = now + Duration::from_secs(5);
            let v = run(
                "nvidia-smi",
                &[gpu::NVIDIA_QUERY, "--format=csv,noheader,nounits"],
                Duration::from_secs(4),
                false,
            )
            .map(|(o, _)| gpu::parse_nvidia_csv(&o))
            .unwrap_or_default();
            publish(&shared, wake, |s| s.nvidia = v);
        }
        if vis & V_DISKS != 0 && smart_job.due(now) {
            smart_job.next = now + Duration::from_secs(1800);
            let mut res = Vec::new();
            if smart_ok && !root::fake() {
                for d in &setup.disks {
                    let dev = format!("/dev/{d}");
                    match run(
                        "smartctl",
                        &["-H", "-j", &dev],
                        Duration::from_secs(10),
                        true,
                    ) {
                        // Bits 1 and 2: the device could not be opened
                        // (normally: no root). Then stop asking.
                        Some((o, code)) if code & 0b110 == 0 => {
                            if let Some(p) = parse_smart_json(&o) {
                                res.push((d.clone(), if p { "ok" } else { "FAILING" }.to_string()));
                            }
                        }
                        _ => {
                            smart_ok = false;
                            break;
                        }
                    }
                }
            }
            let note = std::fs::read_to_string(root::path("/var/lib/nirux/checkup/latest"))
                .ok()
                .and_then(|r| checkup_smart(&r));
            publish(&shared, wake, |s| {
                s.smart = res;
                s.smart_note = note;
            });
        }

        // Sleep until the next due job or a command.
        // Only jobs that can run now count: an idle job's old due time
        // would otherwise wake the worker over and over. A panel that
        // becomes visible sends Refresh.
        let vis = shared.visible.load(Ordering::Relaxed);
        let net_v = vis & V_NET != 0;
        let active = [
            (true, fs_job.next),
            (net_v, addr_job.next),
            (net_v && !setup.wireless.is_empty(), wifi_job.next),
            (net_v && have_ts, ts_job.next),
            (vis & (V_SYSTEM | V_SERVICES_ALERT) != 0, svc_job.next),
            (vis & V_SYSTEM != 0, upd_job.next),
            (vis & V_GPU != 0 && setup.nvidia, nv_job.next),
            (vis & V_DISKS != 0, smart_job.next),
            (!setup.slow_sensors.is_empty(), sensor_job.next),
            (
                !setup.supplies.is_empty() || !setup.mains.is_empty(),
                bat_job.next,
            ),
        ];
        let next = active
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, t)| *t)
            .min()
            .unwrap_or(now + Duration::from_secs(60))
            .min(now + Duration::from_secs(60));
        let wait = next
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(50));
        match rx.recv_timeout(wait) {
            Ok(Cmd::Quit) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(Cmd::Notify {
                title,
                body,
                critical,
            }) => {
                if let Some((p, a)) = crate::alerts::notify_command(&title, &body, critical) {
                    let a: Vec<&str> = a.iter().map(String::as_str).collect();
                    let _ = run(&p, &a, Duration::from_secs(5), true);
                }
            }
            Ok(Cmd::Refresh) => {
                let n = Instant::now();
                for j in [
                    &mut addr_job,
                    &mut wifi_job,
                    &mut svc_job,
                    &mut upd_job,
                    &mut nv_job,
                    &mut bat_job,
                ] {
                    j.next = j.next.min(n);
                }
                if ts_job.next > n + Duration::from_secs(5) {
                    ts_job.next = n;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// With a fake root: `wifi` lines "IFACE SSID FREQ SIGNAL TX RX".
fn fake_wifi() -> Vec<(String, nl80211::Link)> {
    let t = std::fs::read_to_string(root::path("/wifi")).unwrap_or_default();
    t.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() >= 6).then(|| {
                (
                    f[0].to_string(),
                    nl80211::Link {
                        ssid: f[1].to_string(),
                        freq_mhz: f[2].parse().unwrap_or(0),
                        signal_dbm: f[3].parse().ok(),
                        tx_rate: f[4].parse().unwrap_or(0),
                        rx_rate: f[5].parse().unwrap_or(0),
                    },
                )
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkup_and_smart_answers() {
        let r = "NIRUX checkup: host · 2026-11-23 07:00 · OK\nDisk space       / 41 %\nSMART            OK (2 drives)\n";
        assert_eq!(checkup_smart(r).unwrap(), "OK (2 drives)");
        let w = "NIRUX checkup: host · 2026-11-23 07:00 · 1 warning\n⚠ SMART          nvme0 47 bad sectors\n";
        assert_eq!(checkup_smart(w).unwrap(), "nvme0 47 bad sectors");
        assert_eq!(
            parse_smart_json(r#"{"smart_status":{"passed":true}}"#),
            Some(true)
        );
        assert_eq!(parse_smart_json(r#"{"smartctl":{"exit_status":2}}"#), None);
    }

    #[test]
    fn programs_run_with_a_timeout() {
        let (o, code) = run(
            "sh",
            &["-c", "echo hi; exit 3"],
            Duration::from_secs(5),
            true,
        )
        .unwrap();
        assert_eq!((o.as_str(), code), ("hi\n", 3));
        assert!(run("sh", &["-c", "exit 1"], Duration::from_secs(5), false).is_none());
        let t = Instant::now();
        assert!(run("sleep", &["5"], Duration::from_millis(200), true).is_none());
        assert!(t.elapsed() < Duration::from_secs(2));
        // Output larger than a pipe buffer does not block.
        let (o, _) = run(
            "sh",
            &["-c", "head -c 200000 /dev/zero | tr '\\0' x"],
            Duration::from_secs(5),
            true,
        )
        .unwrap();
        assert_eq!(o.len(), 200000);
    }
}
