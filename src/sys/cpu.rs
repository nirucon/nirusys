//! CPU: /proc/stat (per-core times, context switches, interrupts),
//! cpufreq per core, the governor and the model name.
use super::parse::{fields, lines, u64_of};
use super::rd::PFile;
use super::root;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Times {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
}

impl Times {
    pub fn total(&self) -> u64 {
        self.user
            + self.nice
            + self.system
            + self.idle
            + self.iowait
            + self.irq
            + self.softirq
            + self.steal
    }
}

/// Shares of one interval, 0..=100 each.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub busy: f32,
    pub user: f32,
    pub system: f32,
    pub iowait: f32,
    pub steal: f32,
    pub irq: f32,
}

pub fn usage(a: &Times, b: &Times) -> Usage {
    let dt = b.total().saturating_sub(a.total());
    if dt == 0 {
        return Usage::default();
    }
    let p = |x: u64, y: u64| (y.saturating_sub(x) as f64 * 100.0 / dt as f64) as f32;
    let idle = p(a.idle, b.idle);
    let iowait = p(a.iowait, b.iowait);
    Usage {
        busy: (100.0 - idle - iowait).clamp(0.0, 100.0),
        user: p(a.user + a.nice, b.user + b.nice),
        system: p(a.system, b.system),
        iowait,
        steal: p(a.steal, b.steal),
        irq: p(a.irq + a.softirq, b.irq + b.softirq),
    }
}

#[derive(Clone, Debug, Default)]
pub struct Stat {
    pub total: Times,
    /// Indexed by CPU number; offline CPUs keep zeros.
    pub cores: Vec<Times>,
    pub ncores: usize,
    pub ctxt: u64,
    pub intr: u64,
    pub running: u64,
    pub blocked: u64,
}

fn times(mut f: impl Iterator<Item = u64>) -> Times {
    let mut n = || f.next().unwrap_or(0);
    Times {
        user: n(),
        nice: n(),
        system: n(),
        idle: n(),
        iowait: n(),
        irq: n(),
        softirq: n(),
        steal: n(),
    }
}

/// Parse /proc/stat into `out` (its core vector is reused).
pub fn parse_stat(buf: &[u8], out: &mut Stat) -> bool {
    let mut ok = false;
    out.ncores = 0;
    for line in lines(buf) {
        let mut it = fields(line);
        let Some(key) = it.next() else { continue };
        if key == b"cpu" {
            out.total = times(it.filter_map(u64_of));
            ok = true;
        } else if let Some(n) = key.strip_prefix(b"cpu") {
            let Some(i) = u64_of(n) else { continue };
            let i = i as usize;
            if i >= 4096 {
                continue;
            }
            if out.cores.len() <= i {
                out.cores.resize(i + 1, Times::default());
            }
            out.cores[i] = times(it.filter_map(u64_of));
            out.ncores = out.ncores.max(i + 1);
        } else if key == b"ctxt" {
            out.ctxt = it.next().and_then(u64_of).unwrap_or(0);
        } else if key == b"intr" {
            out.intr = it.next().and_then(u64_of).unwrap_or(0);
        } else if key == b"procs_running" {
            out.running = it.next().and_then(u64_of).unwrap_or(0);
        } else if key == b"procs_blocked" {
            out.blocked = it.next().and_then(u64_of).unwrap_or(0);
        }
    }
    ok
}

/// The model from /proc/cpuinfo ("model name", or "Hardware"/"Model" on
/// ARM), with the usual noise taken out.
pub fn model_name(cpuinfo: &str) -> Option<String> {
    let mut found = None;
    for line in cpuinfo.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let k = k.trim();
        if k == "model name" || (found.is_none() && (k == "Hardware" || k == "Model")) {
            found = Some(v.trim().to_string());
            if k == "model name" {
                break;
            }
        }
    }
    let mut s = found?;
    for junk in [
        "(R)",
        "(TM)",
        "(tm)",
        "CPU ",
        "Processor",
        "with Radeon Graphics",
    ] {
        s = s.replace(junk, "");
    }
    if let Some(at) = s.find(" @ ") {
        s.truncate(at);
    }
    for gen in ["11th Gen ", "12th Gen ", "13th Gen ", "14th Gen "] {
        s = s.replace(gen, "");
    }
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_end_matches(['-', ' ']).to_string();
    (!s.is_empty()).then_some(s)
}

/// The kept-open per-core frequency files and the governor.
pub struct Freq {
    files: Vec<PFile>,
    governor: PFile,
}

impl Freq {
    pub fn open(ncores: usize) -> Freq {
        let files = (0..ncores)
            .map(|i| {
                PFile::with_capacity(
                    root::path(format!(
                        "/sys/devices/system/cpu/cpu{i}/cpufreq/scaling_cur_freq"
                    )),
                    64,
                )
            })
            .collect();
        Freq {
            files,
            governor: PFile::with_capacity(
                root::path("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor"),
                64,
            ),
        }
    }

    /// kHz per core into `out` (0 where unknown).
    pub fn read(&mut self, out: &mut [u32]) {
        for (f, o) in self.files.iter_mut().zip(out.iter_mut()) {
            *o = f.read_u64().unwrap_or(0) as u32;
        }
    }

    pub fn governor(&mut self, out: &mut String) {
        out.clear();
        if let Some(b) = self.governor.read() {
            if let Ok(s) = std::str::from_utf8(super::parse::trim(b)) {
                out.push_str(s);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const STAT: &str = "cpu  1000 50 400 8000 100 0 20 30 0 0
cpu0 500 25 200 4000 50 0 10 15 0 0
cpu1 500 25 200 4000 50 0 10 15 0 0
intr 123456 0 6 0
ctxt 987654
btime 1764000000
processes 4242
procs_running 3
procs_blocked 1
softirq 1 2 3
";

    #[test]
    fn parses_proc_stat() {
        let mut s = Stat::default();
        assert!(parse_stat(STAT.as_bytes(), &mut s));
        assert_eq!(s.ncores, 2);
        assert_eq!(s.total.user, 1000);
        assert_eq!(s.total.steal, 30);
        assert_eq!(s.cores[1].idle, 4000);
        assert_eq!(s.ctxt, 987654);
        assert_eq!(s.intr, 123456);
        assert_eq!(s.running, 3);
        assert_eq!(s.blocked, 1);
        assert!(!parse_stat(b"garbage\n", &mut Stat::default()));
    }

    #[test]
    fn usage_splits_the_interval() {
        let a = Times {
            user: 100,
            idle: 800,
            ..Default::default()
        };
        let b = Times {
            user: 150,
            system: 20,
            idle: 820,
            iowait: 10,
            ..Default::default()
        };
        let u = usage(&a, &b);
        assert!((u.user - 50.0).abs() < 0.01);
        assert!((u.system - 20.0).abs() < 0.01);
        assert!((u.iowait - 10.0).abs() < 0.01);
        assert!((u.busy - 70.0).abs() < 0.01);
        assert_eq!(usage(&b, &b), Usage::default());
    }

    #[test]
    fn model_names_are_tidied() {
        let i = "processor\t: 0\nmodel name\t: 11th Gen Intel(R) Core(TM) i7-1165G7 @ 2.80GHz\n";
        assert_eq!(model_name(i).unwrap(), "Intel Core i7-1165G7");
        let a = "model name\t: AMD Ryzen 7 5800U with Radeon Graphics\n";
        assert_eq!(model_name(a).unwrap(), "AMD Ryzen 7 5800U");
        assert!(model_name("nothing").is_none());
    }
}
