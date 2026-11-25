//! The file system root the sources read from: `/`, or `NIRUSYS_ROOT` for
//! tests. With a fake root, the few values that do not come from files
//! (file system sizes, IPv4 addresses, the birth time of `/`) come from
//! fixture files in that root instead, so nothing of the real host shows.
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn base() -> &'static Option<PathBuf> {
    static B: OnceLock<Option<PathBuf>> = OnceLock::new();
    B.get_or_init(|| {
        std::env::var_os("NIRUSYS_ROOT")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_dir())
    })
}

/// True when a fake root is in use.
pub fn fake() -> bool {
    base().is_some()
}

/// `p` (absolute, like "/proc/stat") below the root.
pub fn path(p: impl AsRef<Path>) -> PathBuf {
    let p = p.as_ref();
    match base() {
        Some(b) => b.join(p.strip_prefix("/").unwrap_or(p)),
        None => p.to_path_buf(),
    }
}
