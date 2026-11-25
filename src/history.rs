//! History: fixed rings of the live samples, and the persistent 24 hours at
//! one-minute resolution in a small binary file under
//! `~/.local/state/nirusys/history.bin`, so the graphs survive restarts.
//!
//! The file is a 32-byte header ("NSYSHIST", version, series, slots, the
//! last written minute) and then 1440 slots of one f32 per series, slot
//! `minute % 1440`. Each minute one slot (one pwrite) and the header are
//! written; nothing else. NaN means "no data" (the program was not
//! running).
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::Path;

/// A ring of the last `cap` samples.
#[derive(Clone, Debug)]
pub struct Ring {
    buf: Vec<f32>,
    head: usize,
    len: usize,
}

impl Ring {
    pub fn new(cap: usize) -> Ring {
        Ring {
            buf: vec![f32::NAN; cap.max(1)],
            head: 0,
            len: 0,
        }
    }
    pub fn push(&mut self, v: f32) {
        self.buf[self.head] = v;
        self.head = (self.head + 1) % self.buf.len();
        self.len = (self.len + 1).min(self.buf.len());
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn cap(&self) -> usize {
        self.buf.len()
    }
    /// The `i`-th of the last `n` samples (0 is the oldest of them); NaN
    /// before the ring has that many.
    pub fn back(&self, n: usize, i: usize) -> f32 {
        if i >= n || n - i > self.len {
            return f32::NAN;
        }
        let from_end = n - i; // 1 = newest
        let idx = (self.head + self.buf.len() - from_end) % self.buf.len();
        self.buf[idx]
    }
    pub fn last(&self) -> f32 {
        self.back(1, 0)
    }
}

pub const SLOTS: usize = 1440;
const HEADER: u64 = 32;
const MAGIC: &[u8; 8] = b"NSYSHIST";

/// The persisted series, in file order. Append only (the file keeps
/// working when a version adds one: it is made again).
pub const SERIES: [&str; 12] = [
    "cpu",
    "mem",
    "swap",
    "net_rx",
    "net_tx",
    "disk_read",
    "disk_write",
    "cpu_temp",
    "gpu",
    "battery",
    "power",
    "load",
];
pub const N: usize = SERIES.len();

pub fn series_index(name: &str) -> Option<usize> {
    SERIES.iter().position(|s| *s == name)
}

pub struct Store {
    file: Option<File>,
    data: Vec<f32>,
    last_minute: i64,
    cur_minute: i64,
    sum: [f64; N],
    count: [u32; N],
}

impl Store {
    /// In memory only (history switched off, or no state directory).
    pub fn memory() -> Store {
        Store {
            file: None,
            data: vec![f32::NAN; SLOTS * N],
            last_minute: 0,
            cur_minute: 0,
            sum: [0.0; N],
            count: [0; N],
        }
    }

    /// Open (or make) the file; a file of another layout is made again.
    pub fn open(path: &Path, now: i64) -> Store {
        let mut s = Store::memory();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let Ok(f) = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
        else {
            return s;
        };
        let want = HEADER + (SLOTS * N * 4) as u64;
        let mut head = [0u8; HEADER as usize];
        let valid = f.metadata().map(|m| m.len() == want).unwrap_or(false)
            && f.read_exact_at(&mut head, 0).is_ok()
            && &head[..8] == MAGIC
            && u32::from_le_bytes(head[8..12].try_into().unwrap()) == 1
            && u32::from_le_bytes(head[12..16].try_into().unwrap()) as usize == N
            && u32::from_le_bytes(head[16..20].try_into().unwrap()) as usize == SLOTS;
        if valid {
            let mut raw = vec![0u8; SLOTS * N * 4];
            if f.read_exact_at(&mut raw, HEADER).is_ok() {
                for (d, c) in s.data.iter_mut().zip(raw.chunks_exact(4)) {
                    *d = f32::from_le_bytes(c.try_into().unwrap());
                }
                s.last_minute = i64::from_le_bytes(head[24..32].try_into().unwrap());
            }
        } else {
            let _ = f.set_len(0);
            let mut raw = Vec::with_capacity(want as usize);
            raw.extend_from_slice(MAGIC);
            raw.extend_from_slice(&1u32.to_le_bytes());
            raw.extend_from_slice(&(N as u32).to_le_bytes());
            raw.extend_from_slice(&(SLOTS as u32).to_le_bytes());
            raw.extend_from_slice(&0u32.to_le_bytes());
            raw.extend_from_slice(&0i64.to_le_bytes());
            for _ in 0..SLOTS * N {
                raw.extend_from_slice(&f32::NAN.to_le_bytes());
            }
            let _ = f.write_all_at(&raw, 0);
        }
        s.file = Some(f);
        s.cur_minute = now.div_euclid(60);
        // Minutes while the program was not running are gaps.
        s.blank_until(s.cur_minute - 1);
        s
    }

