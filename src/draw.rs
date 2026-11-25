//! The panels, the header, the widget and mini strips, and the help screen.
//! Every function draws into whatever tile the canvas is set to (drawing
//! outside it is clipped away cheaply) and returns the height it used, so
//! the same code measures a panel (with an empty tile) and paints it.
use crate::gui::canvas::Rect;
use crate::gui::paint::{auto_max, fmt_value, title_h, Graph, GraphCache, Painter, Unit};
use crate::gui::pixfont;
use crate::gui::theme::blend;
use nirusys::config::Config;
use nirusys::fmt;
use nirusys::history::SLOTS;
use nirusys::monitor::Monitor;
use nirusys::sys::hwmon::Kind as SKind;
use nirusys::sys::info;
use nirusys::worker::Slow;
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelKind {
    Cpu,
    Memory,
    Disks,
    Network,
    Gpu,
    Sensors,
    Battery,
    Processes,
    System,
}

impl PanelKind {
    pub fn from_name(s: &str) -> Option<PanelKind> {
        Some(match s {
            "cpu" => PanelKind::Cpu,
            "memory" => PanelKind::Memory,
            "disks" => PanelKind::Disks,
            "network" => PanelKind::Network,
            "gpu" => PanelKind::Gpu,
            "sensors" => PanelKind::Sensors,
            "battery" => PanelKind::Battery,
            "processes" => PanelKind::Processes,
            "system" => PanelKind::System,
            _ => return None,
        })
    }
    pub fn title(self) -> &'static str {
        match self {
            PanelKind::Cpu => "CPU",
            PanelKind::Memory => "MEMORY",
            PanelKind::Disks => "DISKS",
            PanelKind::Network => "NETWORK",
            PanelKind::Gpu => "GPU",
            PanelKind::Sensors => "SENSORS",
            PanelKind::Battery => "BATTERY",
            PanelKind::Processes => "PROCESSES",
            PanelKind::System => "SYSTEM",
        }
    }
    /// The worker's visibility bit.
    pub fn bit(self) -> u32 {
        1 << (self as u32)
    }
}

/// A series a graph shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src {
    Cpu,
    Mem,
    Disk(usize),
    Net(usize),
    Gpu(usize),
    Temp,
    Power,
}

/// What the pointer can rest on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Graph(Src, Rect),
    Core(usize),
    Fs(usize),
    Birth,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    pub panel: usize,
    pub r: Rect,
    pub what: What,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Full,
    Widget,
    Mini,
}

pub struct Ui {
    pub mode: Mode,
    pub panels: Vec<PanelKind>,
    pub collapsed: Vec<bool>,
    pub rects: Vec<Rect>,
    pub header: Rect,
    pub hover: Option<(i32, i32)>,
    pub day: bool,
    pub help: bool,
    pub blink: bool,
    pub wm: String,
    pub error: Option<String>,
    pub fahrenheit: bool,
    pub width: i32,
    pub height: i32,
    pub content_h: i32,
    pub scroll: i32,
}

pub struct Ctx<'a> {
    pub caches: &'a mut Vec<(Src, GraphCache)>,
    pub m: &'a Monitor,
    pub slow: &'a Slow,
    pub ui: &'a Ui,
    pub cfg: &'a Config,
    pub zones: &'a mut Vec<Zone>,
    pub panel: usize,
    pub now: i64,
}

impl Ctx<'_> {
    fn zone(&mut self, r: Rect, what: What) {
        let z = Zone {
            panel: self.panel,
            r,
            what,
        };
        if !self.zones.contains(&z) {
            self.zones
                .retain(|o| !(o.panel == z.panel && o.what == z.what));
            self.zones.push(z);
        }
    }
    fn compact(&self) -> bool {
        self.ui.mode != Mode::Full
    }
    fn temp(&self, s: &mut String, c: f64) {
        fmt::temp(s, c, self.ui.fahrenheit);
    }
}

const PAD: i32 = 9;

/// The value of column `i` of `n` of a graph's series `s`.
pub fn src_get(m: &Monitor, src: Src, day: bool, now: i64, s: usize, n: usize, i: usize) -> f32 {
    if day {
        let series = match (src, s) {
            (Src::Cpu, 0) => 0,
            (Src::Cpu, _) => return f32::NAN,
            (Src::Mem, 0) => 1,
            (Src::Mem, _) => 2,
            (Src::Disk(_), 0) => 5,
            (Src::Disk(_), _) => 6,
            (Src::Net(_), 0) => 3,
            (Src::Net(_), _) => 4,
            (Src::Gpu(_), _) => 8,
            (Src::Temp, _) => 7,
            (Src::Power, _) => 10,
        };
        // Columns of minutes: the mean of each bucket.
        let a = i * SLOTS / n.max(1);
        let b = ((i + 1) * SLOTS / n.max(1)).max(a + 1).min(SLOTS);
        let (mut sum, mut cnt) = (0f32, 0);
        for k in a..b {
            let v = m.store.at(series, k, now);
            if v.is_finite() {
                sum += v;
                cnt += 1;
            }
        }
        return if cnt > 0 { sum / cnt as f32 } else { f32::NAN };
    }
    let ring = match (src, s) {
        (Src::Cpu, 0) => &m.h_cpu,
        (Src::Cpu, _) => &m.h_iowait,
        (Src::Mem, 0) => &m.h_mem,
        (Src::Mem, _) => &m.h_swap,
        (Src::Disk(d), 0) => match m.disks.get(d) {
            Some(x) => &x.h_read,
            None => return f32::NAN,
        },
        (Src::Disk(d), _) => match m.disks.get(d) {
            Some(x) => &x.h_write,
            None => return f32::NAN,
        },
        (Src::Net(d), 0) => match m.ifaces.get(d) {
            Some(x) => &x.h_rx,
            None => return f32::NAN,
        },
        (Src::Net(d), _) => match m.ifaces.get(d) {
            Some(x) => &x.h_tx,
            None => return f32::NAN,
        },
        (Src::Gpu(g), _) => match m.gpus.get(g) {
            Some(x) => &x.h_busy,
            None => return f32::NAN,
        },
        (Src::Temp, _) => &m.h_temp,
        (Src::Power, _) => &m.h_power,
    };
    ring.back(n, i)
}

/// Draw a graph of `src` in `r` and register it for hovering.
fn graph(p: &mut Painter, cx: &mut Ctx, r: Rect, src: Src, unit: Unit, two: bool, mirror: bool) {
    cx.zone(r, What::Graph(src, r));
    if !p.sees(r) {
        return;
    }
    let (m, day, now) = (cx.m, cx.ui.day, cx.now);
    let n = r.w.max(1) as usize;
    let get = |s: usize, i: usize| src_get(m, src, day, now, s, n, i);
    let mut peak = 0f32;
    let mut main_peak: Option<(usize, f32)> = None;
    for s in 0..if two { 2 } else { 1 } {
        for i in 0..n {
            let v = get(s, i);
            if v.is_finite() && v > peak {
                peak = v;
            }
            if s == 0 && v.is_finite() && main_peak.is_none_or(|(_, b)| v > b) {
                main_peak = Some((i, v));
            }
        }
    }
    let g = Graph {
        r,
        max: auto_max(unit, peak),
        two,
        mirror,
        c1: p.c.accent,
        c2: p.c.second,
        unit,
        grid: if day { (n as u64 / 8).max(1) } else { 60 },
        stamp: if day { (now / 60) as u64 } else { m.samples },
        label: r.h >= 30,
        peak: main_peak,
        scroll: !day,
    };
    let i = match cx.caches.iter().position(|(s, _)| *s == src) {
        Some(i) => i,
        None => {
            cx.caches.push((src, GraphCache::default()));
            cx.caches.len() - 1
        }
    };
    p.graph(&g, &get, Some(&mut cx.caches[i].1));
}

