//! Batteries and mains from /sys/class/power_supply: charge, state, power
//! draw, health (full against design capacity), cycle count, time left.
use super::rd::PFile;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Battery {
    pub name: String,
    pub model: String,
    pub status: String,
    pub capacity: Option<f32>,
    /// Watts (positive while charging or discharging).
    pub power: Option<f32>,
    /// Wh.
    pub energy_now: Option<f32>,
    pub energy_full: Option<f32>,
    pub energy_design: Option<f32>,
    pub cycles: Option<u32>,
}

impl Battery {
    pub fn health(&self) -> Option<f32> {
        let (f, d) = (self.energy_full?, self.energy_design?);
        (d > 0.0).then(|| f * 100.0 / d)
    }
    pub fn charging(&self) -> bool {
        self.status == "Charging"
    }
    pub fn discharging(&self) -> bool {
        self.status == "Discharging"
    }
    /// Hours until empty (discharging) or full (charging).
    pub fn hours_left(&self) -> Option<f32> {
        let p = self.power.filter(|p| *p > 0.1)?;
        let now = self.energy_now?;
        if self.discharging() {
            Some(now / p)
        } else if self.charging() {
            Some((self.energy_full? - now).max(0.0) / p)
        } else {
            None
        }
    }
    pub fn percent(&self) -> Option<f32> {
        self.capacity.or_else(|| {
            let (n, f) = (self.energy_now?, self.energy_full?);
            (f > 0.0).then(|| n * 100.0 / f)
        })
    }
}

/// One battery, read through its `uevent` file: every value in one read,
/// which on most laptops is one ACPI evaluation instead of one per file
/// (each can take milliseconds). Read on the worker thread.
pub struct Supply {
    pub name: String,
    uevent: PFile,
}

