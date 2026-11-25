//! The busiest processes, from /proc/[pid]/stat. The /proc directory is
//! read with getdents64 into a kept buffer and every process's stat file
//! stays open (up to a budget of descriptors), so a scan of a few hundred
//! processes is a few hundred preads and no allocation. Scanned only while
//! the panel is visible. Kernel threads (often half of all tasks) are read
//! on every fifth scan only.
use super::parse::{fields, u64_of, Name};
use super::root;
use std::time::Instant;

#[derive(Clone, Copy, Debug)]
struct Proc {
    pid: u32,
    name: Name,
    ticks: u64,
    prev: u64,
    /// Seconds since the scanner's epoch of the last two reads.
    at: f64,
    prev_at: f64,
    rss: u64,
    fd: i32,
    gen: u32,
    cpu: f32,
    kthread: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Top {
    pub pid: u32,
    pub name: Name,
    /// Percent of one core.
    pub cpu: f32,
    /// Bytes.
    pub rss: u64,
}

pub struct Procs {
    dir: i32,
    list: Vec<Proc>,
    gen: u32,
    dents: Vec<u8>,
    stat: [u8; 1024],
    budget: usize,
    open: usize,
    epoch: Instant,
    scans: u64,
    page: u64,
    hz: f64,
    pub top_cpu: Vec<Top>,
    pub top_mem: Vec<Top>,
    pub count: usize,
}

/// The parts of a /proc/[pid]/stat line NIRUSYS uses.
pub struct PidStat<'a> {
    pub name: &'a [u8],
    pub ticks: u64,
    pub rss: u64,
    pub kthread: bool,
}

const PF_KTHREAD: u64 = 0x0020_0000;

/// A /proc/[pid]/stat line. The name is between the first "(" and the
/// last ")" (it may contain both).
pub fn parse_pid_stat(b: &[u8]) -> Option<PidStat<'_>> {
    let open = b.iter().position(|&c| c == b'(')?;
    let close = b.iter().rposition(|&c| c == b')')?;
    if close < open {
        return None;
    }
    let name = &b[open + 1..close];
    let mut it = fields(&b[close + 1..]);
    // After ")": state(3) ... flags(9) ... utime(14) stime(15) ... rss(24).
    let flags = u64_of(it.nth(6)?)?;
    let utime = u64_of(it.nth(4)?)?;
    let stime = u64_of(it.next()?)?;
    let rss = u64_of(it.nth(8)?)?;
    Some(PidStat {
        name,
        ticks: utime + stime,
        rss,
        kthread: flags & PF_KTHREAD != 0,
    })
}

impl Default for Procs {
    fn default() -> Self {
        Self::new()
    }
}