fn kv(p: &mut Painter, x: i32, y: i32, k: &str, v: &str) -> i32 {
    let c = *p.c;
    let a = p.small_text(x, y + 1, k, c.muted);
    let b = p.text(x + a + 4, y, v, c.fg);
    a + 4 + b
}

// ------------------------------------------------------------------ header

pub fn header(p: &mut Painter, cx: &mut Ctx, r: Rect, s: &mut String) -> i32 {
    let c = *p.c;
    let m = cx.m;
    let compact = cx.compact();
    let h = if compact { 46 } else { 74 };
    let r = Rect::new(r.x, r.y, r.w, h);
    if !p.sees(r) {
        return h;
    }
    p.fill(r, c.bg);
    let (y, mo, d, hh, mi, ss, _) = info::local(cx.now);
    let x0 = r.x + PAD + 2;
    let scale = 2;
    let ty = r.y + 8;
    // The host name, upper case, with a blinking block cursor.
    s.clear();
    for ch in m.host.chars() {
        s.push(ch.to_ascii_uppercase());
    }
    let host_w = p.head(x0, ty, s, scale, c.accent);
    if cx.ui.blink {
        p.fill(
            Rect::new(x0 + host_w + 4, ty, 8 * scale - 4, 8 * scale),
            c.accent,
        );
    }
    // The clock and the ISO week on the right.
    s.clear();
    let _ = write!(s, "{hh:02}:{mi:02}:{ss:02}");
    let cw = pixfont::width(s, scale);
    pixfont::draw(p.cv, r.right() - PAD - cw, ty, s, scale, c.fg);
    let (_, week) = info::iso_week(y, mo, d);
    const DAYS: [&str; 7] = ["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"];
    const MONTHS: [&str; 12] = [
        "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
    ];
    let wd = info::weekday(info::days_from_civil(y, mo, d));
    s.clear();
    let _ = write!(
        s,
        "W{week:02} {} {d:02} {} {y}",
        DAYS[(wd as usize + 6) % 7],
        MONTHS[(mo as usize).clamp(1, 12) - 1]
    );
    let dw = pixfont::width(s, 1);
    let dx = r.right() - PAD - cw - 14 - dw;
    if compact {
        // Below the host name in a narrow widget.
        pixfont::draw(p.cv, x0, ty + 20, s, 1, c.muted);
    } else {
        pixfont::draw(p.cv, dx, ty + 4, s, 1, c.muted);
    }
    if compact {
        s.clear();
        s.push_str("up ");
        fmt::duration(s, m.uptime);
        let _ = write!(s, "  load {:.2}", m.load.one);
        p.small_r(r.right() - PAD, ty + 20, s, c.muted);
        crt_line(p, r.x, r.bottom() - 4, r.w);
        return h;
    }
    // The facts line.
    let mut x = x0;
    let ly = ty + 22;
    let sep = |p: &mut Painter, x: &mut i32| {
        p.fill(Rect::new(*x + 4, ly + p.small.height / 2, 3, 3), c.border);
        *x += 11;
    };
    x += p.small_text(x, ly, &m.os.pretty, c.fg);
    sep(p, &mut x);
    s.clear();
    let _ = write!(s, "Linux {}", m.kernel);
    x += p.small_text(x, ly, s, c.fg);
    if let Some(v) = &cx.slow.nirux_version {
        sep(p, &mut x);
        s.clear();
        let _ = write!(s, "NIRUX {v}");
        x += p.small_text(x, ly, s, c.fg);
    }
    if !cx.ui.wm.is_empty() {
        sep(p, &mut x);
        x += p.small_text(x, ly, &cx.ui.wm, c.fg);
    }
    sep(p, &mut x);
    s.clear();
    s.push_str("up ");
    fmt::duration(s, m.uptime);
    x += p.small_text(x, ly, s, c.fg);
    sep(p, &mut x);
    s.clear();
    let _ = write!(
        s,
        "load {:.2} {:.2} {:.2}",
        m.load.one, m.load.five, m.load.fifteen
    );
    x += p.small_text(x, ly, s, c.fg);
    sep(p, &mut x);
    s.clear();
    let _ = write!(s, "{} tasks", m.load.tasks);
    p.small_text(x, ly, s, c.fg);
    // The birth line.
    let by = ly + p.small_h() + 2;
    s.clear();
    birth_text(s, cx.slow, cx.now);
    let bw = p.small_text(x0, by, s, c.muted);
    cx.zone(Rect::new(x0, by, bw, p.small_h()), What::Birth);
    heartbeat(
        p,
        Rect::new(r.right() - PAD - 96, by - 2, 96, 14),
        m.samples,
        cx.ui.blink,
    );
    crt_line(p, r.x, r.bottom() - 5, r.w);
    h
}

/// "installed 2024-03-02, 1 y 268 d ago".
pub fn birth_text(s: &mut String, slow: &Slow, now: i64) {
    match &slow.birth {
        Some(w) => {
            let (y, m, d) = info::civil_from_days(w.time.div_euclid(86_400));
            let (ny, nm, nd, ..) = info::local(now);
            let (ay, ad) = info::age((y, m, d), (ny, nm, nd));
            let _ = write!(s, "installed {y}-{m:02}-{d:02}, ");
            if ay > 0 {
                let _ = write!(s, "{ay} y ");
            }
            let _ = write!(s, "{ad} d ago");
        }
        None if slow.birth_done => s.push_str("installed: unknown"),
        None => s.push_str("installed: …"),
    }
}

/// A CRT-ish rule: a bright line with a soft glow above and below.
fn crt_line(p: &mut Painter, x: i32, y: i32, w: i32) {
    let c = *p.c;
    p.tint(Rect::new(x, y - 2, w, 1), c.accent, 30);
    p.tint(Rect::new(x, y - 1, w, 1), c.accent, 80);
    p.fill(Rect::new(x, y, w, 1), c.accent);
    p.tint(Rect::new(x, y + 1, w, 1), c.accent, 80);
    p.tint(Rect::new(x, y + 2, w, 1), c.accent, 30);
    // Brighter dashes, like a scan that passed.
    let mut dx = x + 6;
    while dx < x + w {
        p.tint(Rect::new(dx, y, 2, 1), 0xffffff, 90);
        dx += 23;
    }
}

/// A little ECG trace that beats once per sample.
fn heartbeat(p: &mut Painter, r: Rect, samples: u64, on: bool) {
    let c = *p.c;
    if !p.sees(r) {
        return;
    }
    const BEAT: [i32; 12] = [0, 0, 1, 0, -2, 6, -4, 0, 1, 1, 0, 0];
    let mid = r.y + r.h / 2;
    let shift = (samples % 12) as i32;
    let mut prev = mid;
    for i in 0..r.w {
        let k = ((i + shift * 8) / 2).rem_euclid(48);
        let v = if k < 12 { BEAT[k as usize] } else { 0 };
        let y = mid - v;
        let fade = 40 + 200 * i as u32 / r.w as u32;
        p.cv.vgrad(r.x + i, prev.min(y), prev.max(y) + 1, c.accent, fade, fade);
        prev = y;
    }
    let dot = if on { c.err } else { blend(c.err, c.bg, 0.6) };
    p.fill(Rect::new(r.right() + 3, mid - 2, 5, 5), dot);
}

