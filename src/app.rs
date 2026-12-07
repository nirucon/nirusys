//! The window's state: the monitor, the worker's latest results, the
//! layout of the panels, keys, mouse, alerts, and what to redraw.
use crate::draw::{self, Ctx, Mode, PanelKind, Ui, What, Zone};
use crate::gui::canvas::{Canvas, Rect};
use crate::gui::paint::{title_h, Colors, Painter};
use crate::gui::shell::{trace_on, App, Frame, Geometry, KeyEv, Mouse, Redraw};
use crate::gui::text::{Size, Text};
use crate::gui::theme::Theme;
use crate::gui::x::Pointer;
use crate::keymap::Act;
use nirusys::alerts::Alerts;
use nirusys::config::{self, Config, Corner};
use nirusys::monitor::{Monitor, Wants};
use nirusys::sys::info;
use nirusys::worker::{self, Cmd, Handle, Slow};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const GAP: i32 = 8;

pub struct SysApp {
    cfg: Config,
    m: Monitor,
    w: Handle,
    slow: Slow,
    slow_gen: u64,
    ui: Ui,
    zones: Vec<Zone>,
    caches: Vec<(draw::Src, crate::gui::paint::GraphCache)>,
    pscratch: String,
    /// The key table (NIRUKIT's key standard) and the help drawn from it.
    keys: nirukit::keys::Keymap<Act>,
    help_rows: Vec<(String, &'static str)>,
    alerts: Alerts,
    next: Instant,
    visible: bool,
    pending: Vec<Rect>,
    colors: Colors,
    body: Size,
    small: Size,
    theme_key: (String, u32, u32, f32),
    s: String,
    lines: Vec<String>,
    shape: u64,
    need_layout: bool,
    measure: Canvas,
    quit: bool,
    title: String,
    geometry: Option<Geometry>,
    screen: (i32, i32),
    sigs: Vec<u64>,
    vis_bits: u32,
    hover_zone: Option<(usize, i32)>,
    pointer: Pointer,
    /// None until the first layout; Some(false) once the user resized.
    fitted: Option<bool>,
    asked_h: i32,
}

fn state_file() -> std::path::PathBuf {
    config::state_dir().join("ui.toml")
}

fn hash(h: &mut u64, v: u64) {
    *h = (*h ^ v).wrapping_mul(0x100_0000_01b3);
}

impl SysApp {
    pub fn new(mode: Mode, screen: (i32, i32)) -> SysApp {
        let (cfg, err) = Config::load();
        let mut m = Monitor::new(&cfg);
        let slow_sensors = m.take_slow_sensors();
        let (supplies, mains) = m.take_supplies();
        let waker = crate::gui::shell::waker();
        let setup = worker::Setup {
            wireless: m
                .ifaces
                .iter()
                .filter(|f| f.wireless)
                .map(|f| f.name.as_str().to_string())
                .collect(),
            disks: m
                .disks
                .iter()
                .map(|d| d.name.as_str().to_string())
                .collect(),
            gpu_ids: m
                .gpus
                .iter()
                .map(|g| (g.dev.vendor, g.dev.device))
                .collect(),
            nvidia: m
                .gpus
                .iter()
                .any(|g| g.dev.kind == nirusys::sys::gpu::Kind::Nvidia)
                && worker::which("nvidia-smi"),
            cpu_temp: m
                .cpu_temp
                .filter(|i| slow_sensors.iter().any(|(k, _)| k == i)),
            slow_sensors,
            supplies,
            mains,
            fs_ignore: cfg.fs_ignore.clone(),
        };
        let w = worker::spawn(setup, Box::new(move || waker.wake()));
        let names = match mode {
            Mode::Widget => cfg.widget.panels.clone(),
            Mode::Mini => Vec::new(),
            Mode::Full => cfg.panels.clone(),
        };
        let panels: Vec<PanelKind> = names
            .iter()
            .filter_map(|n| PanelKind::from_name(n))
            .collect();
        let saved = std::fs::read_to_string(state_file())
            .ok()
            .and_then(|t| t.parse::<toml::Table>().ok());
        let collapsed_names: Vec<String> = saved
            .as_ref()
            .and_then(|t| t.get("collapsed")?.as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect();
        let collapsed = panels
            .iter()
            .map(|p| {
                mode == Mode::Full
                    && collapsed_names
                        .iter()
                        .any(|n| PanelKind::from_name(n) == Some(*p))
            })
            .collect();
        let day = saved
            .as_ref()
            .and_then(|t| t.get("day")?.as_bool())
            .unwrap_or(false);
        let ui = Ui {
            mode,
            rects: vec![Rect::default(); panels.len()],
            panels,
            collapsed,
            header: Rect::default(),
            hover: None,
            day,
            help: false,
            blink: true,
            wm: info::wm_from_env().unwrap_or_default(),
            error: err,
            fahrenheit: cfg.fahrenheit(),
            width: 0,
            height: 0,
            content_h: 0,
            scroll: 0,
        };
        let n = ui.panels.len();
        SysApp {
            next: Instant::now() + Duration::from_millis(250),
            cfg,
            m,
            w,
            slow: Slow::default(),
            slow_gen: 0,
            ui,
            zones: Vec::with_capacity(64),
            caches: Vec::with_capacity(16),
            pscratch: String::with_capacity(64),
            keys: crate::keymap::keymap(),
            help_rows: crate::keymap::help_rows(&crate::keymap::keymap()),
            alerts: Alerts::default(),
            visible: false,
            pending: Vec::with_capacity(16),
            colors: Colors::from_theme(&crate::gui::theme::load(None).palette),
            body: Size {
                px: 13.0,
                ascent: 10,
                height: 13,
            },
            small: Size {
                px: 11.0,
                ascent: 9,
                height: 11,
            },
            theme_key: (String::new(), 0, 0, 0.0),
            s: String::with_capacity(256),
            lines: Vec::with_capacity(8),
            shape: u64::MAX,
            need_layout: true,
            measure: Canvas::with_capacity(1),
            quit: false,
            title: String::with_capacity(64),
            geometry: None,
            screen,
            sigs: vec![0; n],
            vis_bits: 0,
            hover_zone: None,
            pointer: Pointer::Arrow,
            fitted: None,
            asked_h: 0,
        }
    }

    /// The first window size: what the content needs, within the screen.
    pub fn initial_size(&self) -> (u16, u16) {
        match self.ui.mode {
            Mode::Full => {
                let w = (self.screen.0 * 9 / 10).clamp(420, 1360);
                let h = (self.screen.1 * 9 / 10).clamp(300, 980);
                (w as u16, h as u16)
            }
            Mode::Widget => (self.cfg.widget.width as u16, 400),
            Mode::Mini => (480, 26),
        }
    }

    pub fn initial_pos(&self) -> (i32, i32) {
        let (w, h) = self.initial_size();
        if self.ui.mode == Mode::Full {
            return (
                ((self.screen.0 - w as i32) / 2).max(0),
                ((self.screen.1 - h as i32) / 2).max(0),
            );
        }
        self.corner_pos(w as i32, h as i32)
    }

    fn corner_pos(&self, w: i32, h: i32) -> (i32, i32) {
        let (corner, mx, my) = match self.ui.mode {
            Mode::Mini => (
                self.cfg.mini.corner,
                self.cfg.mini.margin_x,
                self.cfg.mini.margin_y,
            ),
            _ => (
                self.cfg.widget.corner,
                self.cfg.widget.margin_x,
                self.cfg.widget.margin_y,
            ),
        };
        let (sw, sh) = self.screen;
        let x = match corner {
            Corner::TopLeft | Corner::BottomLeft => mx,
            _ => sw - w - mx,
        };
        let y = match corner {
            Corner::TopLeft | Corner::TopRight => my,
            _ => sh - h - my,
        };
        (x.max(0), y.max(0))
    }

    pub fn kind(&self) -> crate::gui::x::Kind {
        use crate::gui::x::Kind;
        let mode = match self.ui.mode {
            Mode::Full => return Kind::Normal,
            Mode::Widget => &self.cfg.widget.mode,
            Mode::Mini => &self.cfg.mini.mode,
        };
        if mode == "override" {
            Kind::Override
        } else {
            Kind::Desktop
        }
    }

    fn wants(&self) -> Wants {
        let on = |k: PanelKind| {
            self.visible
                && self
                    .ui
                    .panels
                    .iter()
                    .zip(&self.ui.collapsed)
                    .any(|(p, c)| *p == k && !*c)
        };
        let mini = self.visible && self.ui.mode == Mode::Mini;
        Wants {
            cpu: on(PanelKind::Cpu),
            memory: on(PanelKind::Memory),
            disks: on(PanelKind::Disks),
            network: on(PanelKind::Network) || mini,
            gpu: on(PanelKind::Gpu),
            sensors: on(PanelKind::Sensors),
            battery: on(PanelKind::Battery) || mini,
            processes: on(PanelKind::Processes),
            system: on(PanelKind::System),
        }
    }

    fn update_visibility(&mut self) {
        let mut bits = 0;
        if self.visible {
            for (p, c) in self.ui.panels.iter().zip(&self.ui.collapsed) {
                if !*c {
                    bits |= p.bit();
                }
            }
        }
        if self.cfg.alerts.enabled && self.cfg.alerts.failed_services {
            bits |= worker::V_SERVICES_ALERT;
        }
        if bits != self.vis_bits {
            let newly = bits & !self.vis_bits;
            self.vis_bits = bits;
            self.w.shared.visible.store(bits, Ordering::Relaxed);
            if newly != 0 {
                self.w.send(Cmd::Refresh);
            }
            if trace_on() {
                eprintln!("trace|panels-visible|{bits:#x}");
            }
        }
    }

    fn painter<'a>(&'a self, cv: &'a mut Canvas, text: &'a mut Text) -> Painter<'a> {
        Painter {
            cv,
            text,
            c: &self.colors,
            body: self.body,
            small: self.small,
            pixel: self.cfg.font == "pixel",
            pixel_heads: self.cfg.font != "ttf",
            glow: self.cfg.glow,
            scanlines: self.cfg.scanlines,
            s: String::new(),
        }
    }

