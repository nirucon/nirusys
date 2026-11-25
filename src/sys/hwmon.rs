//! Sensors: every hwmon chip with its labels (temperatures, fans,
//! voltages, power, current). The input files stay open. Chips known to be
//! slow (ACPI thermal zones evaluate AML and can take seconds) and any
//! input whose first read took long are read on the worker thread instead.
use super::rd::PFile;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Temp,
    Fan,
    Volt,
    Power,
    Curr,
}

impl Kind {
    fn of(prefix: &str) -> Option<(Kind, f64)> {
        Some(match prefix {
            "temp" => (Kind::Temp, 1000.0),
            "fan" => (Kind::Fan, 1.0),
            "in" => (Kind::Volt, 1000.0),
            "power" => (Kind::Power, 1_000_000.0),
            "curr" => (Kind::Curr, 1000.0),
            _ => return None,
        })
    }
    pub fn unit(self) -> &'static str {
        match self {
            Kind::Temp => "°C",
            Kind::Fan => "rpm",
            Kind::Volt => "V",
            Kind::Power => "W",
            Kind::Curr => "A",
        }
    }
}

pub struct Sensor {
    pub chip: String,
    /// The block device a drive sensor belongs to (nvme0, sda).
    pub disk: Option<String>,
    pub label: String,
    pub kind: Kind,
    pub value: Option<f64>,
    pub crit: Option<f64>,
    pub max: Option<f64>,
    pub slow: bool,
    div: f64,
    file: PFile,
}

impl Sensor {
    pub fn read(&mut self) -> Option<f64> {
        let v = self.file.read_i64().map(|v| v as f64 / self.div);
        // Unplugged fans and absent channels read as errors or nonsense.
        self.value = v.filter(|v| !(self.kind == Kind::Temp && (*v <= -40.0 || *v >= 200.0)));
        self.value
    }
}

impl Sensor {
    /// The same sensor without its file (its value comes from the worker).
    pub fn ghost(&self) -> Sensor {
        Sensor {
            chip: self.chip.clone(),
            disk: self.disk.clone(),
            label: self.label.clone(),
            kind: self.kind,
            value: self.value,
            crit: self.crit,
            max: self.max,
            slow: true,
            div: self.div,
            file: PFile::with_capacity("/nonexistent", 64),
        }
    }
}

/// Take the slow sensors out (for the worker), leaving ghosts in place.
pub fn split_slow(v: &mut [Sensor]) -> Vec<(usize, Sensor)> {
    let mut out = Vec::new();
    for (i, s) in v.iter_mut().enumerate() {
        if s.slow {
            let g = s.ghost();
            out.push((i, std::mem::replace(s, g)));
        }
    }
    out
}

/// Chips that are slow to read on some machines.
pub fn slow_chip(name: &str) -> bool {
    // ACPI zones evaluate AML; drive sensors send a command to the drive
    // (and would keep an NVMe out of its deepest power state); battery
    // sensors go through the embedded controller.
    matches!(
        name,
        "acpitz" | "thinkpad" | "dell_smm" | "asus" | "nvme" | "drivetemp" | "iwlwifi_1"
    ) || name.starts_with("BAT")
}

fn device_disk(dir: &Path, chip: &str) -> Option<String> {
    let dev = dir.join("device");
    match chip {
        "nvme" => {
            let link = std::fs::read_link(&dev).ok()?;
            Some(link.file_name()?.to_str()?.to_string())
        }
        "drivetemp" => std::fs::read_dir(dev.join("block"))
            .ok()?
            .flatten()
            .next()
            .map(|e| e.file_name().to_string_lossy().into_owned()),
        _ => None,
    }
}

fn read_opt(p: PathBuf, div: f64) -> Option<f64> {
    super::rd::read_num(p).map(|v| v as f64 / div)
}