// ------------------------------------------------------------------ panels

pub fn summary(cx: &Ctx, kind: PanelKind, s: &mut String) {
    let m = cx.m;
    s.clear();
    match kind {
        PanelKind::Cpu => {
            let _ = write!(s, "{:.0} %", m.cpu.busy);
            if let Some(t) = m.cpu_temp_value() {
                s.push_str("  ");
                cx.temp(s, t);
            }
        }
        PanelKind::Memory => {
            fmt::bytes(s, m.mem.used() as f64);
            s.push_str(" / ");
            fmt::bytes(s, m.mem.total as f64);
        }
        PanelKind::Disks => {
            let r: f32 = m.disks.iter().map(|d| d.read).sum();
            let w: f32 = m.disks.iter().map(|d| d.write).sum();
            s.push_str("R ");
            fmt::short(s, r as f64);
            s.push_str("  W ");
            fmt::short(s, w as f64);
        }
        PanelKind::Network => {
            let rx: f32 = m.ifaces.iter().filter(|f| f.up).map(|f| f.rx).sum();
            let tx: f32 = m.ifaces.iter().filter(|f| f.up).map(|f| f.tx).sum();
            s.push_str("↓ ");
            fmt::short(s, rx as f64);
            s.push_str("  ↑ ");
            fmt::short(s, tx as f64);
        }
        PanelKind::Gpu => {
            if let Some(b) = m
                .gpus
                .first()
                .and_then(|g| g.s.busy)
                .or_else(|| cx.slow.nvidia.first().and_then(|n| n.sample.busy))
            {
                let _ = write!(s, "{b:.0} %");
            }
        }
        PanelKind::Sensors => {
            if let Some(t) = m.cpu_temp_value() {
                s.push_str("cpu ");
                cx.temp(s, t);
            }
        }
        PanelKind::Battery => {
            if let Some(b) = m.bats.first() {
                if let Some(pc) = b.percent() {
                    let _ = write!(s, "{pc:.0} %");
                }
                if let Some(pw) = b.power.filter(|p| *p > 0.05) {
                    let _ = write!(s, "  {pw:.1} W");
                }
            } else if m.on_ac == Some(true) {
                s.push_str("on AC");
            }
        }
        PanelKind::Processes => {
            let _ = write!(s, "{} tasks", m.load.tasks);
        }
        PanelKind::System => {
            if let Some(f) = &cx.slow.failed {
                if f.is_empty() {
                    s.push_str("all services ok");
                } else {
                    let _ = write!(s, "{} failed", f.len());
                }
            }
        }
    }
}

pub fn panel(
    p: &mut Painter,
    cx: &mut Ctx,
    kind: PanelKind,
    r: Rect,
    collapsed: bool,
    s: &mut String,
) -> i32 {
    summary(cx, kind, s);
    let idx = if cx.ui.mode == Mode::Full {
        Some(cx.panel)
    } else {
        None
    };
    let top = p.panel(r, idx, kind.title(), s, collapsed);
    if collapsed {
        return title_h() + 2;
    }
    let inner = Rect::new(r.x + PAD, top, r.w - 2 * PAD, r.h - (top - r.y));
    let used = match kind {
        PanelKind::Cpu => cpu(p, cx, inner, s),
        PanelKind::Memory => memory(p, cx, inner, s),
        PanelKind::Disks => disks(p, cx, inner, s),
        PanelKind::Network => network(p, cx, inner, s),
        PanelKind::Gpu => gpu(p, cx, inner, s),
        PanelKind::Sensors => sensors(p, cx, inner, s),
        PanelKind::Battery => battery(p, cx, inner, s),
        PanelKind::Processes => processes(p, cx, inner, s),
        PanelKind::System => system(p, cx, inner, s),
    };
    (top - r.y) + used + PAD - 2
}

fn none_line(p: &mut Painter, r: Rect, msg: &str) -> i32 {
    let c = *p.c;
    p.small_text(r.x, r.y + 2, msg, c.muted);
    p.small_h() + 4
}

fn cpu(p: &mut Painter, cx: &mut Ctx, r: Rect, s: &mut String) -> i32 {
    let c = *p.c;
    let m = cx.m;
    let lh = p.line_h();
    let mut y = r.y;
    if !cx.compact() {
        p.text_fit(r.x, y, &m.cpu_model, r.w * 3 / 5, c.fg);
        s.clear();
        let _ = write!(s, "{} threads", m.ncores);
        if !m.governor.is_empty() {
            let _ = write!(s, " · {}", m.governor);
        }
        p.small_r(r.right(), y + 2, s, c.muted);
        y += lh + 2;
    }
    let gh = if cx.compact() { 40 } else { 64 };
    graph(
        p,
        cx,
        Rect::new(r.x, y, r.w, gh),
        Src::Cpu,
        Unit::Pct,
        true,
        false,
    );
    y += gh + 4;
    // The split of the interval.
    let mut x = r.x;
    let u = m.cpu;
    for (k, v) in [
        ("usr", u.user),
        ("sys", u.system),
        ("io", u.iowait),
        ("irq", u.irq),
        ("st", u.steal),
    ] {
        if cx.compact() && (k == "irq" || k == "st") {
            continue;
        }
        s.clear();
        let _ = write!(s, "{v:.1}");
        x += kv(p, x, y, k, s) + 10;
    }
    if !cx.compact() {
        s.clear();
        s.push_str("ctx ");
        let _ = write_k(s, m.ctxt_rate);
        s.push_str("/s · int ");
        let _ = write_k(s, m.intr_rate);
        s.push_str("/s");
        if x + p.small_w(s) < r.right() {
            p.small_r(r.right(), y + 1, s, c.muted);
        }
    }
    y += lh + 2;
    // The cores.
    let n = m.ncores;
    if cx.compact() {
        // An equalizer: one thin column per core.
        let eh = 22;
        let gap = if n > 32 { 1 } else { 2 };
        let bw = ((r.w - (n as i32 - 1) * gap) / n.max(1) as i32).max(1);
        let total = bw * n as i32 + gap * (n as i32 - 1);
        let x0 = r.x + (r.w - total) / 2;
        for i in 0..n {
            let busy = m.cores.get(i).map_or(0.0, |u| u.busy);
            let x = x0 + i as i32 * (bw + gap);
            let cell = Rect::new(x, y, bw, eh);
            cx.zone(cell, What::Core(i));
            p.fill(cell, c.graph);
            let h = ((busy / 100.0) * eh as f32).round() as i32;
            if h > 0 {
                p.cv.vgrad(x, y + eh - h, y + eh, c.level(busy, 70.0, 90.0), 255, 140);
                for k in 1..bw {
                    p.cv.vgrad(
                        x + k,
                        y + eh - h,
                        y + eh,
                        c.level(busy, 70.0, 90.0),
                        255,
                        140,
                    );
                }
            }
        }
        return y + eh + 2 - r.y;
    }
    let cols = if r.w > 640 && n > 8 {
        3
    } else if r.w > 340 {
        2
    } else {
        1
    };
    let rows = n.div_ceil(cols);
    let cell_w = (r.w - (cols as i32 - 1) * 12) / cols as i32;
    let rh = 14;
    for i in 0..n {
        let col = (i / rows) as i32;
        let row = (i % rows) as i32;
        let cxp = r.x + col * (cell_w + 12);
        let cy = y + row * rh;
        let cell = Rect::new(cxp, cy, cell_w, rh - 2);
        cx.zone(cell, What::Core(i));
        if !p.sees(cell) {
            continue;
        }
        s.clear();
        let _ = write!(s, "{i:02}");
        pixfont::draw(p.cv, cxp, cy + (rh - 2 - 8) / 2, s, 1, c.muted);
        let busy = m.cores.get(i).map_or(0.0, |u| u.busy);
        let bx = cxp + 20;
        let freq_w = 44;
        let pct_w = 34;
        let spark_w = (cell_w / 3).min(90);
        let bw = (cell_w - 20 - pct_w - freq_w - spark_w - 6).max(10);
        p.bar(
            Rect::new(bx, cy + 2, bw, rh - 6),
            busy / 100.0,
            c.level(busy, 70.0, 90.0),
        );
        s.clear();
        let _ = write!(s, "{busy:3.0}%");
        p.small_r(bx + bw + pct_w, cy + (rh - 2 - p.small.height) / 2, s, c.fg);
        if freq_w > 0 {
            s.clear();
            let f = m.freqs.get(i).copied().unwrap_or(0);
            if f > 0 {
                let _ = write!(s, "{:.1}G", f as f64 / 1e6);
            }
            p.small_r(
                bx + bw + pct_w + freq_w,
                cy + (rh - 2 - p.small.height) / 2,
                s,
                c.muted,
            );
        }
        if spark_w > 0 {
            let sr = Rect::new(cxp + cell_w - spark_w, cy + 1, spark_w, rh - 4);
            let ring = &m.h_cores[i];
            let n = sr.w as usize;
            p.spark(sr, 100.0, c.accent, &|k| ring.back(n, k));
        }
    }
    y += rows as i32 * rh;
    y - r.y
}

