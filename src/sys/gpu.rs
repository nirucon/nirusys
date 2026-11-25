//! GPUs from sysfs: Intel (i915 and xe: frequencies and RC6 residency,
//! from which "busy" is estimated), AMD (amdgpu: busy percent, VRAM,
//! temperature, power) and NVIDIA (the proprietary driver has no sysfs
//! counters: `nvidia-smi` on the worker, at most every 5 s and only while
//! the panel is visible).
use super::rd::PFile;
use super::root;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    I915,
    Xe,
    Amd,
    Nvidia,
    Other,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub busy: Option<f32>,
    pub freq_act: Option<u32>,
    pub freq_cur: Option<u32>,
    pub freq_max: Option<u32>,
    pub vram_used: Option<u64>,
    pub vram_total: Option<u64>,
    pub temp: Option<f32>,
    pub power: Option<f32>,
}

pub struct Gpu {
    pub card: String,
    pub kind: Kind,
    pub driver: String,
    pub vendor: u16,
    pub device: u16,
    act: PFile,
    cur: PFile,
    max: PFile,
    idle_ms: PFile,
    busy: PFile,
    vram_used: PFile,
    vram_total: PFile,
    temp: PFile,
    power: PFile,
    last_idle: Option<(u64, Instant)>,
}

fn hex(p: PathBuf) -> u16 {
    super::rd::read_trim(p)
        .and_then(|s| u16::from_str_radix(s.trim_start_matches("0x"), 16).ok())
        .unwrap_or(0)
}

fn first_hwmon(dev: &Path) -> Option<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dev.join("hwmon"))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .collect();
    v.sort();
    v.into_iter().next()
}

fn pick(paths: &[PathBuf]) -> PFile {
    for p in paths {
        if p.exists() {
            return PFile::with_capacity(p, 64);
        }
    }
    PFile::with_capacity("/nonexistent", 64)
}

impl Gpu {
    /// Every DRM card with a driver, in card order.
    pub fn detect() -> Vec<Gpu> {
        let drm = root::path("/sys/class/drm");
        let mut cards: Vec<String> = std::fs::read_dir(&drm)
            .map(|r| {
                r.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| n.starts_with("card") && !n.contains('-'))
                    .collect()
            })
            .unwrap_or_default();
        cards.sort();
        cards
            .into_iter()
            .filter_map(|c| Gpu::open(&drm.join(&c), &c))
            .collect()
    }

    fn open(dir: &Path, card: &str) -> Option<Gpu> {
        let dev = dir.join("device");
        let driver = std::fs::read_link(dev.join("driver"))
            .ok()?
            .file_name()?
            .to_string_lossy()
            .into_owned();
        let kind = match driver.as_str() {
            "i915" => Kind::I915,
            "xe" => Kind::Xe,
            "amdgpu" => Kind::Amd,
            "nvidia" => Kind::Nvidia,
            _ => Kind::Other,
        };
        let hw = first_hwmon(&dev);
        let hwp = |f: &str| hw.as_ref().map(|h| h.join(f)).unwrap_or_default();
        let xe = dev.join("tile0/gt0");
        let none = PathBuf::from("/nonexistent");
        let (act, cur, max, idle) = match kind {
            Kind::I915 => (
                vec![
                    dir.join("gt_act_freq_mhz"),
                    dir.join("gt/gt0/rps_act_freq_mhz"),
                ],
                vec![
                    dir.join("gt_cur_freq_mhz"),
                    dir.join("gt/gt0/rps_cur_freq_mhz"),
                ],
                vec![
                    dir.join("gt_max_freq_mhz"),
                    dir.join("gt/gt0/rps_max_freq_mhz"),
                ],
                vec![
                    dir.join("gt/gt0/rc6_residency_ms"),
                    dir.join("power/rc6_residency_ms"),
                ],
            ),
            Kind::Xe => (
                vec![xe.join("freq0/act_freq")],
                vec![xe.join("freq0/cur_freq")],
                vec![xe.join("freq0/max_freq")],
                vec![xe.join("gtidle/idle_residency_ms")],
            ),
            _ => (
                vec![none.clone()],
                vec![none.clone()],
                vec![none.clone()],
                vec![none.clone()],
            ),
        };
        Some(Gpu {
            card: card.to_string(),
            kind,
            driver,
            vendor: hex(dev.join("vendor")),
            device: hex(dev.join("device")),
            act: pick(&act),
            cur: pick(&cur),
            max: pick(&max),
            idle_ms: pick(&idle),
            busy: pick(&[dev.join("gpu_busy_percent")]),
            vram_used: pick(&[dev.join("mem_info_vram_used")]),
            vram_total: pick(&[dev.join("mem_info_vram_total")]),
            temp: pick(&[hwp("temp1_input")]),
            power: pick(&[hwp("power1_average"), hwp("power1_input")]),
            last_idle: None,
        })
    }

    pub fn read(&mut self, out: &mut Sample) {
        let now = Instant::now();
        out.freq_act = self.act.read_u64().map(|v| v as u32);
        out.freq_cur = self.cur.read_u64().map(|v| v as u32);
        out.freq_max = self.max.read_u64().map(|v| v as u32);
        out.busy = self.busy.read_u64().map(|v| v as f32);
        if let Some(idle) = self.idle_ms.read_u64() {
            if let Some((prev, at)) = self.last_idle {
                out.busy = Some(busy_from_idle(
                    prev,
                    idle,
                    (now - at).as_secs_f64() * 1000.0,
                ));
            }
            self.last_idle = Some((idle, now));
        }
        out.vram_used = self.vram_used.read_u64();
        out.vram_total = self.vram_total.read_u64();
        out.temp = self.temp.read_i64().map(|v| v as f32 / 1000.0);
        out.power = self.power.read_u64().map(|v| v as f32 / 1_000_000.0);
    }
}

