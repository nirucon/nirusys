//! `~/.config/nirusys/config.toml`. Every key is optional; a missing or
//! broken file gives the defaults (and the error is shown in the window).
use serde::Deserialize;
use std::path::PathBuf;

pub const PANELS: [&str; 9] = [
    "cpu",
    "memory",
    "disks",
    "network",
    "gpu",
    "sensors",
    "battery",
    "processes",
    "system",
];

fn env_dir(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(fallback))
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}
pub fn config_dir() -> PathBuf {
    env_dir("XDG_CONFIG_HOME", ".config").join("nirusys")
}
pub fn state_dir() -> PathBuf {
    env_dir("XDG_STATE_HOME", ".local/state").join("nirusys")
}
pub fn cache_dir() -> PathBuf {
    env_dir("XDG_CACHE_HOME", ".cache").join("nirusys")
}

/// Write a file through a temporary name and a rename.
pub fn write_atomic(p: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = p.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, data)?;
    std::fs::rename(tmp, p)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Corner {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Widget {
    pub corner: Corner,
    pub margin_x: i32,
    pub margin_y: i32,
    pub width: i32,
    pub panels: Vec<String>,
    /// "desktop" (NIRUWM leaves it alone at the bottom) or "override"
    /// (no window manager involvement at all).
    pub mode: String,
}

impl Default for Widget {
    fn default() -> Self {
        Widget {
            corner: Corner::TopRight,
            margin_x: 16,
            margin_y: 40,
            width: 300,
            panels: ["cpu", "memory", "network", "disks", "sensors"]
                .map(String::from)
                .to_vec(),
            mode: "desktop".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mini {
    pub corner: Corner,
    pub margin_x: i32,
    pub margin_y: i32,
    pub items: Vec<String>,
    pub mode: String,
}

impl Default for Mini {
    fn default() -> Self {
        Mini {
            corner: Corner::BottomRight,
            margin_x: 16,
            margin_y: 16,
            items: ["host", "cpu", "mem", "net", "temp"]
                .map(String::from)
                .to_vec(),
            mode: "desktop".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Alerts {
    pub enabled: bool,
    /// Seconds before the same alert may fire again.
    pub cooldown: u64,
    /// °C; 0 is off.
    pub cpu_temp: f32,
    /// Percent used of any file system; 0 is off.
    pub disk_full: f32,
    /// Percent left while discharging; 0 is off.
    pub battery_low: f32,
    /// PSI memory "some" avg10 in percent; 0 is off.
    pub memory_pressure: f32,
    pub failed_services: bool,
}

impl Default for Alerts {
    fn default() -> Self {
        Alerts {
            enabled: true,
            cooldown: 600,
            cpu_temp: 95.0,
            disk_full: 95.0,
            battery_low: 0.0,
            memory_pressure: 0.0,
            failed_services: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Seconds between samples.
    pub interval: f32,
    pub panels: Vec<String>,
    /// "c" or "f".
    pub temperature: String,
    /// "mixed" (pixel headings, theme font values), "pixel" or "ttf".
    pub font: String,
    pub history: bool,
    pub glow: bool,
    pub scanlines: bool,
    pub net_ignore: Vec<String>,
    pub disk_ignore: Vec<String>,
    pub fs_ignore: Vec<String>,
    /// Sensor chips to leave out of the sensors panel.
    pub sensor_ignore: Vec<String>,
    pub widget: Widget,
    pub mini: Mini,
    pub alerts: Alerts,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            interval: 1.0,
            panels: PANELS.map(String::from).to_vec(),
            temperature: "c".into(),
            font: "mixed".into(),
            history: true,
            glow: true,
            scanlines: true,
            net_ignore: crate::sys::net::DEFAULT_IGNORE
                .iter()
                .map(|s| s.to_string())
                .collect(),
            disk_ignore: Vec::new(),
            fs_ignore: Vec::new(),
            sensor_ignore: Vec::new(),
            widget: Widget::default(),
            mini: Mini::default(),
            alerts: Alerts::default(),
        }
    }
}

/// Known panel names in the given order, each once.
pub fn clean_panels(v: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in v {
        let p = p.trim().to_ascii_lowercase();
        let p = match p.as_str() {
            "mem" => "memory".to_string(),
            "disk" => "disks".to_string(),
            "net" => "network".to_string(),
            "procs" => "processes".to_string(),
            _ => p,
        };
        if PANELS.contains(&p.as_str()) && !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

impl Config {
    pub fn path() -> PathBuf {
        config_dir().join("config.toml")
    }

    pub fn parse(text: &str) -> Result<Config, String> {
        let mut c: Config = toml::from_str(text).map_err(|e| e.message().to_string())?;
        c.interval = if c.interval.is_finite() {
            // A fake root (the GUI test) may sample faster to fill graphs.
            let min = if crate::sys::root::fake() { 0.05 } else { 0.25 };
            c.interval.clamp(min, 10.0)
        } else {
            1.0
        };
        c.panels = clean_panels(&c.panels);
        if c.panels.is_empty() {
            c.panels = PANELS.map(String::from).to_vec();
        }
        c.widget.panels = clean_panels(&c.widget.panels);
        if c.widget.panels.is_empty() {
            c.widget.panels = Widget::default().panels;
        }
        c.widget.width = c.widget.width.clamp(200, 800);
        c.temperature = c.temperature.to_ascii_lowercase();
        Ok(c)
    }

    /// The configuration and the error of a broken file, if any.
    pub fn load() -> (Config, Option<String>) {
        match std::fs::read_to_string(Self::path()) {
            Ok(t) => match Self::parse(&t) {
                Ok(c) => (c, None),
                Err(e) => (Config::default(), Some(format!("config.toml: {e}"))),
            },
            Err(_) => (Config::default(), None),
        }
    }

    pub fn fahrenheit(&self) -> bool {
        self.temperature.starts_with('f')
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_overrides() {
        let c = Config::parse("").unwrap();
        assert_eq!(c, Config::default());
        assert_eq!(c.panels.len(), 9);
        assert!(c.alerts.enabled);
        assert_eq!(c.alerts.disk_full, 95.0);
        assert_eq!(c.alerts.cpu_temp, 95.0);
        assert_eq!(c.alerts.battery_low, 0.0);
        let c = Config::parse(
            "interval = 0.1\npanels = [\"net\", \"CPU\", \"bogus\", \"cpu\"]\ntemperature = \"F\"\n\
             [widget]\ncorner = \"bottom-left\"\nwidth = 5000\n[alerts]\nbattery_low = 10\n",
        )
        .unwrap();
        assert_eq!(c.interval, 0.25);
        assert_eq!(c.panels, ["network", "cpu"]);
        assert!(c.fahrenheit());
        assert_eq!(c.widget.corner, Corner::BottomLeft);
        assert_eq!(c.widget.width, 800);
        assert_eq!(c.alerts.battery_low, 10.0);
        assert!(Config::parse("panels = 3").is_err());
        assert!(Config::parse("nonsense_key = 1").is_err());
        let c = Config::parse("panels = []").unwrap();
        assert_eq!(c.panels.len(), 9);
    }
}