fn write_k(s: &mut String, v: f32) -> std::fmt::Result {
    if v >= 1e6 {
        write!(s, "{:.1}M", v / 1e6)
    } else if v >= 1e3 {
        write!(s, "{:.1}k", v / 1e3)
    } else {
        write!(s, "{v:.0}")
    }
}

fn memory(p: &mut Painter, cx: &mut Ctx, r: Rect, s: &mut String) -> i32 {
    let c = *p.c;
    let m = cx.m;
    let mi = &m.mem;
    let lh = p.line_h();
    let mut y = r.y;
    let t = mi.total.max(1) as f32;
    let used = mi.used() as f32 / t;
    let cache = mi.cache() as f32 / t;
    let buf = mi.buffers as f32 / t;
    p.stack(
        Rect::new(r.x, y + 1, r.w, 12),
        &[
            (used, c.accent),
            (buf, blend(c.accent, c.panel, 0.35)),
            (cache, blend(c.accent, c.panel, 0.62)),
        ],
    );
    y += 17;
    let mut x = r.x;
    for (k, v) in [
        ("used", mi.used()),
        ("cache", mi.cache()),
        ("buf", mi.buffers),
        ("avail", mi.available),
    ] {
        if cx.compact() && k == "buf" {
            continue;
        }
        s.clear();
        fmt::bytes(s, v as f64);
        let w = kv(p, x, y, k, s);
        x += w + 12;
    }
    y += lh + 2;
    if mi.swap_total > 0 {
        let w0 = p.small_text(r.x, y + 1, "swap", c.muted);
        s.clear();
        fmt::bytes(s, mi.swap_used() as f64);
        s.push_str(" / ");
        fmt::bytes(s, mi.swap_total as f64);
        let tw = p.small_w(s);
        let bx = r.x + w0 + 8;
        let pct = mi.swap_pct();
        p.bar(
            Rect::new(bx, y + 3, (r.w - w0 - 16 - tw).max(10), 8),
            pct / 100.0,
            c.level(pct, 50.0, 85.0),
        );
        p.small_r(r.right(), y + 1, s, c.fg);
        y += lh;
    }
    for z in &m.zram {
        if z.z.orig == 0 && cx.compact() {
            continue;
        }
        s.clear();
        let _ = write!(s, "{} {} ", z.name, z.algo);
        fmt::bytes(s, z.z.orig as f64);
        s.push_str(" → ");
        fmt::bytes(s, z.z.mem_used as f64);
        if z.z.orig > 0 {
            let _ = write!(s, "  {:.1}×", z.z.ratio());
        }
        p.small_text(r.x, y + 1, s, c.fg);
        y += p.small_h() + 1;
    }
    let gh = if cx.compact() { 30 } else { 48 };
    y += 2;
    graph(
        p,
        cx,
        Rect::new(r.x, y, r.w, gh),
        Src::Mem,
        Unit::Pct,
        mi.swap_total > 0,
        false,
    );
    y += gh + 4;
    if m.psi.iter().any(|x| x.is_some()) {
        let mut x = r.x + p.small_text(r.x, y + 1, "PSI 10 s", c.muted) + 10;
        for (i, k) in ["cpu", "mem", "io"].iter().enumerate() {
            if let Some(ps) = m.psi[i] {
                s.clear();
                let _ = write!(s, "{k} {:.1}", ps.some10);
                let col = c.level(ps.some10, 10.0, 40.0);
                x += p.small_text(x, y + 1, s, if ps.some10 < 1.0 { c.fg } else { col }) + 12;
            }
        }
        y += p.small_h() + 2;
    }
    y - r.y
}

fn disks(p: &mut Painter, cx: &mut Ctx, r: Rect, s: &mut String) -> i32 {
    let c = *p.c;
    let m = cx.m;
    let slow = cx.slow;
    let lh = p.line_h();
    let mut y = r.y;
    if !slow.fs_done {
        y += none_line(p, Rect::new(r.x, y, r.w, lh), "reading file systems …");
    }
    for (i, f) in slow.filesystems.iter().enumerate() {
        let row = Rect::new(r.x, y, r.w, lh);
        cx.zone(row, What::Fs(i));
        let pw = if cx.compact() { 70 } else { 110 };
        p.text_fit(r.x, y, &f.mount.point, pw - 6, c.fg);
        let mut x = r.x + pw;
        if !cx.compact() {
            p.small_text(x, y + 1, &f.mount.fstype, c.muted);
            x += 46;
        }
        if let Some(u) = &f.usage {
            s.clear();
            fmt::bytes(s, u.used as f64);
            s.push_str(" / ");
            fmt::bytes(s, (u.used + u.avail) as f64);
            let _ = write!(s, "  {:2.0}%", u.pct());
            let tw = p.small_w(s);
            let pct = u.pct();
            p.bar(
                Rect::new(x, y + 4, (r.right() - x - tw - 8).max(10), 8),
                pct / 100.0,
                c.level(pct, 85.0, 95.0),
            );
            p.small_r(r.right(), y + 1, s, c.fg);
        }
        y += lh;
    }
    if !slow.filesystems.is_empty() {
        y += 4;
    }
    for (i, d) in m.disks.iter().enumerate() {
        let mut x = r.x;
        x += p.text(x, y, d.name.as_str(), c.accent) + 10;
        s.clear();
        fmt::rate(s, d.read as f64);
        x += kv(p, x, y, "R", s) + 10;
        s.clear();
        fmt::rate(s, d.write as f64);
        x += kv(p, x, y, "W", s) + 10;
        // The right end: busy, temperature, SMART.
        s.clear();
        if !cx.compact() {
            let _ = write!(s, "busy {:.0}%", d.busy);
        }
        if let Some(t) = d.temp.and_then(|t| m.sensors.get(t)).and_then(|t| t.value) {
            s.push_str("  ");
            cx.temp(s, t);
        }
        if let Some((_, h)) = slow.smart.iter().find(|(n, _)| n == d.name.as_str()) {
            let _ = write!(s, "  SMART {h}");
        }
        if x + p.small_w(s) <= r.right() {
            p.small_r(r.right(), y + 1, s, c.muted);
        }
        y += lh;
        let gh = if cx.compact() { 20 } else { 36 };
        graph(
            p,
            cx,
            Rect::new(r.x, y, r.w, gh),
            Src::Disk(i),
            Unit::Rate,
            true,
            true,
        );
        y += gh + 6;
    }
    if !cx.compact() {
        if let Some(note) = &slow.smart_note {
            if slow.smart.is_empty() {
                s.clear();
                let _ = write!(s, "SMART (NIRUX checkup): {note}");
                p.small_text(r.x, y, s, c.muted);
                y += p.small_h() + 2;
            }
        }
    }
    y - r.y
}