    /// Measure every panel and place them: columns filled shortest first
    /// (full window), one column (widget), or a strip (mini).
    fn layout(&mut self, text: &mut Text) {
        self.need_layout = false;
        self.shape = self.shape_key();
        self.zones.clear();
        let (w, h) = (self.ui.width, self.ui.height);
        let mut measure = std::mem::replace(&mut self.measure, Canvas::with_capacity(1));
        measure.set_tile(Rect::new(-100, -100, 0, 0));
        let mut zones = Vec::new();
        let mut caches = Vec::new();
        let mut s = String::new();
        let now = info::now();
        let mut heights = Vec::with_capacity(self.ui.panels.len());
        let mode = self.ui.mode;
        let ncols = match mode {
            Mode::Full => ((w - GAP) / 400).clamp(1, 4),
            _ => 1,
        };
        let col_w = (w - GAP * (ncols + 1)) / ncols;
        let header_h;
        {
            let mut p = self.painter(&mut measure, text);
            let mut cx = Ctx {
                caches: &mut caches,
                m: &self.m,
                slow: &self.slow,
                ui: &self.ui,
                cfg: &self.cfg,
                zones: &mut zones,
                panel: 0,
                now,
            };
            if mode == Mode::Mini {
                header_h = draw::mini(&mut p, &mut cx, Rect::new(0, 0, 4000, 26), &mut s) + 4;
            } else {
                header_h = draw::header(&mut p, &mut cx, Rect::new(0, 0, w, 4000), &mut s);
            }
            for (i, (kind, col)) in self.ui.panels.iter().zip(&self.ui.collapsed).enumerate() {
                if mode == Mode::Mini {
                    break;
                }
                cx.panel = i;
                let h = draw::panel(
                    &mut p,
                    &mut cx,
                    *kind,
                    Rect::new(0, 0, col_w, 4000),
                    *col,
                    &mut s,
                );
                heights.push(h);
            }
        }
        self.measure = measure;
        if mode == Mode::Mini {
            self.ui.content_h = 26;
            if header_h != w {
                let pos = self.corner_pos(header_h, 26);
                self.geometry = Some((Some(pos), header_h as u32, 26));
            }
            return;
        }
        self.ui.header = Rect::new(0, -self.ui.scroll, w, header_h);
        let mut tops = vec![header_h + GAP / 2; ncols as usize];
        for (i, ph) in heights.iter().enumerate() {
            let col = (0..ncols as usize).min_by_key(|&c| tops[c]).unwrap_or(0);
            let x = GAP + col as i32 * (col_w + GAP);
            self.ui.rects[i] = Rect::new(x, tops[col] - self.ui.scroll, col_w, *ph);
            tops[col] += ph + GAP;
        }
        let content = tops.iter().copied().max().unwrap_or(header_h);
        self.ui.content_h = content;
        let max_scroll = (content - h).max(0);
        if self.ui.scroll > max_scroll {
            self.ui.scroll = max_scroll;
            self.need_layout = true;
        }
        if trace_on() {
            eprintln!(
                "trace|layout|{}x{}|cols|{ncols}|content|{content}|panels|{}",
                w,
                h,
                heights.len()
            );
        }
        if mode == Mode::Full && self.fitted != Some(false) {
            // As tall as the content (within the screen) until the user
            // resizes the window.
            let want = (content + GAP / 2).min(self.screen.1 * 92 / 100);
            if want != h {
                self.fitted = Some(true);
                self.asked_h = want;
                self.geometry = Some((None, w as u32, want as u32));
            }
        }
        if mode == Mode::Widget {
            // As tall as the content, within the screen.
            let my = self.cfg.widget.margin_y;
            let want = content.min(self.screen.1 - 2 * my).max(60);
            if want != h {
                let pos = self.corner_pos(w, want);
                self.geometry = Some((Some(pos), w as u32, want as u32));
            }
        }
    }

