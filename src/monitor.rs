//! The sampler: every source, its kept-open files, the rates computed from
//! counters, and the history rings. `sample` runs once per tick on the main
//! thread; what it reads depends on which panels are visible (with the
//! window hidden only the history series are sampled). In steady state it
//! allocates nothing.
use crate::config::Config;
use crate::history::{self, Ring, Store};
use crate::sys::parse::Name;
use crate::sys::{cpu, disk, gpu, hwmon, info, mem, net, power, procs, rd::PFile, root};
use crate::worker::Slow;
use std::time::Instant;

pub const LIVE: usize = 1024;
pub const SPARK: usize = 64;

/// Which panels want their details this tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wants {
    pub cpu: bool,
    pub memory: bool,
    pub disks: bool,
    pub network: bool,
    pub gpu: bool,
    pub sensors: bool,
    pub battery: bool,
    pub processes: bool,
    pub system: bool,
}

pub struct DiskLive {
    pub name: Name,
    pub read: f32,
    pub write: f32,
    pub busy: f32,
    pub h_read: Ring,
    pub h_write: Ring,
    pub temp: Option<usize>,
    prev: Option<disk::DiskStat>,
    seen: bool,
}

pub struct IfLive {
    pub name: Name,
    pub rx: f32,
    pub tx: f32,
    pub h_rx: Ring,
    pub h_tx: Ring,
    pub wireless: bool,
    pub up: bool,
    pub total_rx: u64,
    pub total_tx: u64,
    prev: Option<(u64, u64)>,
    seen: bool,
}

pub struct GpuLive {
    pub dev: gpu::Gpu,
    pub s: gpu::Sample,
    pub h_busy: Ring,
}

pub struct ZramLive {
    pub name: String,
    pub algo: String,
    pub disksize: u64,
    pub z: mem::Zram,
    file: PFile,
}

pub struct Monitor {
    pub host: String,
    pub os: info::OsRelease,
    pub kernel: String,
    pub cpu_model: String,
    pub started: i64,
    // CPU
    stat_f: PFile,
    stat_prev: cpu::Stat,
    stat_cur: cpu::Stat,
    pub cpu: cpu::Usage,
    pub cores: Vec<cpu::Usage>,
    pub ncores: usize,
    freq: cpu::Freq,
    pub freqs: Vec<u32>,
    pub governor: String,
    pub ctxt_rate: f32,
    pub intr_rate: f32,
    pub running: u64,
    pub blocked: u64,
    pub h_cpu: Ring,
    pub h_iowait: Ring,
    pub h_cores: Vec<Ring>,
    // Memory
    meminfo_f: PFile,
    pub mem: mem::MemInfo,
    pub zram: Vec<ZramLive>,
    psi_f: [PFile; 3],
    pub psi: [Option<mem::Pressure>; 3],
    pub h_mem: Ring,
    pub h_swap: Ring,
    // Disks
    diskstats_f: PFile,
    ds: Vec<disk::DiskStat>,
    pub disks: Vec<DiskLive>,
    disk_reject: Vec<Name>,
    disk_ignore: Vec<String>,
    // Network
    netdev_f: PFile,
    nd: Vec<net::IfStat>,
    pub ifaces: Vec<IfLive>,
    if_reject: Vec<Name>,
    net_ignore: Vec<String>,
    wireless_f: PFile,
    pub wireless: Vec<net::Wireless>,
    // GPU
    pub gpus: Vec<GpuLive>,
    // Sensors
    pub sensors: Vec<hwmon::Sensor>,
    pub cpu_temp: Option<usize>,
    pub h_temp: Ring,
    // Battery (read by the worker)
    supplies: Option<(Vec<power::Supply>, Vec<std::path::PathBuf>)>,
    pub bats: Vec<power::Battery>,
    pub on_ac: Option<bool>,
    pub h_power: Ring,
    // Processes
    pub procs: procs::Procs,
    // Header
    uptime_f: PFile,
    loadavg_f: PFile,
    pub uptime: f64,
    pub load: info::Load,
    // History
    pub store: Store,
    pub samples: u64,
    /// Bumped whenever a row appears or goes (relayout).
    pub shape: u64,
    last: Option<Instant>,
    last_procs: Option<Instant>,
}

