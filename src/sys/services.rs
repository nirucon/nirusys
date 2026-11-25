//! Failed services: systemd through `systemctl --failed` (on the worker,
//! every 60 s while the panel is visible), runit (Void) by reading each
//! service's supervise/stat file directly.
use super::root;
use std::path::Path;

/// Unit names from `systemctl --failed --no-legend --plain`.
pub fn parse_systemctl_failed(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim_start_matches(['●', '*', ' ']);
            let name = l.split_whitespace().next()?;
            name.contains('.').then(|| name.to_string())
        })
        .collect()
}

pub fn has_systemd() -> bool {
    root::path("/run/systemd/system").is_dir()
}

/// The runit service directory in use, if this is a runit system.
pub fn runit_dir() -> Option<std::path::PathBuf> {
    [
        "/var/service",
        "/run/runit/service",
        "/etc/runit/runsvdir/current",
    ]
    .iter()
    .map(root::path)
    .find(|p| p.is_dir())
}

/// Services under `dir` that should run but are down: supervise/stat says
/// "down" (or "finish") and there is no `down` file asking for that.
pub fn runit_down(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.join("down").exists() {
            continue;
        }
        let Ok(stat) = std::fs::read_to_string(p.join("supervise/stat")) else {
            continue;
        };
        let s = stat.trim();
        if s.starts_with("down") || s.starts_with("finish") {
            out.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systemctl_output() {
        let t = "● backup.service loaded failed failed Nightly backup\nsmartd.service    loaded failed failed Self Monitoring\n";
        assert_eq!(
            parse_systemctl_failed(t),
            ["backup.service", "smartd.service"]
        );
        assert!(parse_systemctl_failed("").is_empty());
        assert!(parse_systemctl_failed("0 loaded units listed.\n").is_empty());
    }

    #[test]
    fn runit_supervise_stat() {
        let d = std::env::temp_dir().join(format!("nirusys-runit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for (name, stat, down) in [
            ("sshd", "run\n", false),
            ("dhcpcd", "down\n", false),
            ("cronie", "finish\n", false),
            ("bluetoothd", "down\n", true),
            ("nostat", "", false),
        ] {
            std::fs::create_dir_all(d.join(name).join("supervise")).unwrap();
            if !stat.is_empty() {
                std::fs::write(d.join(name).join("supervise/stat"), stat).unwrap();
            }
            if down {
                std::fs::write(d.join(name).join("down"), "").unwrap();
            }
        }
        assert_eq!(runit_down(&d), ["cronie", "dhcpcd"]);
        std::fs::remove_dir_all(d).unwrap();
    }
}