fn network(p: &mut Painter, cx: &mut Ctx, r: Rect, s: &mut String) -> i32 {
    let c = *p.c;
    let m = cx.m;
    let slow = cx.slow;
    let lh = p.line_h();
    let mut y = r.y;
    for (i, f) in m.ifaces.iter().enumerate() {
        let name = f.name.as_str();
        if !f.up {
            continue;
        }
        let mut x = r.x;
        x += p.text(x, y, name, c.accent) + 8;
        if !cx.compact() {
            if let Some((_, a)) = slow
                .addrs
                .iter()
                .find(|(n, a)| n == name && !a.contains(':'))
            {
                x += p.small_text(x, y + 1, a, c.muted) + 8;
            }
        }
        s.clear();
        s.push_str("↓ ");
        fmt::rate(s, f.rx as f64);
        s.push_str("  ↑ ");
        fmt::rate(s, f.tx as f64);
        if x + p.tw(s) <= r.right() {
            p.text_r(r.right(), y, s, c.fg);
        }
        y += lh;
        if f.wireless {
            s.clear();
            let link = slow.wifi.iter().find(|(n, _)| n == name).map(|(_, l)| l);
            let wl = m.wireless.iter().find(|w| w.name == f.name);
            if let Some(l) = link {
                let _ = write!(s, "{} ", l.ssid);
                if l.freq_mhz > 0 && !cx.compact() {
                    let _ = write!(s, "{:.1} GHz ", l.freq_mhz as f32 / 1000.0);
                }
            }
            let dbm = link
                .and_then(|l| l.signal_dbm.map(|d| d as f32))
                .or(wl.map(|w| w.level));
            if let Some(d) = dbm {
                let _ = write!(s, "{d:.0} dBm ({:.0} %)", nirusys::sys::net::signal_pct(d));
            }
            if let Some(l) = link {
                if l.tx_rate > 0 && !cx.compact() {
                    let _ = write!(
                        s,
                        "  {:.0}/{:.0} Mbit/s",
                        l.tx_rate as f32 / 10.0,
                        l.rx_rate as f32 / 10.0
                    );
                }
            }
            if !s.is_empty() {
                let w = p.small_text(r.x + 12, y + 1, "Wi-Fi", c.muted);
                p.small_fit(r.x + 12 + w + 6, y + 1, s, r.w - w - 18, c.fg);
                y += p.small_h() + 2;
            }
        }
        let gh = if cx.compact() { 20 } else { 36 };
        graph(
            p,
            cx,
            Rect::new(r.x, y, r.w, gh),
            Src::Net(i),
            Unit::Rate,
            true,
            true,
        );
        y += gh + 6;
    }
    if m.ifaces.iter().any(|f| !f.up) {
        s.clear();
        for f in m.ifaces.iter().filter(|f| !f.up) {
            if !s.is_empty() {
                s.push_str(", ");
            }
            s.push_str(f.name.as_str());
        }
        let w = p.small_text(r.x, y, "down", c.muted);
        p.small_fit(r.x + w + 6, y, s, r.w - w - 6, c.dim);
        y += p.small_h() + 2;
    }
    // Tailscale.
    if let Some(ts) = &slow.tailscale {
        y += 2;
        let mut x = r.x + p.head(r.x, y + 2, "TAILSCALE", 1, c.muted) + 10;
        let on = ts.running;
        p.fill(Rect::new(x, y + 4, 6, 6), if on { c.ok } else { c.err });
        x += 10;
        s.clear();
        if on {
            let _ = write!(s, "online  {}", ts.me.ip);
        } else {
            let _ = write!(
                s,
                "{}",
                if ts.state.is_empty() {
                    "offline"
                } else {
                    &ts.state
                }
            );
        }
        p.small_text(x, y + 1, s, c.fg);
        y += lh;
        if on && !ts.peers.is_empty() && !cx.compact() {
            let cols = if r.w > 360 { 3 } else { 2 };
            let cw = r.w / cols;
            let max = if cx.compact() { 6 } else { 12 };
            for (k, peer) in ts.peers.iter().take(max).enumerate() {
                let px = r.x + (k as i32 % cols) * cw;
                let py = y + (k as i32 / cols) * (p.small_h() + 1);
                p.fill(
                    Rect::new(px, py + 4, 5, 5),
                    if peer.online { c.ok } else { c.dim },
                );
                p.small_fit(
                    px + 9,
                    py,
                    &peer.name,
                    cw - 12,
                    if peer.online { c.fg } else { c.muted },
                );
            }
            let shown = ts.peers.len().min(max) as i32;
            y += ((shown + cols - 1) / cols) * (p.small_h() + 1) + 2;
        }
    } else if slow.tailscale_state == "no answer" {
        p.small_text(r.x, y + 1, "Tailscale: no answer", c.muted);
        y += p.small_h() + 2;
    }
    if m.ifaces.is_empty() {
        y += none_line(p, Rect::new(r.x, y, r.w, lh), "no interfaces");
    }
    y - r.y
}