fn disk_wanted(name: &str, ignore: &[String]) -> bool {
    disk::is_real_disk(name) && !ignore.iter().any(|g| crate::sys::parse::glob(g, name))
}

impl Monitor {
    pub fn new(cfg: &Config) -> Monitor {
        let mut stat_f = PFile::with_capacity(root::path("/proc/stat"), 16384);
        let mut stat_cur = cpu::Stat::default();
        if let Some(b) = stat_f.read() {
            cpu::parse_stat(b, &mut stat_cur);
        }
        let ncores = stat_cur.ncores.max(1);
        let cpu_model = std::fs::read_to_string(root::path("/proc/cpuinfo"))
            .ok()
            .and_then(|t| cpu::model_name(&t))
            .unwrap_or_else(|| "CPU".into());
        let mut sensors = hwmon::scan(&root::path("/sys/class/hwmon"));
        let cpu_temp = hwmon::cpu_temp(&sensors);
        // Only the CPU temperature is read here (every other second); every
        // other sensor goes to the worker, read every 10 s while a panel
        // shows it: many cost an interrupt to a core, an ACPI evaluation or
        // a command to a drive.
        for (i, s) in sensors.iter_mut().enumerate() {
            if Some(i) != cpu_temp {
                s.slow = true;
            }
        }
        let (supplies, mains) = power::scan(&root::path("/sys/class/power_supply"));
        let zram = (0..8)
            .filter_map(|i| {
                let dir = root::path(format!("/sys/block/zram{i}"));
                let size = crate::sys::rd::read_num(dir.join("disksize"))?;
                (size > 0).then(|| ZramLive {
                    name: format!("zram{i}"),
                    algo: crate::sys::rd::read_trim(dir.join("comp_algorithm"))
                        .and_then(|s| mem::zram_algorithm(&s))
                        .unwrap_or_default(),
                    disksize: size as u64,
                    z: mem::Zram::default(),
                    file: PFile::with_capacity(dir.join("mm_stat"), 256),
                })
            })
            .collect();
        let gpus = gpu::Gpu::detect()
            .into_iter()
            .map(|dev| GpuLive {
                dev,
                s: gpu::Sample::default(),
                h_busy: Ring::new(LIVE),
            })
            .collect();
        let now = info::now();
        let store = if cfg.history {
            Store::open(&crate::config::state_dir().join("history.bin"), now)
        } else {
            Store::memory()
        };
        let mut m = Monitor {
            host: info::hostname(),
            os: info::os_release(),
            kernel: info::kernel(),
            cpu_model,
            started: now,
            stat_f,
            stat_prev: stat_cur.clone(),
            stat_cur,
            cpu: cpu::Usage::default(),
            cores: vec![cpu::Usage::default(); ncores],
            ncores,
            freq: cpu::Freq::open(ncores),
            freqs: vec![0; ncores],
            governor: String::with_capacity(32),
            ctxt_rate: 0.0,
            intr_rate: 0.0,
            running: 0,
            blocked: 0,
            h_cpu: Ring::new(LIVE),
            h_iowait: Ring::new(LIVE),
            h_cores: (0..ncores).map(|_| Ring::new(SPARK)).collect(),
            meminfo_f: PFile::open(root::path("/proc/meminfo")),
            mem: mem::MemInfo::default(),
            zram,
            psi_f: [
                PFile::with_capacity(root::path("/proc/pressure/cpu"), 256),
                PFile::with_capacity(root::path("/proc/pressure/memory"), 256),
                PFile::with_capacity(root::path("/proc/pressure/io"), 256),
            ],
            psi: [None; 3],
            h_mem: Ring::new(LIVE),
            h_swap: Ring::new(LIVE),
            diskstats_f: PFile::with_capacity(root::path("/proc/diskstats"), 16384),
            ds: Vec::with_capacity(64),
            disks: Vec::new(),
            disk_reject: Vec::with_capacity(64),
            disk_ignore: cfg.disk_ignore.clone(),
            netdev_f: PFile::open(root::path("/proc/net/dev")),
            nd: Vec::with_capacity(32),
            ifaces: Vec::new(),
            if_reject: Vec::with_capacity(32),
            net_ignore: cfg.net_ignore.clone(),
            wireless_f: PFile::with_capacity(root::path("/proc/net/wireless"), 1024),
            wireless: Vec::with_capacity(4),
            gpus,
            sensors,
            cpu_temp,
            h_temp: Ring::new(LIVE),
            supplies: Some((supplies, mains)),
            bats: Vec::new(),
            on_ac: None,
            h_power: Ring::new(LIVE),
            procs: procs::Procs::new(),
            uptime_f: PFile::with_capacity(root::path("/proc/uptime"), 128),
            loadavg_f: PFile::with_capacity(root::path("/proc/loadavg"), 128),
            uptime: 0.0,
            load: info::Load::default(),
            store,
            samples: 0,
            shape: 0,
            last: None,
            last_procs: None,
        };
        if let Some((s, _)) = &m.supplies {
            // Named now (the layout is stable), filled by the worker.
            m.bats = s
                .iter()
                .map(|x| power::Battery {
                    name: x.name.clone(),
                    ..Default::default()
                })
                .collect();
        }
        m.freq.governor(&mut m.governor);
        m.sample(Wants {
            cpu: true,
            memory: true,
            disks: true,
            network: true,
            gpu: true,
            sensors: true,
            battery: true,
            processes: false,
            system: true,
        });
        m
    }