/// All sensors below `class` (normally /sys/class/hwmon), in chip order.
pub fn scan(class: &Path) -> Vec<Sensor> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(class)
        .map(|r| r.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    dirs.sort_by_key(|d| {
        let n = d.file_name().and_then(|n| n.to_str()).unwrap_or("");
        n.trim_start_matches("hwmon")
            .parse::<u32>()
            .unwrap_or(u32::MAX)
    });
    let mut out = Vec::new();
    for dir in dirs {
        let chip = super::rd::read_trim(dir.join("name")).unwrap_or_else(|| "hwmon".into());
        // Batteries and adapters have their own panel (and their hwmon
        // reads go through the embedded controller).
        if chip.starts_with("BAT") || chip == "AC" || chip.starts_with("ADP") {
            continue;
        }
        let disk = device_disk(&dir, &chip);
        let mut inputs: Vec<(Kind, f64, u32, String)> = Vec::new();
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            let Some(stem) = n.strip_suffix("_input").or_else(|| {
                n.strip_suffix("_average")
                    .filter(|s| s.starts_with("power"))
            }) else {
                continue;
            };
            let split = stem
                .find(|c: char| c.is_ascii_digit())
                .unwrap_or(stem.len());
            let (prefix, num) = stem.split_at(split);
            let Some((kind, div)) = Kind::of(prefix) else {
                continue;
            };
            let Ok(num) = num.parse::<u32>() else {
                continue;
            };
            // power1_input and power1_average: keep one.
            if inputs.iter().any(|(k, _, i, _)| *k == kind && *i == num) {
                continue;
            }
            inputs.push((kind, div, num, n));
        }
        inputs.sort_by_key(|(k, _, i, _)| (*k as u8, *i));
        for (kind, div, num, file) in inputs {
            let stem = file
                .trim_end_matches("_input")
                .trim_end_matches("_average")
                .to_string();
            let label =
                super::rd::read_trim(dir.join(format!("{stem}_label"))).unwrap_or(stem.clone());
            out.push(Sensor {
                chip: chip.clone(),
                disk: disk.clone(),
                label,
                kind,
                value: None,
                crit: read_opt(dir.join(format!("{stem}_crit")), div),
                max: read_opt(dir.join(format!("{stem}_max")), div),
                slow: slow_chip(&chip),
                div,
                file: PFile::with_capacity(dir.join(&file), 64),
            });
            let _ = num;
        }
    }
    out
}

/// Read every fast sensor once and mark those that took longer than
/// `limit` as slow (they move to the worker thread).
pub fn probe(sensors: &mut [Sensor], limit: Duration) {
    for s in sensors.iter_mut().filter(|s| !s.slow) {
        let t = Instant::now();
        s.read();
        if t.elapsed() > limit {
            s.slow = true;
        }
    }
}

/// The best CPU temperature: k10temp/zenpower Tctl or Tdie, coretemp's
/// package, a CPU thermal zone on ARM, then the ACPI zone as a last resort.
pub fn cpu_temp(sensors: &[Sensor]) -> Option<usize> {
    let find = |chip: &str, label: Option<&str>| {
        sensors.iter().position(|s| {
            s.kind == Kind::Temp && s.chip == chip && label.is_none_or(|l| s.label.starts_with(l))
        })
    };
    find("k10temp", Some("Tctl"))
        .or_else(|| find("k10temp", Some("Tdie")))
        .or_else(|| find("zenpower", Some("Tdie")))
        .or_else(|| find("k10temp", None))
        .or_else(|| find("coretemp", Some("Package")))
        .or_else(|| find("coretemp", None))
        .or_else(|| find("cpu_thermal", None))
        .or_else(|| find("acpitz", None))
}