fn gpu(p: &mut Painter, cx: &mut Ctx, r: Rect, s: &mut String) -> i32 {
    let c = *p.c;
    let m = cx.m;
    let slow = cx.slow;
    let lh = p.line_h();
    let mut y = r.y;
    let mut any = false;
    for (i, g) in m.gpus.iter().enumerate() {
        let nv = g.dev.kind == nirusys::sys::gpu::Kind::Nvidia;
        let nvs = if nv { slow.nvidia.first() } else { None };
        let sample = nvs.map(|n| &n.sample).unwrap_or(&g.s);
        let name = slow
            .gpu_names
            .iter()
            .find(|(v, d, _)| *v == g.dev.vendor && *d == g.dev.device)
            .map(|(_, _, n)| n.as_str())
            .or(nvs.map(|n| n.name.as_str()));
        if sample.busy.is_none() && sample.freq_act.is_none() && sample.temp.is_none() && !nv {
            continue;
        }
        any = true;
        s.clear();
        match name {
            Some(n) => s.push_str(n),
            None => {
                let _ = write!(s, "{:04x}:{:04x}", g.dev.vendor, g.dev.device);
            }
        }
        p.text_fit(r.x, y, s, r.w * 2 / 3, c.fg);
        s.clear();
        let _ = write!(s, "{} · {}", g.dev.card, g.dev.driver);
        p.small_r(r.right(), y + 1, s, c.muted);
        y += lh;
        let mut x = r.x;
        if let Some(b) = sample.busy {
            s.clear();
            let _ = write!(s, "{b:.0} %");
            x += kv(p, x, y, "busy", s) + 12;
        }
        if let Some(a) = sample.freq_act {
            s.clear();
            let _ = write!(s, "{a}");
            if let Some(mx) = sample.freq_max {
                let _ = write!(s, "/{mx}");
            }
            s.push_str(" MHz");
            x += kv(p, x, y, "clk", s) + 12;
        }
        if let Some(t) = sample.temp {
            s.clear();
            cx.temp(s, t as f64);
            x += kv(p, x, y, "temp", s) + 12;
        }
        if let Some(pw) = sample.power {
            s.clear();
            let _ = write!(s, "{pw:.1} W");
            kv(p, x, y, "pwr", s);
        }
        y += lh;
        if let (Some(u), Some(t)) = (sample.vram_used, sample.vram_total) {
            let w0 = p.small_text(r.x, y + 1, "vram", c.muted);
            s.clear();
            fmt::bytes(s, u as f64);
            s.push_str(" / ");
            fmt::bytes(s, t as f64);
            let tw = p.small_w(s);
            let f = u as f32 / t.max(1) as f32;
            p.bar(
                Rect::new(r.x + w0 + 8, y + 3, (r.w - w0 - 16 - tw).max(10), 8),
                f,
                c.accent,
            );
            p.small_r(r.right(), y + 1, s, c.fg);
            y += lh;
        }
        if (g.dev.kind == nirusys::sys::gpu::Kind::I915
            || g.dev.kind == nirusys::sys::gpu::Kind::Xe)
            && !cx.compact()
        {
            p.small_text(r.x, y, "busy estimated from RC6 residency", c.dim);
            y += p.small_h();
        }
        if !nv {
            let gh = if cx.compact() { 24 } else { 40 };
            y += 2;
            graph(
                p,
                cx,
                Rect::new(r.x, y, r.w, gh),
                Src::Gpu(i),
                Unit::Pct,
                false,
                false,
            );
            y += gh + 6;
        }
    }
    if !any {
        y += none_line(p, Rect::new(r.x, y, r.w, lh), "no GPU counters");
    }
    y - r.y
}

fn sensors(p: &mut Painter, cx: &mut Ctx, r: Rect, s: &mut String) -> i32 {
    let c = *p.c;
    let m = cx.m;
    let sh = p.small_h() + 1;
    let cols = if cx.compact() {
        1
    } else if r.w > 600 {
        3
    } else if r.w > 340 {
        2
    } else {
        1
    };
    let cw = (r.w - (cols - 1) * 14) / cols;
    let mut y = r.y;
    let mut col = 0;
    let mut cy = [r.y; 3];
    let ignore = &cx.cfg.sensor_ignore;
    let mut last_chip: Option<&str> = None;
    let mut shown = 0;
    if !cx.compact() && m.cpu_temp.is_some() {
        let gh = 32;
        graph(
            p,
            cx,
            Rect::new(r.x, y, r.w, gh),
            Src::Temp,
            Unit::Temp,
            false,
            false,
        );
        y += gh + 6;
        cy = [y; 3];
    }
    // Chips flow into the shortest column.
    let mut i = 0;
    while i < m.sensors.len() {
        let chip = m.sensors[i].chip.as_str();
        let start = i;
        while i < m.sensors.len() && m.sensors[i].chip == chip {
            i += 1;
        }
        if ignore.iter().any(|g| nirusys::sys::parse::glob(g, chip)) {
            continue;
        }
        let compact = cx.compact();
        let has = |k: &usize| {
            (m.sensors[*k].value.is_some() || m.sensors[*k].slow)
                && (!compact || m.sensors[*k].kind == SKind::Temp)
        };
        if !(start..i).any(|k| has(&k)) {
            continue;
        }
        if cx.compact() && shown >= 6 {
            break;
        }
        col = (0..cols as usize).min_by_key(|&k| cy[k]).unwrap_or(col);
        let x = r.x + col as i32 * (cw + 14);
        let mut yy = cy[col];
        if last_chip != Some(chip) {
            p.head(x, yy + 2, chip, 1, c.muted);
            yy += 12;
            last_chip = Some(chip);
        }
        for k in (start..i).filter(has) {
            if cx.compact() && shown >= 6 {
                continue;
            }
            let se = &m.sensors[k];
            p.small_fit(x + 6, yy, &se.label, cw / 2, c.fg);
            s.clear();
            let mut col_v = c.fg;
            match se.value {
                Some(v) => match se.kind {
                    SKind::Temp => {
                        cx.temp(s, v);
                        let crit = se.crit.or(se.max).unwrap_or(95.0) as f32;
                        col_v = c.level(v as f32, crit - 15.0, crit - 3.0);
                        if col_v == c.ok {
                            col_v = c.fg;
                        }
                    }
                    SKind::Fan => {
                        let _ = write!(s, "{v:.0} rpm");
                    }
                    SKind::Volt => {
                        let _ = write!(s, "{v:.2} V");
                    }
                    SKind::Power => {
                        let _ = write!(s, "{v:.1} W");
                    }
                    SKind::Curr => {
                        let _ = write!(s, "{v:.2} A");
                    }
                },
                None => s.push('…'),
            }
            p.small_r(x + cw, yy, s, col_v);
            yy += sh;
            shown += 1;
        }
        cy[col] = yy + 4;
        y = y.max(cy[col]);
    }
    if shown == 0 {
        y += none_line(p, Rect::new(r.x, y, r.w, sh), "no sensors");
    }
    y - r.y
}

fn battery(p: &mut Painter, cx: &mut Ctx, r: Rect, s: &mut String) -> i32 {
    let c = *p.c;
    let m = cx.m;
    let lh = p.line_h();
    let mut y = r.y;
    for b in &m.bats {
        let pct = b.percent().unwrap_or(0.0);
        let w0 = p.text(r.x, y, &b.name, c.accent);
        s.clear();
        let _ = write!(s, "{pct:.0} %  ");
        s.extend(b.status.chars().map(|ch| ch.to_ascii_lowercase()));
        let tw = p.small_w(s);
        let col = if b.charging() {
            c.ok
        } else {
            c.level(100.0 - pct, 70.0, 88.0)
        };
        p.bar(
            Rect::new(r.x + w0 + 10, y + 4, (r.w - w0 - 20 - tw).max(10), 9),
            pct / 100.0,
            col,
        );
        p.small_r(r.right(), y + 1, s, c.fg);
        y += lh + 2;
        let mut x = r.x;
        if let Some(pw) = b.power {
            s.clear();
            let _ = write!(s, "{pw:.1} W");
            x += kv(p, x, y, "draw", s) + 12;
        }
        if let Some(hl) = b.hours_left() {
            s.clear();
            fmt::hm(s, hl);
            x += kv(p, x, y, if b.charging() { "full in" } else { "left" }, s) + 12;
        }
        if let Some(h) = b.health() {
            s.clear();
            let _ = write!(s, "{h:.0} %");
            x += kv(p, x, y, "health", s) + 12;
        }
        if let Some(cy) = b.cycles {
            s.clear();
            let _ = write!(s, "{cy}");
            kv(p, x, y, "cycles", s);
        }
        y += lh + 2;
    }
    if let Some(ac) = m.on_ac {
        p.small_text(
            r.x,
            y,
            if ac {
                "AC adapter: online"
            } else {
                "AC adapter: offline"
            },
            c.muted,
        );
        y += p.small_h() + 2;
    }
    if !m.bats.is_empty() {
        let gh = if cx.compact() { 24 } else { 36 };
        graph(
            p,
            cx,
            Rect::new(r.x, y, r.w, gh),
            Src::Power,
            Unit::Watts,
            false,
            false,
        );
        y += gh + 4;
    } else {
        y += none_line(p, Rect::new(r.x, y, r.w, lh), "no battery");
    }
    y - r.y
}