    /// Changes when rows come or go (cores, disks, interfaces, file
    /// systems, peers, failed services, collapsing).
    fn shape_key(&self) -> u64 {
        let m = &self.m;
        let s = &self.slow;
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        hash(&mut h, m.shape);
        hash(&mut h, m.ncores as u64);
        hash(&mut h, s.filesystems.len() as u64);
        hash(&mut h, s.fs_done as u64);
        hash(&mut h, s.wifi.len() as u64);
        hash(
            &mut h,
            s.tailscale
                .as_ref()
                .map_or(0, |t| t.peers.len() as u64 + 1 + t.running as u64 * 1000),
        );
        hash(&mut h, s.tailscale_state.len() as u64);
        hash(&mut h, s.failed.as_ref().map_or(0, |f| f.len() as u64 + 1));
        hash(
            &mut h,
            s.smart_note.is_some() as u64 + s.smart.len() as u64 * 2,
        );
        hash(&mut h, s.nvidia.len() as u64);
        hash(&mut h, s.gpu_names.len() as u64);
        hash(
            &mut h,
            m.sensors.iter().filter(|x| x.value.is_some()).count() as u64,
        );
        hash(
            &mut h,
            m.gpus.iter().filter(|g| g.s.busy.is_some()).count() as u64,
        );
        hash(
            &mut h,
            m.procs.top_cpu.len() as u64 * 7 + m.procs.top_mem.len() as u64,
        );
        hash(&mut h, s.addrs.len() as u64);
        for c in &self.ui.collapsed {
            hash(&mut h, *c as u64);
        }
        h
    }