/// Busy share from the growth of an idle (RC6) residency counter in ms.
pub fn busy_from_idle(prev: u64, now: u64, wall_ms: f64) -> f32 {
    if wall_ms <= 0.0 {
        return 0.0;
    }
    let idle = now.saturating_sub(prev) as f64;
    ((1.0 - idle / wall_ms) * 100.0).clamp(0.0, 100.0) as f32
}

/// The device name from pci.ids ("8086" then a tab and "9a49").
pub fn pci_name(ids: &str, vendor: u16, device: u16) -> Option<String> {
    let v = format!("{vendor:04x}  ");
    let d = format!("\t{device:04x}  ");
    let mut in_vendor = false;
    let mut vname = String::new();
    for line in ids.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if !line.starts_with('\t') {
            if in_vendor {
                break;
            }
            if let Some(rest) = line.strip_prefix(&v) {
                in_vendor = true;
                vname = rest.trim().to_string();
            }
            continue;
        }
        if in_vendor {
            if let Some(rest) = line.strip_prefix(&d) {
                let name = rest.trim();
                // "TigerLake-LP GT2 [Iris Xe Graphics]": the bracket part is
                // the name people know.
                let short = name
                    .rfind('[')
                    .and_then(|a| name[a + 1..].strip_suffix(']'))
                    .unwrap_or(name);
                let vshort = vname
                    .split([' ', ','])
                    .next()
                    .unwrap_or("")
                    .replace("Advanced", "AMD");
                let vshort = match vshort.as_str() {
                    "NVIDIA" | "Intel" | "AMD" => vshort,
                    _ => vname.clone(),
                };
                return Some(format!("{vshort} {short}"));
            }
        }
    }
    None
}

pub fn pci_ids_text() -> Option<String> {
    for p in [
        "/usr/share/hwdata/pci.ids",
        "/usr/share/misc/pci.ids",
        "/usr/share/pci.ids",
    ] {
        if let Ok(t) = std::fs::read_to_string(root::path(p)) {
            return Some(t);
        }
    }
    None
}

/// One GPU from `nvidia-smi --query-gpu=name,utilization.gpu,memory.used,
/// memory.total,temperature.gpu,power.draw,clocks.gr,clocks.max.gr
/// --format=csv,noheader,nounits`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Nvidia {
    pub name: String,
    pub sample: Sample,
}

pub const NVIDIA_QUERY: &str = "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw,clocks.gr,clocks.max.gr";