fn processes(p: &mut Painter, cx: &mut Ctx, r: Rect, s: &mut String) -> i32 {
    let c = *p.c;
    let m = cx.m;
    let sh = p.small_h() + 1;
    let two = r.w > 380;
    let cw = if two { (r.w - 16) / 2 } else { r.w };
    let mut bottom = r.y;
    for (k, (title, list)) in [
        ("TOP CPU", &m.procs.top_cpu),
        ("TOP MEMORY", &m.procs.top_mem),
    ]
    .into_iter()
    .enumerate()
    {
        let x = if two { r.x + k as i32 * (cw + 16) } else { r.x };
        let mut y = if two { r.y } else { bottom };
        p.head(x, y + 2, title, 1, c.muted);
        y += 13;
        for t in list.iter() {
            s.clear();
            let _ = write!(s, "{}", t.pid);
            p.small_text(x, y, s, c.dim);
            p.small_fit(x + 52, y, t.name.as_str(), cw - 52 - 64, c.fg);
            s.clear();
            if k == 0 {
                let _ = write!(s, "{:.1} %", t.cpu);
            } else {
                fmt::bytes(s, t.rss as f64);
            }
            p.small_r(x + cw, y, s, c.fg);
            y += sh;
        }
        if list.is_empty() {
            p.small_text(x, y, "…", c.muted);
            y += sh;
        }
        bottom = bottom.max(y + 4);
    }
    s.clear();
    let _ = write!(
        s,
        "{} tasks · {} running · {} blocked",
        m.load.tasks, m.running, m.blocked
    );
    p.small_text(r.x, bottom, s, c.muted);
    bottom += sh;
    bottom - r.y
}

fn system(p: &mut Painter, cx: &mut Ctx, r: Rect, s: &mut String) -> i32 {
    let c = *p.c;
    let m = cx.m;
    let slow = cx.slow;
    let lh = p.line_h();
    let mut y = r.y;
    let now = cx.now;
    // Updates.
    s.clear();
    let mut col = c.fg;
    match slow.updates {
        Some((0, _)) => s.push_str("none pending"),
        Some((n, t)) => {
            let _ = write!(s, "{n} pending");
            col = c.warn;
            if !cx.compact() {
                let (_, _, _, hh, mi, ..) = info::local(t);
                let _ = write!(s, " (checked {hh:02}:{mi:02})");
            }
        }
        None => s.push_str("no NIRUBAR count"),
    }
    let w = p.small_text(r.x, y + 1, "updates", c.muted);
    p.text(r.x + w.max(56) + 8, y, s, col);
    y += lh;
    // Services.
    s.clear();
    col = c.fg;
    match &slow.failed {
        Some(f) if f.is_empty() => {
            let _ = write!(s, "{}: none failed", slow.init);
        }
        Some(f) => {
            let _ = write!(s, "{}: ", slow.init);
            for (i, n) in f.iter().enumerate() {
                if i > 0 {
                    s.push_str(", ");
                }
                s.push_str(n);
            }
            col = c.err;
        }
        None if slow.init == "unknown" => s.push_str("no systemd or runit"),
        None => s.push('…'),
    }
    let w = p.small_text(r.x, y + 1, "services", c.muted);
    p.text_fit(r.x + w.max(56) + 8, y, s, r.w - w.max(56) - 8, col);
    y += lh;
    // NIRUX.
    s.clear();
    match &slow.nirux_version {
        Some(v) => {
            let _ = write!(s, "{v}");
        }
        None => s.push_str("not installed"),
    }
    if let Some(t) = slow.nirux_updated {
        let (yy, mo, d, ..) = info::local(t);
        let _ = write!(s, " · updated {yy}-{mo:02}-{d:02} (");
        fmt::duration(s, (now - t) as f64);
        s.push_str(" ago)");
    }
    let w = p.small_text(r.x, y + 1, "NIRUX", c.muted);
    p.text_fit(r.x + w.max(56) + 8, y, s, r.w - w.max(56) - 8, c.fg);
    y += lh;
    // Installed and booted.
    s.clear();
    birth_text(s, slow, now);
    let w = p.small_text(r.x, y + 1, "os", c.muted);
    let bx = r.x + w.max(56) + 8;
    let bw = p.text_fit(
        bx,
        y,
        s.strip_prefix("installed ").unwrap_or(s),
        r.w - w.max(56) - 8,
        c.fg,
    );
    cx.zone(Rect::new(bx, y, bw, lh), What::Birth);
    y += lh;
    if !cx.compact() {
        s.clear();
        let boot = now - m.uptime as i64;
        let (yy, mo, d, hh, mi, ..) = info::local(boot);
        let _ = write!(s, "{yy}-{mo:02}-{d:02} {hh:02}:{mi:02}");
        let w = p.small_text(r.x, y + 1, "booted", c.muted);
        p.text(r.x + w.max(56) + 8, y, s, c.fg);
        y += lh;
    }
    y - r.y
}

// ------------------------------------------------------------------ hover

/// Tooltip lines for what the pointer rests on.
pub fn hover_lines(cx: &Ctx, z: &Zone, at: (i32, i32), out: &mut Vec<String>) {
    let m = cx.m;
    out.clear();
    match z.what {
        What::Graph(src, r) => {
            let n = r.w.max(1) as usize;
            let i = (at.0 - r.x).clamp(0, r.w - 1) as usize;
            let age = n - 1 - i;
            let mut t = String::new();
            if cx.ui.day {
                let when = cx.now - (age as i64 * (SLOTS as i64 * 60) / n as i64);
                let (_, _, _, hh, mi, ..) = info::local(when);
                let _ = write!(t, "{hh:02}:{mi:02}");
            } else {
                let secs = age as f64 * cx.cfg.interval as f64;
                if age == 0 {
                    t.push_str("now");
                } else {
                    t.push('-');
                    fmt::duration(&mut t, secs);
                }
            }
            out.push(t);
            let (unit, names): (Unit, [&str; 2]) = match src {
                Src::Cpu => (Unit::Pct, ["busy", "iowait"]),
                Src::Mem => (Unit::Pct, ["memory", "swap"]),
                Src::Disk(_) => (Unit::Rate, ["read", "write"]),
                Src::Net(_) => (Unit::Rate, ["receive", "send"]),
                Src::Gpu(_) => (Unit::Pct, ["busy", ""]),
                Src::Temp => (Unit::Temp, ["cpu", ""]),
                Src::Power => (Unit::Watts, ["draw", ""]),
            };
            for (s, name) in names.iter().enumerate() {
                if name.is_empty() {
                    continue;
                }
                let v = src_get(m, src, cx.ui.day, cx.now, s, n, i);
                let mut l = format!("{name} ");
                if v.is_finite() {
                    fmt_value(&mut l, v, unit);
                } else {
                    l.push_str("no data");
                }
                out.push(l);
            }
            if cx.ui.day && matches!(src, Src::Disk(_) | Src::Net(_)) {
                out.push("24 h: all together".into());
            }
        }
        What::Core(i) => {
            let u = m.cores.get(i).copied().unwrap_or_default();
            out.push(format!("CPU {i}"));
            out.push(format!(
                "busy {:.1} % (user {:.1}, system {:.1}, iowait {:.1})",
                u.busy, u.user, u.system, u.iowait
            ));
            if let Some(f) = m.freqs.get(i).filter(|f| **f > 0) {
                let mut l = String::from("clock ");
                fmt::khz(&mut l, *f);
                out.push(l);
            }
        }
        What::Fs(i) => {
            if let Some(f) = cx.slow.filesystems.get(i) {
                out.push(format!("{}  {}", f.mount.point, f.mount.fstype));
                out.push(f.mount.device.clone());
                if let Some(u) = &f.usage {
                    let mut l = String::from("used ");
                    fmt::bytes(&mut l, u.used as f64);
                    l.push_str(", free ");
                    fmt::bytes(&mut l, u.avail as f64);
                    l.push_str(", size ");
                    fmt::bytes(&mut l, u.total as f64);
                    out.push(l);
                }
            }
        }
        What::Birth => {
            match &cx.slow.birth {
                Some(w) => out.push(format!("from: {}", w.source)),
                None => out.push("no witness of the install date".into()),
            }
            for w in &cx.slow.birth_all {
                let (y, mo, d) = info::civil_from_days(w.time.div_euclid(86_400));
                out.push(format!("{y}-{mo:02}-{d:02}  {}", w.source));
            }
        }
    }
}