    /// Changes when a slowly changing panel needs drawing again.
    fn signature(&self, kind: PanelKind) -> Option<u64> {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        match kind {
            PanelKind::Sensors => {
                for s in &self.m.sensors {
                    hash(
                        &mut h,
                        s.value.map_or(u64::MAX, |v| (v * 10.0) as i64 as u64),
                    );
                }
            }
            PanelKind::System => {
                hash(&mut h, self.slow_gen);
                hash(&mut h, (info::now() / 60) as u64);
            }
            PanelKind::Processes => {
                for t in self.m.procs.top_cpu.iter().chain(&self.m.procs.top_mem) {
                    hash(&mut h, t.pid as u64);
                    hash(&mut h, (t.cpu * 10.0) as u64);
                    hash(&mut h, t.rss >> 16);
                }
                hash(&mut h, self.m.load.tasks as u64);
            }
            _ => return None,
        }
        Some(h)
    }

    fn mark_all(&mut self) {
        self.pending.clear();
        if self.ui.mode == Mode::Mini {
            self.pending
                .push(Rect::new(0, 0, self.ui.width, self.ui.height));
            return;
        }
        self.pending.push(self.ui.header);
        for i in 0..self.ui.panels.len() {
            if self.ui.collapsed[i] {
                continue;
            }
            if let Some(sig) = self.signature(self.ui.panels[i]) {
                if sig == self.sigs[i] && !self.ui.help {
                    continue;
                }
                self.sigs[i] = sig;
            }
            self.pending.push(self.ui.rects[i]);
        }
    }

    fn mark_panel(&mut self, i: usize) {
        if let Some(r) = self.ui.rects.get(i) {
            if !self.pending.contains(r) {
                self.pending.push(*r);
            }
        }
    }

    fn save_state(&self) {
        let names: Vec<String> = self
            .ui
            .panels
            .iter()
            .zip(&self.ui.collapsed)
            .filter(|(_, c)| **c)
            .map(|(p, _)| format!("\"{}\"", format!("{p:?}").to_ascii_lowercase()))
            .collect();
        let text = format!(
            "collapsed = [{}]\nday = {}\n",
            names.join(", "),
            self.ui.day
        );
        let _ = config::write_atomic(&state_file(), text.as_bytes());
    }

    fn toggle(&mut self, i: usize) -> Redraw {
        if i >= self.ui.panels.len() || self.ui.mode != Mode::Full {
            return Redraw::None;
        }
        self.ui.collapsed[i] = !self.ui.collapsed[i];
        if trace_on() {
            eprintln!("trace|collapsed|{}|{}", i + 1, self.ui.collapsed[i]);
        }
        self.save_state();
        self.need_layout = true;
        self.update_visibility();
        Redraw::Full
    }