/// The temperature of a disk ("nvme0n1" matches the nvme0 sensor, "sda"
/// the drivetemp one): the "Composite" label first.
pub fn disk_temp(sensors: &[Sensor], disk: &str) -> Option<usize> {
    let mine = |s: &Sensor| {
        s.kind == Kind::Temp
            && s.disk.as_deref().is_some_and(|d| {
                disk == d || (disk.starts_with(d) && disk[d.len()..].starts_with('n'))
            })
    };
    sensors
        .iter()
        .position(|s| mine(s) && s.label == "Composite")
        .or_else(|| sensors.iter().position(mine))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(p: &Path, s: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    }

    #[test]
    fn scans_chips_labels_and_picks_the_cpu() {
        let d = std::env::temp_dir().join(format!("nirusys-hwmon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let c = d.join("class");
        w(&c.join("hwmon0/name"), "acpitz\n");
        w(&c.join("hwmon0/temp1_input"), "27800\n");
        w(&c.join("hwmon2/name"), "coretemp\n");
        w(&c.join("hwmon2/temp1_input"), "54000\n");
        w(&c.join("hwmon2/temp1_label"), "Package id 0\n");
        w(&c.join("hwmon2/temp1_crit"), "100000\n");
        w(&c.join("hwmon2/temp2_input"), "51000\n");
        w(&c.join("hwmon2/temp2_label"), "Core 0\n");
        w(&c.join("hwmon10/name"), "nvme\n");
        w(&c.join("hwmon10/temp1_input"), "38850\n");
        w(&c.join("hwmon10/temp1_label"), "Composite\n");
        w(&d.join("devices/nvme0/x"), "");
        std::os::unix::fs::symlink(d.join("devices/nvme0"), c.join("hwmon10/device")).unwrap();
        w(&c.join("hwmon3/name"), "nct6775\n");
        w(&c.join("hwmon3/fan1_input"), "2900\n");
        w(&c.join("hwmon3/in0_input"), "12100\n");
        w(&c.join("hwmon3/power1_average"), "7400000\n");
        w(&c.join("hwmon3/power1_input"), "7000000\n");
        let mut s = scan(&c);
        // hwmon10 sorts after hwmon3 (numeric order).
        let chips: Vec<&str> = s.iter().map(|s| s.chip.as_str()).collect();
        assert_eq!(
            chips,
            ["acpitz", "coretemp", "coretemp", "nct6775", "nct6775", "nct6775", "nvme"]
        );
        assert!(s[0].slow);
        probe(&mut s, Duration::from_secs(5));
        assert_eq!(s[1].label, "Package id 0");
        assert_eq!(s[1].value, Some(54.0));
        assert_eq!(s[1].crit, Some(100.0));
        assert_eq!(cpu_temp(&s), Some(1));
        let fan = s.iter().find(|s| s.kind == Kind::Fan).unwrap();
        assert_eq!(fan.value, Some(2900.0));
        let volt = s.iter().find(|s| s.kind == Kind::Volt).unwrap();
        assert!((volt.value.unwrap() - 12.1).abs() < 1e-9);
        let pw: Vec<_> = s.iter().filter(|s| s.kind == Kind::Power).collect();
        assert_eq!(pw.len(), 1);
        assert_eq!(disk_temp(&s, "nvme0n1"), Some(6));
        assert_eq!(s[6].disk.as_deref(), Some("nvme0"));
        assert_eq!(disk_temp(&s, "sda"), None);
        // Only the ACPI zone left: it is the fallback.
        let only: Vec<Sensor> = scan(&c)
            .into_iter()
            .filter(|s| s.chip == "acpitz")
            .collect();
        assert_eq!(cpu_temp(&only), Some(0));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn k10temp_prefers_tctl() {
        let d = std::env::temp_dir().join(format!("nirusys-k10-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        w(&d.join("hwmon0/name"), "k10temp\n");
        w(&d.join("hwmon0/temp1_input"), "61000\n");
        w(&d.join("hwmon0/temp1_label"), "Tctl\n");
        w(&d.join("hwmon0/temp3_input"), "55000\n");
        w(&d.join("hwmon0/temp3_label"), "Tccd1\n");
        let s = scan(&d);
        assert_eq!(s[cpu_temp(&s).unwrap()].label, "Tctl");
        std::fs::remove_dir_all(d).unwrap();
    }
}