/// The crosshair over a hovered graph.
pub fn crosshair(p: &mut Painter, r: Rect, x: i32) {
    let c = *p.c;
    if r.contains(x, r.y) {
        p.tint(Rect::new(x, r.y, 1, r.h), c.fg, 150);
    }
}

// ------------------------------------------------------------------ mini

pub fn mini(p: &mut Painter, cx: &mut Ctx, r: Rect, s: &mut String) -> i32 {
    let c = *p.c;
    let m = cx.m;
    p.fill(r, c.panel);
    p.cv.frame(r, c.border, 1);
    p.fill(Rect::new(r.x, r.y, 3, r.h), c.accent);
    let mut x = r.x + 10;
    let ty = r.y + (r.h - 8) / 2;
    let vy = r.y + (r.h - p.body.height) / 2;
    let sw = 48;
    for item in &cx.cfg.mini.items {
        match item.as_str() {
            "host" => {
                s.clear();
                for ch in m.host.chars().take(12) {
                    s.push(ch.to_ascii_uppercase());
                }
                x += p.head(x, ty, s, 1, c.accent) + 14;
            }
            "cpu" => {
                x += pixfont::draw(p.cv, x, ty, "CPU", 1, c.muted) + 6;
                s.clear();
                let _ = write!(s, "{:3.0}%", m.cpu.busy);
                x += p.text(x, vy, s, c.fg) + 6;
                let ring = &m.h_cpu;
                p.spark(Rect::new(x, r.y + 4, sw, r.h - 8), 100.0, c.accent, &|k| {
                    ring.back(sw as usize, k)
                });
                x += sw + 14;
            }
            "mem" => {
                x += pixfont::draw(p.cv, x, ty, "MEM", 1, c.muted) + 6;
                s.clear();
                fmt::bytes(s, m.mem.used() as f64);
                x += p.text(x, vy, s, c.fg) + 6;
                let ring = &m.h_mem;
                p.spark(Rect::new(x, r.y + 4, sw, r.h - 8), 100.0, c.accent, &|k| {
                    ring.back(sw as usize, k)
                });
                x += sw + 14;
            }
            "net" => {
                x += pixfont::draw(p.cv, x, ty, "NET", 1, c.muted) + 6;
                let rx: f32 = m.ifaces.iter().filter(|f| f.up).map(|f| f.rx).sum();
                let tx: f32 = m.ifaces.iter().filter(|f| f.up).map(|f| f.tx).sum();
                s.clear();
                s.push('↓');
                fmt::short(s, rx as f64);
                s.push_str(" ↑");
                fmt::short(s, tx as f64);
                x += p.text(x, vy, s, c.fg) + 14;
            }
            "temp" => {
                if let Some(t) = m.cpu_temp_value() {
                    x += pixfont::draw(p.cv, x, ty, "TEMP", 1, c.muted) + 6;
                    s.clear();
                    cx.temp(s, t);
                    let col = c.level(t as f32, 80.0, 92.0);
                    x += p.text(x, vy, s, if col == c.ok { c.fg } else { col }) + 14;
                }
            }
            "gpu" => {
                if let Some(b) = m.gpus.first().and_then(|g| g.s.busy) {
                    x += pixfont::draw(p.cv, x, ty, "GPU", 1, c.muted) + 6;
                    s.clear();
                    let _ = write!(s, "{b:.0}%");
                    x += p.text(x, vy, s, c.fg) + 14;
                }
            }
            "bat" | "battery" => {
                if let Some(pc) = m.bats.first().and_then(|b| b.percent()) {
                    x += pixfont::draw(p.cv, x, ty, "BAT", 1, c.muted) + 6;
                    s.clear();
                    let _ = write!(s, "{pc:.0}%");
                    x += p.text(x, vy, s, c.fg) + 14;
                }
            }
            "clock" => {
                let (.., hh, mi, _, _) = info::local(cx.now);
                s.clear();
                let _ = write!(s, "{hh:02}:{mi:02}");
                x += pixfont::draw(p.cv, x, ty, s, 1, c.fg) + 14;
            }
            _ => {}
        }
    }
    if cx.ui.blink {
        p.fill(Rect::new(x - 6, ty, 6, 8), c.accent);
    }
    x - r.x
}

// ------------------------------------------------------------------ help

pub const KEYS: &[(&str, &str)] = &[
    ("1 … 9, 0", "collapse or expand panel 1 … 10"),
    ("a / c", "expand / collapse every panel"),
    ("h", "live graphs or the last 24 hours"),
    ("t", "°C or °F"),
    ("g", "glow on or off"),
    ("s", "scanlines on or off"),
    ("r", "read the configuration again"),
    ("PgUp / PgDn, wheel", "scroll when the panels do not fit"),
    ("mouse", "hover for exact values; click a title to collapse"),
    ("? or F1", "this help"),
    ("Esc", "close the help"),
    ("q or Ctrl+Q", "quit"),
];

pub fn help(p: &mut Painter, win: Rect, s: &mut String) {
    let c = *p.c;
    let w = 520.min(win.w - 20);
    let h = (KEYS.len() as i32 * (p.line_h() + 2) + 110).min(win.h - 20);
    let r = Rect::new(win.x + (win.w - w) / 2, win.y + (win.h - h) / 2, w, h);
    if !p.sees(r) {
        return;
    }
    p.fill(Rect::new(r.x + 6, r.y + 6, r.w, r.h), blend(c.bg, 0, 0.5));
    p.fill(r, c.panel);
    p.cv.frame(r, c.accent, 1);
    p.cv.frame(r.inset(3), c.border, 1);
    let mut y = r.y + 16;
    let tw = p.head_w("NIRUSYS", 2);
    p.head(r.x + (r.w - tw) / 2, y, "NIRUSYS", 2, c.accent);
    y += 22;
    s.clear();
    let _ = write!(s, "version {}  ·  keys", env!("CARGO_PKG_VERSION"));
    let sw = p.small_w(s);
    p.small_text(r.x + (r.w - sw) / 2, y, s, c.muted);
    y += 22;
    for (k, v) in KEYS {
        p.text(r.x + 24, y, k, c.accent);
        p.text(r.x + 190, y, v, c.fg);
        y += p.line_h() + 2;
    }
    y += 8;
    p.small_text(
        r.x + 24,
        y,
        "~/.config/nirusys/config.toml chooses and orders the panels",
        c.muted,
    );
}