    fn check_alerts(&mut self) {
        let a = &self.cfg.alerts;
        if !a.enabled {
            return;
        }
        let now = info::now();
        let cd = a.cooldown as i64;
        let mut fire: Vec<(String, String, bool)> = Vec::new();
        if a.cpu_temp > 0.0 {
            if let Some(t) = self.m.cpu_temp_value() {
                if self
                    .alerts
                    .check("cpu_temp", t as f32, a.cpu_temp, 5.0, now, cd)
                {
                    fire.push((
                        "CPU temperature".into(),
                        format!("{t:.0} °C (alert at {:.0} °C)", a.cpu_temp),
                        true,
                    ));
                }
            }
        }
        if a.disk_full > 0.0 {
            for f in &self.slow.filesystems {
                if let Some(u) = &f.usage {
                    let id = format!("disk:{}", f.mount.point);
                    if self.alerts.check(&id, u.pct(), a.disk_full, 2.0, now, cd) {
                        let mut free = String::new();
                        nirusys::fmt::bytes(&mut free, u.avail as f64);
                        fire.push((
                            format!("{} is {:.0} % full", f.mount.point, u.pct()),
                            format!("{free} free on {}", f.mount.device),
                            true,
                        ));
                    }
                }
            }
        }
        if a.battery_low > 0.0 {
            if let Some(b) = self.m.bats.first() {
                let pct = b.percent().unwrap_or(100.0);
                let v = if b.discharging() { -pct } else { -100.0 };
                if self
                    .alerts
                    .check("battery", v, -a.battery_low, 3.0, now, cd)
                {
                    fire.push(("Battery low".into(), format!("{pct:.0} % left"), true));
                }
            }
        }
        if a.memory_pressure > 0.0 {
            if let Some(p) = self.m.psi[1] {
                if self
                    .alerts
                    .check("memory", p.some10, a.memory_pressure, 5.0, now, cd)
                {
                    fire.push((
                        "Memory pressure".into(),
                        format!("tasks stalled on memory {:.0} % of the last 10 s", p.some10),
                        false,
                    ));
                }
            }
        }
        if a.failed_services {
            if let Some(f) = &self.slow.failed {
                if self
                    .alerts
                    .check("services", f.len() as f32, 1.0, 0.5, now, cd)
                {
                    fire.push(("Failed services".into(), f.join(", "), false));
                }
            }
        }
        for (title, body, critical) in fire {
            if trace_on() {
                eprintln!("trace|alert|{title}|{body}");
            }
            self.w.send(Cmd::Notify {
                title,
                body,
                critical,
            });
        }
    }

    fn zone_at(&self, x: i32, y: i32) -> Option<(usize, Zone)> {
        self.zones
            .iter()
            .enumerate()
            .find(|(_, z)| z.r.contains(x, y))
            .map(|(i, z)| (i, *z))
    }

    fn panel_at(&self, x: i32, y: i32) -> Option<usize> {
        self.ui.rects.iter().position(|r| r.contains(x, y))
    }

    fn reload(&mut self) {
        let (cfg, err) = Config::load();
        self.ui.error = err;
        self.ui.fahrenheit = cfg.fahrenheit();
        let names = match self.ui.mode {
            Mode::Widget => cfg.widget.panels.clone(),
            Mode::Mini => Vec::new(),
            Mode::Full => cfg.panels.clone(),
        };
        let panels: Vec<PanelKind> = names
            .iter()
            .filter_map(|n| PanelKind::from_name(n))
            .collect();
        if panels != self.ui.panels {
            self.ui.collapsed = vec![false; panels.len()];
            self.ui.rects = vec![Rect::default(); panels.len()];
            self.sigs = vec![0; panels.len()];
            self.ui.panels = panels;
        }
        self.cfg = cfg;
        self.need_layout = true;
        self.update_visibility();
        if trace_on() {
            eprintln!("trace|reload|{}", self.ui.panels.len());
        }
    }

    fn scroll_by(&mut self, d: i32) -> Redraw {
        let max = (self.ui.content_h - self.ui.height).max(0);
        let s = (self.ui.scroll + d).clamp(0, max);
        if s == self.ui.scroll {
            return Redraw::None;
        }
        self.ui.scroll = s;
        self.need_layout = true;
        Redraw::Full
    }
}

impl App for SysApp {
    fn resize(&mut self, w: i32, h: i32) {
        // A height we did not ask for: the user (or the window manager)
        // decides from now on.
        if self.fitted == Some(true)
            && self.ui.height != 0
            && h != self.asked_h
            && h != self.ui.height
        {
            self.fitted = Some(false);
        }
        self.ui.width = w;
        self.ui.height = h;
        self.need_layout = true;
    }

    fn prepare(&mut self, text: &mut Text, theme: &Theme) {
        let key = (
            theme.name.clone(),
            theme.palette.background,
            theme.palette.accent,
            theme.font_px,
        );
        if key != self.theme_key {
            self.colors = Colors::from_theme(&theme.palette);
            let px = (theme.font_px * 0.93).round().clamp(10.0, 24.0);
            self.body = text.size(px);
            self.small = text.size((px - 2.0).max(9.0));
            self.theme_key = key;
            self.need_layout = true;
        }
        if self.need_layout || self.shape_key() != self.shape {
            self.layout(text);
            self.mark_all();
            // Everything moved: the shell draws the whole window.
            self.pending.clear();
            self.pending
                .push(Rect::new(0, 0, self.ui.width, self.ui.height));
        }
    }

