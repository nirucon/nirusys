//! Memory: /proc/meminfo, zram (/sys/block/zram*/mm_stat) and pressure
//! stall information (/proc/pressure/*).
use super::parse::{fields, lines, u64_of};

/// Bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MemInfo {
    pub total: u64,
    pub free: u64,
    pub available: u64,
    pub buffers: u64,
    pub cached: u64,
    pub shmem: u64,
    pub sreclaimable: u64,
    pub swap_total: u64,
    pub swap_free: u64,
    pub dirty: u64,
}

impl MemInfo {
    /// What programs use: total minus available (the kernel's estimate).
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }
    /// Page cache that can be dropped (cached + reclaimable slab - shmem).
    pub fn cache(&self) -> u64 {
        (self.cached + self.sreclaimable).saturating_sub(self.shmem)
    }
    pub fn swap_used(&self) -> u64 {
        self.swap_total.saturating_sub(self.swap_free)
    }
    pub fn used_pct(&self) -> f32 {
        pct(self.used(), self.total)
    }
    pub fn swap_pct(&self) -> f32 {
        pct(self.swap_used(), self.swap_total)
    }
}

pub fn pct(a: u64, b: u64) -> f32 {
    if b == 0 {
        0.0
    } else {
        (a as f64 * 100.0 / b as f64) as f32
    }
}

pub fn parse_meminfo(buf: &[u8], m: &mut MemInfo) -> bool {
    let mut seen = false;
    let mut have_avail = false;
    for line in lines(buf) {
        let mut it = fields(line);
        let (Some(k), Some(v)) = (it.next(), it.next().and_then(u64_of)) else {
            continue;
        };
        let v = v * 1024;
        match k {
            b"MemTotal:" => {
                m.total = v;
                seen = true;
            }
            b"MemFree:" => m.free = v,
            b"MemAvailable:" => {
                m.available = v;
                have_avail = true;
            }
            b"Buffers:" => m.buffers = v,
            b"Cached:" => m.cached = v,
            b"Shmem:" => m.shmem = v,
            b"SReclaimable:" => m.sreclaimable = v,
            b"SwapTotal:" => m.swap_total = v,
            b"SwapFree:" => m.swap_free = v,
            b"Dirty:" => m.dirty = v,
            _ => {}
        }
    }
    if seen && !have_avail {
        // Kernels before 3.14.
        m.available = m.free + m.buffers + m.cache();
    }
    seen
}

/// One zram device from mm_stat (bytes).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Zram {
    pub orig: u64,
    pub compr: u64,
    pub mem_used: u64,
}

impl Zram {
    /// How much the data shrank: original size over memory used.
    pub fn ratio(&self) -> f32 {
        let d = if self.mem_used > 0 {
            self.mem_used
        } else {
            self.compr
        };
        if d == 0 {
            0.0
        } else {
            self.orig as f32 / d as f32
        }
    }
}

pub fn parse_mm_stat(buf: &[u8]) -> Option<Zram> {
    let mut it = fields(buf).map(u64_of);
    Some(Zram {
        orig: it.next()??,
        compr: it.next()??,
        mem_used: it.next()??,
    })
}

/// The algorithm in use from comp_algorithm ("lzo [lz4] zstd").
pub fn zram_algorithm(s: &str) -> Option<String> {
    let a = s.split_whitespace().find(|w| w.starts_with('['))?;
    Some(a.trim_matches(['[', ']']).to_string())
}

/// avg10 and avg60 of the "some" and "full" lines, in percent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pressure {
    pub some10: f32,
    pub some60: f32,
    pub full10: f32,
    pub full60: f32,
}

pub fn parse_pressure(buf: &[u8]) -> Option<Pressure> {
    let mut p = Pressure::default();
    let mut any = false;
    for line in lines(buf) {
        let mut it = fields(line);
        let kind = it.next()?;
        let (mut a10, mut a60) = (0.0, 0.0);
        for f in it {
            if let Some(v) = f.strip_prefix(b"avg10=") {
                a10 = super::parse::f64_of(v).unwrap_or(0.0) as f32;
            } else if let Some(v) = f.strip_prefix(b"avg60=") {
                a60 = super::parse::f64_of(v).unwrap_or(0.0) as f32;
            }
        }
        match kind {
            b"some" => {
                p.some10 = a10;
                p.some60 = a60;
                any = true;
            }
            b"full" => {
                p.full10 = a10;
                p.full60 = a60;
            }
            _ => {}
        }
    }
    any.then_some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMINFO: &str = "MemTotal:       16000000 kB
MemFree:         2000000 kB
MemAvailable:    9000000 kB
Buffers:          300000 kB
Cached:          6000000 kB
SwapCached:            0 kB
Shmem:            500000 kB
SReclaimable:     400000 kB
SwapTotal:       8000000 kB
SwapFree:        6000000 kB
Dirty:              1234 kB
";

    #[test]
    fn meminfo() {
        let mut m = MemInfo::default();
        assert!(parse_meminfo(MEMINFO.as_bytes(), &mut m));
        assert_eq!(m.total, 16_000_000 * 1024);
        assert_eq!(m.used(), 7_000_000 * 1024);
        assert_eq!(m.cache(), 5_900_000 * 1024);
        assert_eq!(m.swap_used(), 2_000_000 * 1024);
        assert!((m.used_pct() - 43.75).abs() < 0.01);
        assert!((m.swap_pct() - 25.0).abs() < 0.01);
        let mut old = MemInfo::default();
        parse_meminfo(
            b"MemTotal: 1000 kB\nMemFree: 100 kB\nCached: 200 kB\n",
            &mut old,
        );
        assert_eq!(old.available, 300 * 1024);
    }

    #[test]
    fn zram_mm_stat() {
        let z = parse_mm_stat(b"  2147483648   536870912   629145600        0   700000000     1234      0      12      3\n")
            .unwrap();
        assert_eq!(z.orig, 2147483648);
        assert!((z.ratio() - 3.413).abs() < 0.01);
        assert!(parse_mm_stat(b"1 2").is_none());
        assert_eq!(zram_algorithm("lzo lzo-rle [zstd] lz4\n").unwrap(), "zstd");
    }

    #[test]
    fn pressure() {
        let p = parse_pressure(
            b"some avg10=1.50 avg60=0.75 avg300=0.10 total=377250583\nfull avg10=0.20 avg60=0.05 avg300=0.00 total=327991761\n",
        )
        .unwrap();
        assert!((p.some10 - 1.5).abs() < 1e-6);
        assert!((p.full60 - 0.05).abs() < 1e-6);
        // /proc/pressure/cpu has only "some" on older kernels.
        let c = parse_pressure(b"some avg10=3.00 avg60=2.00 avg300=1.00 total=1\n").unwrap();
        assert_eq!(c.full10, 0.0);
        assert!(parse_pressure(b"").is_none());
    }
}
