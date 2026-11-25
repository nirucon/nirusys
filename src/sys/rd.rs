//! Files that are read again and again: opened once and re-read with
//! `pread` at offset 0 into a buffer that is kept, so a sample costs one
//! system call and no allocation. /proc seq files and sysfs attributes both
//! produce fresh contents for every read at offset 0.
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::Path;

pub struct PFile {
    f: Option<File>,
    buf: Vec<u8>,
}

impl PFile {
    pub fn open(p: impl AsRef<Path>) -> PFile {
        Self::with_capacity(p, 4096)
    }

    pub fn with_capacity(p: impl AsRef<Path>, cap: usize) -> PFile {
        PFile {
            f: File::open(p.as_ref()).ok(),
            buf: vec![0; cap.max(64)],
        }
    }

    pub fn is_open(&self) -> bool {
        self.f.is_some()
    }

    /// The whole file. The buffer grows (once) when the file does not fit.
    pub fn read(&mut self) -> Option<&[u8]> {
        let f = self.f.as_ref()?;
        loop {
            match f.read_at(&mut self.buf, 0) {
                Ok(n) if n == self.buf.len() && n < (1 << 24) => {
                    let len = self.buf.len() * 2;
                    self.buf.resize(len, 0);
                }
                Ok(n) => return Some(&self.buf[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return None,
            }
        }
    }

    /// The first number in the file (sysfs attributes).
    pub fn read_i64(&mut self) -> Option<i64> {
        super::parse::first_i64(self.read()?)
    }

    pub fn read_u64(&mut self) -> Option<u64> {
        self.read_i64().and_then(|v| u64::try_from(v).ok())
    }
}

/// Read a small file once (not kept open), trimmed.
pub fn read_trim(p: impl AsRef<Path>) -> Option<String> {
    let s = std::fs::read_to_string(p).ok()?;
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_string())
}

pub fn read_num(p: impl AsRef<Path>) -> Option<i64> {
    super::parse::first_i64(read_trim(p)?.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rereads_new_contents_and_grows() {
        let d = std::env::temp_dir().join(format!("nirusys-rd-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("f");
        std::fs::write(&p, "42\n").unwrap();
        let mut f = PFile::with_capacity(&p, 64);
        assert_eq!(f.read_i64(), Some(42));
        std::fs::write(&p, "x".repeat(300)).unwrap();
        assert_eq!(f.read().unwrap().len(), 300);
        assert!(PFile::open(d.join("missing")).read().is_none());
        std::fs::remove_dir_all(d).unwrap();
    }
}