    /// The slow sensors for the worker (they are left as ghosts here).
    pub fn take_slow_sensors(&mut self) -> Vec<(usize, hwmon::Sensor)> {
        hwmon::split_slow(&mut self.sensors)
    }

    /// The batteries and mains adapters for the worker.
    pub fn take_supplies(&mut self) -> (Vec<power::Supply>, Vec<std::path::PathBuf>) {
        self.supplies.take().unwrap_or_default()
    }

    /// Values from the worker.
    pub fn apply_slow(&mut self, s: &Slow) {
        if !s.bats.is_empty() {
            self.bats.clone_from(&s.bats);
        }
        if s.on_ac.is_some() {
            self.on_ac = s.on_ac;
        }
        for (i, v) in &s.slow_sensors {
            if let Some(x) = self.sensors.get_mut(*i) {
                x.value = *v;
            }
        }
    }

    pub fn cpu_temp_value(&self) -> Option<f64> {
        self.sensors.get(self.cpu_temp?)?.value
    }

    pub fn sample(&mut self, w: Wants) {
        let now = Instant::now();
        let dt = self
            .last
            .map(|t| (now - t).as_secs_f64())
            .filter(|d| *d > 0.0);
        self.last = Some(now);
        let unix = info::now();
        self.samples += 1;
        let first = dt.is_none();

        // CPU
        std::mem::swap(&mut self.stat_prev, &mut self.stat_cur);
        if let Some(b) = self.stat_f.read() {
            cpu::parse_stat(b, &mut self.stat_cur);
        }
        if !first {
            self.cpu = cpu::usage(&self.stat_prev.total, &self.stat_cur.total);
            let n = self.stat_cur.ncores.min(self.cores.len());
            for i in 0..n {
                let u = cpu::usage(&self.stat_prev.cores[i], &self.stat_cur.cores[i]);
                self.cores[i] = u;
                self.h_cores[i].push(u.busy);
            }
            let d = dt.unwrap_or(1.0) as f32;
            self.ctxt_rate = self.stat_cur.ctxt.saturating_sub(self.stat_prev.ctxt) as f32 / d;
            self.intr_rate = self.stat_cur.intr.saturating_sub(self.stat_prev.intr) as f32 / d;
            self.h_cpu.push(self.cpu.busy);
            self.h_iowait.push(self.cpu.iowait);
            self.store.add(0, self.cpu.busy, unix);
        }
        self.running = self.stat_cur.running;
        self.blocked = self.stat_cur.blocked;
        if w.cpu {
            self.freq.read(&mut self.freqs);
            if self.samples % 10 == 0 {
                self.freq.governor(&mut self.governor);
            }
        }

        // Memory
        if let Some(b) = self.meminfo_f.read() {
            mem::parse_meminfo(b, &mut self.mem);
        }
        self.h_mem.push(self.mem.used_pct());
        self.h_swap.push(self.mem.swap_pct());
        self.store.add(1, self.mem.used_pct(), unix);
        self.store.add(2, self.mem.swap_pct(), unix);
        if w.memory || self.samples % 5 == 1 {
            for z in &mut self.zram {
                if let Some(v) = z.file.read().and_then(mem::parse_mm_stat) {
                    z.z = v;
                }
            }
            for i in 0..3 {
                self.psi[i] = self.psi_f[i].read().and_then(mem::parse_pressure);
            }
        }

        // Disks
        if let Some(b) = self.diskstats_f.read() {
            disk::parse_diskstats(b, &mut self.ds);
        }
        for d in &mut self.disks {
            d.seen = false;
        }
        let (mut rsum, mut wsum) = (0f32, 0f32);
        for s in &self.ds {
            let pos = self.disks.iter().position(|d| d.name == s.name);
            let i = match pos {
                Some(i) => i,
                None => {
                    if self.disk_reject.contains(&s.name) {
                        continue;
                    }
                    if !disk_wanted(s.name.as_str(), &self.disk_ignore) {
                        self.disk_reject.push(s.name);
                        continue;
                    }
                    self.disks.push(DiskLive {
                        name: s.name,
                        read: 0.0,
                        write: 0.0,
                        busy: 0.0,
                        h_read: Ring::new(LIVE),
                        h_write: Ring::new(LIVE),
                        temp: hwmon::disk_temp(&self.sensors, s.name.as_str()),
                        prev: None,
                        seen: false,
                    });
                    self.shape += 1;
                    self.disks.len() - 1
                }
            };
            let d = &mut self.disks[i];
            d.seen = true;
            if let (Some(p), Some(dt)) = (d.prev, dt) {
                let dt = dt as f32;
                d.read = s.sectors_read.saturating_sub(p.sectors_read) as f32 * 512.0 / dt;
                d.write = s.sectors_written.saturating_sub(p.sectors_written) as f32 * 512.0 / dt;
                d.busy = (s.io_ms.saturating_sub(p.io_ms) as f32 / (dt * 10.0)).min(100.0);
                d.h_read.push(d.read);
                d.h_write.push(d.write);
                rsum += d.read;
                wsum += d.write;
            }
            d.prev = Some(*s);
        }
        let before = self.disks.len();
        self.disks.retain(|d| d.seen);
        if self.disks.len() != before {
            self.shape += 1;
        }
        if !first {
            self.store.add(5, rsum, unix);
            self.store.add(6, wsum, unix);
        }

        // Network
        if let Some(b) = self.netdev_f.read() {
            net::parse_net_dev(b, &mut self.nd);
        }
        for f in &mut self.ifaces {
            f.seen = false;
        }
        let check_state = self.samples % 10 == 1;
        let (mut rxs, mut txs) = (0f32, 0f32);
        for s in &self.nd {
            let pos = self.ifaces.iter().position(|f| f.name == s.name);
            let i = match pos {
                Some(i) => i,
                None => {
                    if self.if_reject.contains(&s.name) {
                        continue;
                    }
                    let n = s.name.as_str();
                    if self
                        .net_ignore
                        .iter()
                        .any(|g| crate::sys::parse::glob(g, n))
                    {
                        self.if_reject.push(s.name);
                        continue;
                    }
                    self.ifaces.push(IfLive {
                        name: s.name,
                        rx: 0.0,
                        tx: 0.0,
                        h_rx: Ring::new(LIVE),
                        h_tx: Ring::new(LIVE),
                        wireless: net::is_wireless(n),
                        up: if_up(n),
                        total_rx: 0,
                        total_tx: 0,
                        prev: None,
                        seen: false,
                    });
                    self.shape += 1;
                    self.ifaces.len() - 1
                }
            };
            let f = &mut self.ifaces[i];
            f.seen = true;
            if check_state {
                let up = if_up(f.name.as_str());
                if up != f.up {
                    f.up = up;
                    self.shape += 1;
                }
            }
            f.total_rx = s.rx;
            f.total_tx = s.tx;
            if let (Some((prx, ptx)), Some(dt)) = (f.prev, dt) {
                let dt = dt as f32;
                f.rx = s.rx.saturating_sub(prx) as f32 / dt;
                f.tx = s.tx.saturating_sub(ptx) as f32 / dt;
                f.h_rx.push(f.rx);
                f.h_tx.push(f.tx);
                if f.up {
                    rxs += f.rx;
                    txs += f.tx;
                }
            }
            f.prev = Some((s.rx, s.tx));
        }
        let before = self.ifaces.len();
        self.ifaces.retain(|f| f.seen);
        if self.ifaces.len() != before {
            self.shape += 1;
        }
        if !first {
            self.store.add(3, rxs, unix);
            self.store.add(4, txs, unix);
        }
        if w.network && self.samples % 2 == 1 {
            if let Some(b) = self.wireless_f.read() {
                net::parse_wireless(b, &mut self.wireless);
            }
        }

        // GPU (busy is part of the history).
        for g in &mut self.gpus {
            g.dev.read(&mut g.s);
            if !first {
                g.h_busy.push(g.s.busy.unwrap_or(f32::NAN));
            }
        }
        if let Some(b) = self.gpus.first().and_then(|g| g.s.busy) {
            if !first {
                self.store.add(8, b, unix);
            }
        }

        // The CPU temperature every other second (the other sensors are
        // the worker's).
        if let Some(i) = self.cpu_temp {
            if !self.sensors[i].slow && (self.samples % 2 == 0 || first) {
                self.sensors[i].read();
            }
        }
        let t = self.cpu_temp_value().map_or(f32::NAN, |v| v as f32);
        self.h_temp.push(t);
        self.store.add(7, t, unix);

        // Batteries come from the worker (every 5 s).
        if let Some(b) = self.bats.first() {
            let p = b.power.unwrap_or(f32::NAN);
            self.h_power.push(p);
            self.store.add(9, b.percent().unwrap_or(f32::NAN), unix);
            self.store.add(10, p, unix);
        }

        // Header
        if let Some(b) = self.uptime_f.read() {
            self.uptime = info::parse_uptime(b).unwrap_or(0.0);
        }
        if let Some(l) = self.loadavg_f.read().and_then(info::parse_loadavg) {
            self.load = l;
        }
        self.store.add(11, self.load.one, unix);

        // Processes: every 2 s while shown.
        if w.processes
            && self
                .last_procs
                .is_none_or(|t| (now - t).as_secs_f32() >= 1.9)
        {
            self.last_procs = Some(now);
            self.procs.scan();
        }
        self.store.roll(unix);
    }

    pub fn store_series(&self, name: &str) -> Option<usize> {
        history::series_index(name)
    }
}

fn if_up(name: &str) -> bool {
    match net::operstate(name).as_deref() {
        Some("up") | Some("unknown") | None => true,
        Some(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_this_machine_without_panicking() {
        let cfg = Config {
            history: false,
            ..Default::default()
        };
        let mut m = Monitor::new(&cfg);
        assert!(m.ncores >= 1);
        std::thread::sleep(std::time::Duration::from_millis(30));
        let all = Wants {
            cpu: true,
            memory: true,
            disks: true,
            network: true,
            gpu: true,
            sensors: true,
            battery: true,
            processes: true,
            system: true,
        };
        m.sample(all);
        m.sample(all);
        assert!(m.mem.total > 0);
        assert!((0.0..=100.0).contains(&m.cpu.busy));
        assert!(!m.h_cpu.is_empty());
    }
}