    fn paint(&mut self, f: &mut Frame) {
        let tile = f.cv.tile;
        let now = info::now();
        let mut s = std::mem::take(&mut self.s);
        let mut zones = std::mem::take(&mut self.zones);
        let mut lines = std::mem::take(&mut self.lines);
        let mut caches = std::mem::take(&mut self.caches);
        let ps = std::mem::take(&mut self.pscratch);
        let ps = {
            let mut p = self.painter(f.cv, f.text);
            p.s = ps;
            let c = *p.c;
            // A tile that is exactly a panel needs no background.
            if !self.ui.rects.contains(&tile) {
                p.fill(tile, c.bg);
            }
            let mut cx = Ctx {
                caches: &mut caches,
                m: &self.m,
                slow: &self.slow,
                ui: &self.ui,
                cfg: &self.cfg,
                zones: &mut zones,
                panel: 0,
                now,
            };
            if self.ui.mode == Mode::Mini {
                let r = Rect::new(0, 0, self.ui.width, self.ui.height);
                draw::mini(&mut p, &mut cx, r, &mut s);
            } else {
                if p.sees(self.ui.header) {
                    draw::header(&mut p, &mut cx, self.ui.header, &mut s);
                }
                for i in 0..self.ui.panels.len() {
                    let r = self.ui.rects[i];
                    if !p.sees(r) {
                        continue;
                    }
                    cx.panel = i;
                    p.cv.set_clip(r);
                    draw::panel(
                        &mut p,
                        &mut cx,
                        self.ui.panels[i],
                        r,
                        self.ui.collapsed[i],
                        &mut s,
                    );
                    // The hover: a crosshair on graphs and a tooltip.
                    if let Some((hx, hy)) = self.ui.hover {
                        if r.contains(hx, hy) {
                            let z = cx
                                .zones
                                .iter()
                                .find(|z| z.panel == i && z.r.contains(hx, hy))
                                .copied();
                            if let Some(z) = z {
                                if let What::Graph(_, gr) = z.what {
                                    draw::crosshair(&mut p, gr, hx);
                                }
                                draw::hover_lines(&cx, &z, (hx, hy), &mut lines);
                                let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
                                p.tooltip((hx, hy), &refs, r);
                            }
                        }
                    }
                    p.cv.unclip();
                }
                // The header's birth zone is drawn by the header; its
                // tooltip goes below it.
                if let Some((hx, hy)) = self.ui.hover {
                    if self.ui.header.contains(hx, hy) {
                        if let Some(z) = cx
                            .zones
                            .iter()
                            .find(|z| z.r.contains(hx, hy) && z.what == What::Birth)
                            .copied()
                        {
                            draw::hover_lines(&cx, &z, (hx, hy), &mut lines);
                            let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
                            let b = Rect::new(0, 0, self.ui.width, self.ui.header.bottom() + 120);
                            p.tooltip((hx, hy), &refs, b);
                        }
                    }
                }
                if let Some(e) = &self.ui.error {
                    let r = Rect::new(0, self.ui.height - 18, self.ui.width, 18);
                    if p.sees(r) {
                        p.fill(r, c.err);
                        p.small_text(8, r.y + 3, e, c.bg);
                    }
                }
                if self.ui.help {
                    draw::help(
                        &mut p,
                        Rect::new(0, 0, self.ui.width, self.ui.height),
                        &mut s,
                        &self.help_rows,
                    );
                }
            }
            std::mem::take(&mut p.s)
        };
        self.pscratch = ps;
        self.s = s;
        self.zones = zones;
        self.lines = lines;
        self.caches = caches;
    }

    fn dirty(&mut self, out: &mut Vec<Rect>) {
        out.append(&mut self.pending);
    }

    fn key(&mut self, k: &KeyEv) -> Redraw {
        if trace_on() {
            eprintln!("trace|key|{:#x}", k.sym);
        }
        let Some(act) = crate::keymap::lookup(&self.keys, k) else {
            return Redraw::None;
        };
        match act {
            Act::Quit => {
                self.quit = true;
                Redraw::None
            }
            Act::Help => {
                self.ui.help = !self.ui.help;
                if trace_on() {
                    eprintln!("trace|help|{}", self.ui.help);
                }
                Redraw::Full
            }
            Act::Close => {
                if self.ui.help {
                    self.ui.help = false;
                    Redraw::Full
                } else {
                    Redraw::None
                }
            }
            Act::Panel => {
                let d = k.ch.filter(char::is_ascii_digit).unwrap_or('1');
                let i = if d == '0' {
                    9
                } else {
                    d as usize - '1' as usize
                };
                self.toggle(i)
            }
            Act::ExpandAll | Act::CollapseAll => {
                let v = act == Act::CollapseAll;
                if self.ui.mode == Mode::Full {
                    self.ui.collapsed.fill(v);
                    self.save_state();
                    self.need_layout = true;
                    self.update_visibility();
                }
                Redraw::Full
            }
            Act::History => {
                self.ui.day = !self.ui.day;
                if trace_on() {
                    eprintln!("trace|day|{}", self.ui.day);
                }
                self.save_state();
                self.mark_all();
                Redraw::Full
            }
            Act::Units => {
                self.ui.fahrenheit = !self.ui.fahrenheit;
                Redraw::Full
            }
            Act::Glow => {
                self.cfg.glow = !self.cfg.glow;
                Redraw::Full
            }
            Act::Scanlines => {
                self.cfg.scanlines = !self.cfg.scanlines;
                Redraw::Full
            }
            Act::Reload => {
                self.reload();
                Redraw::Full
            }
            Act::PageUp => self.scroll_by(-self.ui.height * 3 / 4),
            Act::PageDown => self.scroll_by(self.ui.height * 3 / 4),
            Act::Top => self.scroll_by(-100_000),
            Act::Bottom => self.scroll_by(100_000),
        }
    }

