//! Pending package updates as NIRUBAR counts them: NIRUBAR keeps the
//! number in `$XDG_CACHE_HOME/nirubar/updates` (a bare integer, refreshed
//! every 30 minutes by default). NIRUSYS only reads it, never asks the
//! package manager itself.
use std::path::PathBuf;

pub fn cache_file() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/"))
                .join(".cache")
        });
    base.join("nirubar/updates")
}

pub fn parse_count(s: &str) -> Option<u32> {
    s.trim().parse().ok()
}

/// (count, when NIRUBAR checked, as Unix seconds).
pub fn read() -> Option<(u32, i64)> {
    use std::os::unix::fs::MetadataExt;
    let p = cache_file();
    let n = parse_count(&std::fs::read_to_string(&p).ok()?)?;
    let t = std::fs::metadata(&p).ok()?.mtime();
    Some((n, t))
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts() {
        assert_eq!(super::parse_count("7"), Some(7));
        assert_eq!(super::parse_count(" 12\n"), Some(12));
        assert_eq!(super::parse_count("junk"), None);
    }
}