    /// Mark the slots after the last written minute up to `minute` as no
    /// data.
    fn blank_until(&mut self, minute: i64) {
        if self.last_minute <= 0 || minute <= self.last_minute {
            if self.last_minute <= 0 {
                self.last_minute = minute;
            }
            return;
        }
        let gap = (minute - self.last_minute).min(SLOTS as i64);
        for k in 0..gap {
            let m = minute - k;
            let slot = m.rem_euclid(SLOTS as i64) as usize;
            self.data[slot * N..slot * N + N].fill(f32::NAN);
            self.write_slot(slot);
        }
        self.last_minute = minute;
        self.write_header();
    }

    fn write_slot(&self, slot: usize) {
        if let Some(f) = &self.file {
            let mut raw = [0u8; N * 4];
            for (c, v) in raw
                .chunks_exact_mut(4)
                .zip(&self.data[slot * N..slot * N + N])
            {
                c.copy_from_slice(&v.to_le_bytes());
            }
            let _ = f.write_all_at(&raw, HEADER + (slot * N * 4) as u64);
        }
    }

    fn write_header(&self) {
        if let Some(f) = &self.file {
            let _ = f.write_all_at(&self.last_minute.to_le_bytes(), 24);
        }
    }

    /// Add a sample; when a new minute begins, the last one is written.
    pub fn add(&mut self, series: usize, v: f32, now: i64) {
        self.roll(now);
        if v.is_finite() && series < N {
            self.sum[series] += v as f64;
            self.count[series] += 1;
        }
    }

    /// Close the minute that ended (called on every tick and at exit).
    pub fn roll(&mut self, now: i64) {
        let m = now.div_euclid(60);
        if m == self.cur_minute {
            return;
        }
        self.flush();
        self.cur_minute = m;
    }

    /// Write the averages of the current minute.
    pub fn flush(&mut self) {
        if self.count.iter().all(|c| *c == 0) {
            return;
        }
        let minute = self.cur_minute;
        self.blank_until(minute - 1);
        let slot = minute.rem_euclid(SLOTS as i64) as usize;
        for i in 0..N {
            self.data[slot * N + i] = if self.count[i] > 0 {
                (self.sum[i] / self.count[i] as f64) as f32
            } else {
                f32::NAN
            };
        }
        self.sum = [0.0; N];
        self.count = [0; N];
        self.write_slot(slot);
        self.last_minute = self.last_minute.max(minute);
        self.write_header();
    }

    /// Minute `k` of the last 24 hours ending at `now` (0 is 24 h ago).
    pub fn at(&self, series: usize, k: usize, now: i64) -> f32 {
        let end = now.div_euclid(60);
        let m = end - (SLOTS as i64 - 1) + k as i64;
        if m > self.last_minute || m <= self.last_minute - SLOTS as i64 || series >= N {
            return f32::NAN;
        }
        self.data[m.rem_euclid(SLOTS as i64) as usize * N + series]
    }

    pub fn persistent(&self) -> bool {
        self.file.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_keeps_the_last_samples() {
        let mut r = Ring::new(4);
        assert!(r.back(3, 0).is_nan());
        for v in 1..=6 {
            r.push(v as f32);
        }
        assert_eq!(r.len(), 4);
        assert_eq!(r.last(), 6.0);
        assert_eq!(r.back(4, 0), 3.0);
        assert_eq!(r.back(2, 0), 5.0);
        assert!(r.back(6, 0).is_nan());
        assert_eq!(r.back(6, 5), 6.0);
    }

    #[test]
    fn store_survives_reopen_and_marks_gaps() {
        let d = std::env::temp_dir().join(format!("nirusys-hist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let p = d.join("history.bin");
        let t0: i64 = 1_800_000_020 / 60 * 60;
        let mut s = Store::open(&p, t0);
        assert!(s.persistent());
        s.add(0, 10.0, t0);
        s.add(0, 30.0, t0 + 30);
        s.add(1, 50.0, t0 + 30);
        s.roll(t0 + 61);
        assert_eq!(s.at(0, SLOTS - 2, t0 + 61), 20.0);
        assert_eq!(s.at(1, SLOTS - 2, t0 + 61), 50.0);
        drop(s);
        assert_eq!(
            std::fs::metadata(&p).unwrap().len(),
            HEADER + (SLOTS * N * 4) as u64
        );
        // Ten minutes later: the old minute is still there, the gap is NaN.
        let t1 = t0 + 600;
        let mut s = Store::open(&p, t1);
        assert_eq!(s.at(0, SLOTS - 11, t1), 20.0);
        assert!(s.at(0, SLOTS - 5, t1).is_nan());
        s.add(0, 99.0, t1);
        s.flush();
        assert_eq!(s.at(0, SLOTS - 1, t1), 99.0);
        // A day and more later, everything old has gone.
        let s = Store::open(&p, t1 + 2 * 86_400);
        assert!((0..SLOTS).all(|k| s.at(0, k, t1 + 2 * 86_400).is_nan()));
        // A broken file is made again.
        std::fs::write(&p, b"junk").unwrap();
        let s = Store::open(&p, t1);
        assert!(s.persistent());
        assert!(s.at(0, SLOTS - 1, t1).is_nan());
        std::fs::remove_dir_all(d).unwrap();
    }
}