    fn mouse(&mut self, m: Mouse) -> Redraw {
        match m {
            Mouse::Press { x, y, button } => match button {
                1 => {
                    if self.ui.help {
                        self.ui.help = false;
                        return Redraw::Full;
                    }
                    if let Some(i) = self.panel_at(x, y) {
                        let r = self.ui.rects[i];
                        if y < r.y + title_h() {
                            return self.toggle(i);
                        }
                    }
                    Redraw::None
                }
                4 => self.scroll_by(-60),
                5 => self.scroll_by(60),
                _ => Redraw::None,
            },
            Mouse::Motion { x, y } => {
                let old = self.ui.hover;
                self.ui.hover = Some((x, y));
                let z = self.zone_at(x, y);
                let title = self
                    .panel_at(x, y)
                    .is_some_and(|i| y < self.ui.rects[i].y + title_h());
                self.pointer = if title && self.ui.mode == Mode::Full {
                    Pointer::Hand
                } else {
                    Pointer::Arrow
                };
                // A graph changes with every column; the rest per zone.
                let key = z.map(|(i, z)| {
                    let col = match z.what {
                        What::Graph(..) => x,
                        _ => 0,
                    };
                    (i, col)
                });
                if key == self.hover_zone {
                    return Redraw::None;
                }
                self.hover_zone = key;
                if trace_on() {
                    if let Some((_, z)) = z {
                        eprintln!("trace|hover|{:?}", z.what);
                    }
                }
                let mut any = false;
                for (hx, hy) in [old, Some((x, y))].into_iter().flatten() {
                    if let Some(i) = self.panel_at(hx, hy) {
                        self.mark_panel(i);
                        any = true;
                    }
                    if self.ui.header.contains(hx, hy) {
                        self.pending.push(Rect::new(
                            0,
                            0,
                            self.ui.width,
                            self.ui.header.bottom() + 120,
                        ));
                        any = true;
                    }
                }
                if any {
                    Redraw::Partial
                } else {
                    Redraw::None
                }
            }
            Mouse::Leave => {
                let old = self.ui.hover.take();
                self.hover_zone = None;
                if let Some((hx, hy)) = old {
                    if let Some(i) = self.panel_at(hx, hy) {
                        self.mark_panel(i);
                        return Redraw::Partial;
                    }
                    if self.ui.header.contains(hx, hy) {
                        return Redraw::Full;
                    }
                }
                Redraw::None
            }
        }
    }

    fn poll(&mut self) -> Redraw {
        let gen = self.w.shared.slow.lock().map(|s| s.gen).unwrap_or(0);
        if gen == self.slow_gen {
            return Redraw::None;
        }
        if let Ok(s) = self.w.shared.slow.lock() {
            self.slow.clone_from(&s);
        }
        self.slow_gen = gen;
        self.m.apply_slow(&self.slow);
        if trace_on() {
            eprintln!(
                "trace|slow|{gen}|fs|{}|birth|{}|ts|{}|failed|{}",
                self.slow.filesystems.len(),
                self.slow.birth.as_ref().map_or(0, |b| b.time),
                self.slow.tailscale.as_ref().map_or(0, |t| t.peers.len()),
                self.slow.failed.as_ref().map_or(-1, |f| f.len() as i64)
            );
        }
        if self.shape_key() != self.shape {
            self.need_layout = true;
            return Redraw::Full;
        }
        // The first results show at once; later ones with the next tick
        // (at most a second later), not with a frame of their own.
        if gen <= 12 && self.visible {
            self.mark_all();
            return Redraw::Partial;
        }
        Redraw::None
    }

    fn next_tick(&self) -> Option<Instant> {
        Some(self.next)
    }

    fn tick(&mut self) -> Redraw {
        let iv = Duration::from_secs_f32(self.cfg.interval);
        let now = Instant::now();
        self.next += iv;
        if self.next < now {
            self.next = now + iv;
        }
        let t0 = Instant::now();
        let a0 = crate::gui::shell::ALLOCS.load(Ordering::Relaxed);
        self.m.sample(self.wants());
        if trace_on() {
            eprintln!(
                "trace|sample|us|{}|allocs|{}",
                t0.elapsed().as_micros(),
                crate::gui::shell::ALLOCS.load(Ordering::Relaxed) - a0
            );
        }
        self.ui.blink = !self.ui.blink;
        self.check_alerts();
        if trace_on() {
            eprintln!(
                "trace|tick|{}|cpu|{:.1}|mem|{:.1}|disks|{}|ifaces|{}",
                self.m.samples,
                self.m.cpu.busy,
                self.m.mem.used_pct(),
                self.m.disks.len(),
                self.m.ifaces.len()
            );
        }
        if !self.visible {
            return Redraw::None;
        }
        if self.shape_key() != self.shape {
            self.need_layout = true;
            return Redraw::Full;
        }
        self.mark_all();
        Redraw::Partial
    }