/// The batteries below `class` (normally /sys/class/power_supply), and
/// the `online` files of the mains adapters. Peripherals (scope Device:
/// mice, headsets) are left out.
pub fn scan(class: &Path) -> (Vec<Supply>, Vec<PathBuf>) {
    let mut bats = Vec::new();
    let mut mains = Vec::new();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(class)
        .map(|r| r.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    dirs.sort();
    for d in dirs {
        let ty = super::rd::read_trim(d.join("type")).unwrap_or_default();
        let scope = super::rd::read_trim(d.join("scope")).unwrap_or_default();
        if ty == "Mains" || ty == "USB" {
            mains.push(d.join("online"));
            continue;
        }
        if ty != "Battery" || scope == "Device" {
            continue;
        }
        bats.push(Supply {
            name: d
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            uevent: PFile::with_capacity(d.join("uevent"), 2048),
        });
    }
    (bats, mains)
}

/// A battery's `uevent` (POWER_SUPPLY_*=value lines). Values in µWh, µAh,
/// µW, µA and µV; charge values become Wh with the present voltage.
pub fn parse_uevent(buf: &[u8], b: &mut Battery) {
    let get = |key: &str| -> Option<&[u8]> {
        super::parse::lines(buf).find_map(|l| {
            let rest = l.strip_prefix(b"POWER_SUPPLY_")?;
            let rest = rest.strip_prefix(key.as_bytes())?;
            rest.strip_prefix(b"=")
        })
    };
    let num = |v: Option<&[u8]>| v.and_then(super::parse::i64_of);
    b.status.clear();
    if let Some(s) = get("STATUS") {
        b.status.push_str(std::str::from_utf8(s).unwrap_or(""));
    }
    b.model.clear();
    if let Some(s) = get("MODEL_NAME") {
        b.model.push_str(std::str::from_utf8(s).unwrap_or(""));
    }
    b.capacity = num(get("CAPACITY")).map(|v| v as f32);
    let volt = num(get("VOLTAGE_NOW")).map(|v| v as f64 / 1e6);
    let wh = |e: Option<i64>| e.map(|v| (v as f64 / 1e6) as f32);
    let from_charge = |c: Option<i64>| -> Option<f32> { Some((c? as f64 / 1e6 * volt?) as f32) };
    b.power = num(get("POWER_NOW"))
        .map(|v| (v.abs() as f64 / 1e6) as f32)
        .or_else(|| {
            let a = num(get("CURRENT_NOW"))? as f64 / 1e6;
            Some((a.abs() * volt?) as f32)
        });
    b.energy_now = wh(num(get("ENERGY_NOW"))).or_else(|| from_charge(num(get("CHARGE_NOW"))));
    b.energy_full = wh(num(get("ENERGY_FULL"))).or_else(|| from_charge(num(get("CHARGE_FULL"))));
    b.energy_design =
        wh(num(get("ENERGY_FULL_DESIGN"))).or_else(|| from_charge(num(get("CHARGE_FULL_DESIGN"))));
    b.cycles = num(get("CYCLE_COUNT")).filter(|c| *c > 0).map(|c| c as u32);
}

impl Supply {
    pub fn read(&mut self, b: &mut Battery) {
        b.name.clone_from(&self.name);
        if let Some(buf) = self.uevent.read() {
            parse_uevent(buf, b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(p: &Path, s: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    }

    #[test]
    fn energy_and_charge_batteries() {
        let d = std::env::temp_dir().join(format!("nirusys-ps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        w(&d.join("AC/type"), "Mains\n");
        w(&d.join("AC/online"), "0\n");
        let b = d.join("BAT0");
        w(&b.join("type"), "Battery\n");
        w(
            &b.join("uevent"),
            "POWER_SUPPLY_NAME=BAT0\nPOWER_SUPPLY_STATUS=Discharging\nPOWER_SUPPLY_CAPACITY=82\n\
             POWER_SUPPLY_ENERGY_NOW=41000000\nPOWER_SUPPLY_ENERGY_FULL=50000000\n\
             POWER_SUPPLY_ENERGY_FULL_DESIGN=57000000\nPOWER_SUPPLY_POWER_NOW=8200000\n\
             POWER_SUPPLY_CYCLE_COUNT=214\nPOWER_SUPPLY_MODEL_NAME=5B10W13930\n",
        );
        let c = d.join("BAT1");
        w(&c.join("type"), "Battery\n");
        w(
            &c.join("uevent"),
            "POWER_SUPPLY_STATUS=Charging\nPOWER_SUPPLY_CHARGE_NOW=2000000\n\
             POWER_SUPPLY_CHARGE_FULL=4000000\nPOWER_SUPPLY_CHARGE_FULL_DESIGN=5000000\n\
             POWER_SUPPLY_CURRENT_NOW=1000000\nPOWER_SUPPLY_VOLTAGE_NOW=12000000\n\
             POWER_SUPPLY_CYCLE_COUNT=0\n",
        );
        let m = d.join("hidpp_battery_0");
        w(&m.join("type"), "Battery\n");
        w(&m.join("scope"), "Device\n");
        let (mut bats, mains) = scan(&d);
        assert_eq!(bats.len(), 2);
        assert_eq!(mains.len(), 1);
        let mut x = Battery::default();
        bats[0].read(&mut x);
        assert_eq!(x.name, "BAT0");
        assert_eq!(x.model, "5B10W13930");
        assert_eq!(x.percent(), Some(82.0));
        assert!((x.power.unwrap() - 8.2).abs() < 1e-4);
        assert!((x.health().unwrap() - 87.72).abs() < 0.01);
        assert!((x.hours_left().unwrap() - 5.0).abs() < 0.01);
        assert_eq!(x.cycles, Some(214));
        bats[1].read(&mut x);
        assert!(x.charging());
        assert!((x.energy_now.unwrap() - 24.0).abs() < 1e-4);
        assert!((x.power.unwrap() - 12.0).abs() < 1e-4);
        assert!((x.health().unwrap() - 80.0).abs() < 0.01);
        assert!((x.hours_left().unwrap() - 2.0).abs() < 0.01);
        assert_eq!(x.cycles, None);
        assert!((x.percent().unwrap() - 50.0).abs() < 0.01);
        std::fs::remove_dir_all(d).unwrap();
    }
}