impl Procs {
    pub fn new() -> Procs {
        let p = std::ffi::CString::new(root::path("/proc").to_string_lossy().as_bytes())
            .unwrap_or_default();
        let dir = unsafe {
            libc::open(
                p.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        };
        // Leave room for everything else the program opens.
        let mut lim = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) };
        let budget = (lim.rlim_cur as usize).saturating_sub(256).min(2048);
        Procs {
            dir,
            list: Vec::with_capacity(1024),
            gen: 0,
            dents: vec![0; 32768],
            stat: [0; 1024],
            budget,
            open: 0,
            epoch: Instant::now(),
            scans: 0,
            page: unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64,
            hz: unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64,
            top_cpu: Vec::with_capacity(8),
            top_mem: Vec::with_capacity(8),
            count: 0,
        }
    }

    fn open_stat(&self, pid: u32) -> i32 {
        let mut path = [0u8; 24];
        let mut n = 0;
        let mut digits = [0u8; 10];
        let mut d = 0;
        let mut v = pid;
        loop {
            digits[d] = b'0' + (v % 10) as u8;
            d += 1;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        while d > 0 {
            d -= 1;
            path[n] = digits[d];
            n += 1;
        }
        path[n..n + 5].copy_from_slice(b"/stat");
        unsafe {
            libc::openat(
                self.dir,
                path.as_ptr() as *const libc::c_char,
                libc::O_RDONLY | libc::O_CLOEXEC,
            )
        }
    }

    fn read_fd(&mut self, fd: i32) -> usize {
        let n = unsafe {
            libc::pread(
                fd,
                self.stat.as_mut_ptr() as *mut libc::c_void,
                self.stat.len(),
                0,
            )
        };
        n.max(0) as usize
    }

    /// One pass over /proc; the top lists are refreshed.
    pub fn scan(&mut self) {
        if self.dir < 0 {
            return;
        }
        self.scans += 1;
        self.gen = self.gen.wrapping_add(1);
        unsafe { libc::lseek(self.dir, 0, libc::SEEK_SET) };
        loop {
            let n = unsafe {
                libc::syscall(
                    libc::SYS_getdents64,
                    self.dir,
                    self.dents.as_mut_ptr(),
                    self.dents.len(),
                )
            };
            if n <= 0 {
                break;
            }
            let mut off = 0usize;
            while off + 19 < n as usize {
                let reclen =
                    u16::from_ne_bytes([self.dents[off + 16], self.dents[off + 17]]) as usize;
                if reclen == 0 {
                    break;
                }
                let name_at = off + 19;
                let mut pid: u32 = 0;
                let mut ok = true;
                let mut i = name_at;
                while i < off + reclen && self.dents[i] != 0 {
                    let c = self.dents[i];
                    if !c.is_ascii_digit() {
                        ok = false;
                        break;
                    }
                    pid = pid.wrapping_mul(10).wrapping_add((c - b'0') as u32);
                    i += 1;
                }
                off += reclen;
                if ok && pid > 0 {
                    self.visit(pid);
                }
            }
        }
        // Gone processes: close their files.
        let gen = self.gen;
        let mut closed = 0;
        self.list.retain(|p| {
            if p.gen != gen {
                if p.fd >= 0 {
                    unsafe { libc::close(p.fd) };
                    closed += 1;
                }
                false
            } else {
                true
            }
        });
        self.open -= closed;
        self.count = self.list.len();
        for p in self.list.iter_mut() {
            let dt = p.at - p.prev_at;
            p.cpu = if dt > 0.0 && p.prev_at > 0.0 {
                (p.ticks.saturating_sub(p.prev) as f64 / self.hz / dt * 100.0) as f32
            } else {
                0.0
            };
        }
        top(&self.list, &mut self.top_cpu, |c, _| c as f64);
        top(&self.list, &mut self.top_mem, |_, r| r as f64);
    }

    fn visit(&mut self, pid: u32) {
        let at = self.list.binary_search_by_key(&pid, |p| p.pid);
        let idx = match at {
            Ok(i) => i,
            Err(i) => {
                let fd = if self.open < self.budget {
                    let fd = self.open_stat(pid);
                    if fd >= 0 {
                        self.open += 1;
                    }
                    fd
                } else {
                    -1
                };
                self.list.insert(
                    i,
                    Proc {
                        pid,
                        name: Name::default(),
                        ticks: 0,
                        prev: 0,
                        at: 0.0,
                        prev_at: 0.0,
                        rss: 0,
                        fd,
                        gen: 0,
                        cpu: 0.0,
                        kthread: false,
                    },
                );
                i
            }
        };
        // A kernel thread is read on every fifth scan only.
        if self.list[idx].kthread && self.scans % 5 != 0 {
            self.list[idx].gen = self.gen;
            return;
        }
        let kept = self.list[idx].fd;
        let (fd, temp) = if kept >= 0 {
            (kept, false)
        } else {
            (self.open_stat(pid), true)
        };
        if fd < 0 {
            return;
        }
        let n = self.read_fd(fd);
        if temp {
            unsafe { libc::close(fd) };
        }
        let page = self.page;
        let at = self.epoch.elapsed().as_secs_f64();
        let Some(st) = parse_pid_stat(&self.stat[..n]) else {
            return;
        };
        let p = &mut self.list[idx];
        if p.gen == 0 {
            p.name = Name::new(st.name);
            p.kthread = st.kthread;
            p.prev_at = 0.0;
        } else {
            p.prev = p.ticks;
            p.prev_at = p.at;
        }
        p.at = at;
        p.ticks = st.ticks;
        p.rss = st.rss * page;
        p.gen = self.gen;
    }
}

fn top(list: &[Proc], out: &mut Vec<Top>, key: impl Fn(f32, u64) -> f64) {
    out.clear();
    for p in list {
        let k = key(p.cpu, p.rss);
        if k <= 0.0 {
            continue;
        }
        let pos = out
            .iter()
            .position(|t| k > key(t.cpu, t.rss))
            .unwrap_or(out.len());
        if pos < 5 {
            if out.len() == 5 {
                out.pop();
            }
            out.insert(
                pos,
                Top {
                    pid: p.pid,
                    name: p.name,
                    cpu: p.cpu,
                    rss: p.rss,
                },
            );
        }
    }
}

impl Drop for Procs {
    fn drop(&mut self) {
        for p in &self.list {
            if p.fd >= 0 {
                unsafe { libc::close(p.fd) };
            }
        }
        if self.dir >= 0 {
            unsafe { libc::close(self.dir) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pid_stat_with_odd_names() {
        let l = b"1234 (Web Content (x)) S 1 1234 1234 0 -1 4194560 100 0 0 0 250 50 0 0 20 0 30 0 123456 1000000 2560 18446744073709551615";
        let st = parse_pid_stat(l).unwrap();
        assert_eq!(st.name, b"Web Content (x)");
        assert_eq!(st.ticks, 300);
        assert_eq!(st.rss, 2560);
        assert!(!st.kthread);
        let k = b"57 (kworker/3:1-events) I 2 0 0 0 -1 69238880 0 0 0 0 7 30 0 0 20 0 1 0 140 0 0 18446744073709551615";
        let st = parse_pid_stat(k).unwrap();
        assert!(st.kthread);
        assert_eq!(st.ticks, 37);
        assert!(parse_pid_stat(b"12 (x").is_none());
    }

    #[test]
    fn scans_this_process() {
        let mut p = Procs::new();
        p.scan();
        assert!(p.count > 0);
        // Our own memory makes the memory list non-empty.
        assert!(!p.top_mem.is_empty());
        let mut x = 0u64;
        for i in 0..20_000_000u64 {
            x = x.wrapping_add(i * i);
        }
        std::hint::black_box(x);
        p.scan();
        assert!(p.top_mem.len() <= 5);
        assert!(p.top_mem.windows(2).all(|w| w[0].rss >= w[1].rss));
        assert!(p.top_cpu.windows(2).all(|w| w[0].cpu >= w[1].cpu));
    }
}