    fn visible(&mut self, v: bool) {
        self.visible = v;
        self.update_visibility();
    }

    fn title(&self) -> &str {
        &self.title
    }

    fn pointer(&self) -> Pointer {
        self.pointer
    }

    fn wants_quit(&self) -> bool {
        self.quit
    }

    fn take_geometry(&mut self) -> Option<Geometry> {
        self.geometry.take()
    }

    fn wm_name(&mut self, name: Option<String>) {
        if let Some(n) = name {
            self.ui.wm = n;
        }
        self.title = format!("NIRUSYS · {}", self.m.host);
    }

    fn quit(&mut self) {
        self.m.store.flush();
    }
}

/// `nirusys --text`: one sample as plain text (for scripts and checks).
pub fn text_report() -> String {
    let cfg = Config::load().0;
    let mut m = Monitor::new(&cfg);
    std::thread::sleep(Duration::from_millis(250));
    m.sample(Wants {
        cpu: true,
        memory: true,
        disks: true,
        network: true,
        gpu: true,
        sensors: true,
        battery: true,
        processes: true,
        system: true,
    });
    use std::fmt::Write;
    let mut s = String::new();
    let _ = writeln!(s, "host      {}", m.host);
    let _ = writeln!(s, "os        {}", m.os.pretty);
    let _ = writeln!(s, "kernel    {}", m.kernel);
    let _ = writeln!(
        s,
        "cpu       {} ({} threads) {:.1} %",
        m.cpu_model, m.ncores, m.cpu.busy
    );
    if let Some(t) = m.cpu_temp_value() {
        let _ = writeln!(s, "cpu temp  {t:.1} °C");
    }
    let mut b = String::new();
    nirusys::fmt::bytes(&mut b, m.mem.used() as f64);
    b.push_str(" / ");
    nirusys::fmt::bytes(&mut b, m.mem.total as f64);
    let _ = writeln!(s, "memory    {b}");
    for d in &m.disks {
        let _ = writeln!(s, "disk      {}", d.name.as_str());
    }
    for f in &m.ifaces {
        let _ = writeln!(
            s,
            "iface     {} {}",
            f.name.as_str(),
            if f.up { "up" } else { "down" }
        );
    }
    for g in &m.gpus {
        let _ = writeln!(
            s,
            "gpu       {} {} {:?}",
            g.dev.card, g.dev.driver, g.s.busy
        );
    }
    for bt in &m.bats {
        let _ = writeln!(s, "battery   {} {:?} %", bt.name, bt.percent());
    }
    let ws = nirusys::birth::witnesses();
    match nirusys::birth::choose(&ws, info::now()) {
        Some(w) => {
            let (y, mo, d) = info::civil_from_days(w.time.div_euclid(86_400));
            let _ = writeln!(s, "installed {y}-{mo:02}-{d:02} ({})", w.source);
        }
        None => {
            let _ = writeln!(s, "installed unknown");
        }
    }
    for w in &ws {
        let (y, mo, d) = info::civil_from_days(w.time.div_euclid(86_400));
        let _ = writeln!(s, "  witness {y}-{mo:02}-{d:02} {}", w.source);
    }
    if let Some(v) = info::nirux_version() {
        let _ = writeln!(s, "nirux     {v}");
    }
    s
}

/// `nirusys --bench`: draw every panel off screen many times and print the
/// time each takes (a developer's tool for the frugality numbers).
pub fn bench() {
    let mut a = SysApp::new(Mode::Full, (1600, 1000));
    std::thread::sleep(Duration::from_millis(1200));
    a.poll();
    a.tick();
    let theme = crate::gui::theme::load(None);
    let mut text = Text::new(theme.font_path.as_deref()).expect("font");
    a.resize(1360, 900);
    a.prepare(&mut text, &theme);
    let mut cv = Canvas::with_capacity(crate::gui::x::TILE_PIXELS);
    let rounds = 200;
    let rects: Vec<(String, Rect)> = std::iter::once(("header".to_string(), a.ui.header))
        .chain(
            a.ui.panels
                .iter()
                .zip(&a.ui.rects)
                .map(|(p, r)| (format!("{p:?}"), *r)),
        )
        .collect();
    let mut total = 0.0;
    for (name, r) in rects {
        cv.set_tile(r);
        let t = Instant::now();
        for _ in 0..rounds {
            let mut f = Frame {
                cv: &mut cv,
                text: &mut text,
                theme: &theme,
            };
            a.paint(&mut f);
            a.m.samples += 1;
        }
        let us = t.elapsed().as_secs_f64() * 1e6 / rounds as f64;
        total += us;
        println!("{name:<10} {:>4}x{:<4} {us:7.1} µs", r.w, r.h);
    }
    println!("{:<10} {:>9} {total:7.1} µs", "all", "");
}