pub fn parse_nvidia_csv(text: &str) -> Vec<Nvidia> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(',').map(str::trim).collect();
            if f.len() < 8 {
                return None;
            }
            let num = |s: &str| s.parse::<f64>().ok();
            let mib = |s: &str| num(s).map(|v| (v * 1048576.0) as u64);
            Some(Nvidia {
                name: f[0].to_string(),
                sample: Sample {
                    busy: num(f[1]).map(|v| v as f32),
                    vram_used: mib(f[2]),
                    vram_total: mib(f[3]),
                    temp: num(f[4]).map(|v| v as f32),
                    power: num(f[5]).map(|v| v as f32),
                    freq_act: num(f[6]).map(|v| v as u32),
                    freq_cur: num(f[6]).map(|v| v as u32),
                    freq_max: num(f[7]).map(|v| v as u32),
                },
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rc6_busy_estimate() {
        assert_eq!(busy_from_idle(1000, 1900, 1000.0), 10.0);
        assert_eq!(busy_from_idle(1000, 3000, 1000.0), 0.0);
        assert_eq!(busy_from_idle(1000, 1000, 1000.0), 100.0);
    }

    #[test]
    fn pci_ids_lookup() {
        let ids = "# comment
8086  Intel Corporation
\t9a40  TigerLake-LP GT2
\t9a49  TigerLake-LP GT2 [Iris Xe Graphics]
\t\t1025 1094  some subsystem
1002  Advanced Micro Devices, Inc. [AMD/ATI]
\t1638  Cezanne [Radeon Vega Series / Radeon Vega Mobile Series]
10de  NVIDIA Corporation
\t2684  AD102 [GeForce RTX 4090]
";
        assert_eq!(
            pci_name(ids, 0x8086, 0x9a49).unwrap(),
            "Intel Iris Xe Graphics"
        );
        assert_eq!(
            pci_name(ids, 0x1002, 0x1638).unwrap(),
            "AMD Radeon Vega Series / Radeon Vega Mobile Series"
        );
        assert_eq!(
            pci_name(ids, 0x10de, 0x2684).unwrap(),
            "NVIDIA GeForce RTX 4090"
        );
        assert!(pci_name(ids, 0x8086, 0x1234).is_none());
    }

    #[test]
    fn nvidia_smi_csv() {
        let t = "NVIDIA GeForce RTX 3060, 37, 1024, 12288, 54, 41.25, 1320, 2100\nbroken line\n";
        let v = parse_nvidia_csv(t);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "NVIDIA GeForce RTX 3060");
        assert_eq!(v[0].sample.busy, Some(37.0));
        assert_eq!(v[0].sample.vram_total, Some(12288 * 1048576));
        assert_eq!(v[0].sample.power, Some(41.25));
        assert_eq!(v[0].sample.freq_max, Some(2100));
        // "[N/A]" fields stay unknown.
        let v = parse_nvidia_csv("Tesla, [N/A], 1, 2, 30, [N/A], 100, 200\n");
        assert_eq!(v[0].sample.busy, None);
        assert_eq!(v[0].sample.power, None);
    }

    #[test]
    fn detects_intel_and_amd_cards() {
        let d = std::env::temp_dir().join(format!("nirusys-gpu-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let w = |p: &Path, s: &str| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, s).unwrap();
        };
        let card = d.join("card0");
        std::fs::create_dir_all(d.join("drivers/i915")).unwrap();
        std::fs::create_dir_all(card.join("device")).unwrap();
        std::os::unix::fs::symlink(d.join("drivers/i915"), card.join("device/driver")).unwrap();
        w(&card.join("device/vendor"), "0x8086\n");
        w(&card.join("device/device"), "0x9a49\n");
        w(&card.join("gt_act_freq_mhz"), "650\n");
        w(&card.join("gt_cur_freq_mhz"), "700\n");
        w(&card.join("gt_max_freq_mhz"), "1300\n");
        w(&card.join("gt/gt0/rc6_residency_ms"), "1000\n");
        let mut g = Gpu::open(&card, "card0").unwrap();
        assert_eq!(g.kind, Kind::I915);
        assert_eq!((g.vendor, g.device), (0x8086, 0x9a49));
        let mut s = Sample::default();
        g.read(&mut s);
        assert_eq!(s.freq_act, Some(650));
        assert_eq!(s.freq_max, Some(1300));
        assert_eq!(s.busy, None);
        g.read(&mut s);
        assert!(s.busy.is_some());

        let amd = d.join("card1");
        std::fs::create_dir_all(d.join("drivers/amdgpu")).unwrap();
        std::fs::create_dir_all(amd.join("device")).unwrap();
        std::os::unix::fs::symlink(d.join("drivers/amdgpu"), amd.join("device/driver")).unwrap();
        w(&amd.join("device/gpu_busy_percent"), "42\n");
        w(&amd.join("device/mem_info_vram_used"), "1073741824\n");
        w(&amd.join("device/mem_info_vram_total"), "8589934592\n");
        w(&amd.join("device/hwmon/hwmon5/temp1_input"), "61000\n");
        w(
            &amd.join("device/hwmon/hwmon5/power1_average"),
            "35000000\n",
        );
        let mut g = Gpu::open(&amd, "card1").unwrap();
        assert_eq!(g.kind, Kind::Amd);
        g.read(&mut s);
        assert_eq!(s.busy, Some(42.0));
        assert_eq!(s.vram_total, Some(8589934592));
        assert_eq!(s.temp, Some(61.0));
        assert_eq!(s.power, Some(35.0));
        std::fs::remove_dir_all(d).unwrap();
    }
}
