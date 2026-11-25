//! Drawing helpers on top of the canvas: the colours NIRUSYS derives from
//! the NIRUX palette, text in the theme font or the pixel font, bars, the
//! panel frames and the phosphor graphs.
use super::canvas::{Canvas, Rect};
use super::pixfont;
use super::text::{Size, Text};
use super::theme::{blend, luminance, Palette};
use nirusys::scale;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    pub bg: u32,
    pub panel: u32,
    pub graph: u32,
    pub fg: u32,
    pub muted: u32,
    pub dim: u32,
    pub line: u32,
    pub border: u32,
    pub accent: u32,
    pub second: u32,
    pub ok: u32,
    pub warn: u32,
    pub err: u32,
    pub light: bool,
}

/// `c`, moved toward `toward` until it stands out from `bg`.
fn contrast(c: u32, bg: u32, toward: u32, min: f32) -> u32 {
    let mut out = c;
    let mut t = 0.0;
    while (luminance(out) - luminance(bg)).abs() < min && t < 0.8 {
        t += 0.1;
        out = blend(c, toward, t);
    }
    out
}

impl Colors {
    pub fn from_theme(p: &Palette) -> Colors {
        let panel = if p.light {
            blend(p.background, 0xffffff, 0.35)
        } else {
            blend(p.background, 0x000000, 0.22)
        };
        let graph = if p.light {
            blend(p.background, 0x000000, 0.05)
        } else {
            blend(p.background, 0x000000, 0.45)
        };
        let accent = contrast(p.accent, graph, p.foreground, 0.30);
        // The second series of a graph (transmit, write): the warning
        // colour, nudged toward the accent so the two belong together.
        let second = contrast(blend(p.warning, p.accent, 0.15), graph, p.foreground, 0.25);
        Colors {
            bg: p.background,
            panel,
            graph,
            fg: p.foreground,
            muted: p.muted,
            dim: blend(p.muted, panel, 0.45),
            line: blend(panel, p.foreground, 0.12),
            border: blend(p.border, p.accent, 0.35),
            accent,
            second,
            ok: p.success,
            warn: p.warning,
            err: p.error,
            light: p.light,
        }
    }

    /// Green, amber or red by how far `v` is toward `bad`.
    pub fn level(&self, v: f32, warn: f32, bad: f32) -> u32 {
        if v >= bad {
            self.err
        } else if v >= warn {
            self.warn
        } else {
            self.ok
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Pct,
    Rate,
    Temp,
    Watts,
}

pub struct Painter<'a> {
    pub cv: &'a mut Canvas,
    pub text: &'a mut Text,
    pub c: &'a Colors,
    pub body: Size,
    pub small: Size,
    /// Everything in the pixel font (font = "pixel").
    pub pixel: bool,
    /// Headings in the pixel font (font = "mixed" or "pixel").
    pub pixel_heads: bool,
    pub glow: bool,
    pub scanlines: bool,
    pub s: String,
}

impl Painter<'_> {
    pub fn fill(&mut self, r: Rect, color: u32) {
        self.cv.fill(r, color);
    }
    pub fn tint(&mut self, r: Rect, color: u32, a: u32) {
        self.cv.tint(r, color, a);
    }
    pub fn sees(&self, r: Rect) -> bool {
        self.cv.sees(&r)
    }

    pub fn line_h(&self) -> i32 {
        if self.pixel {
            11
        } else {
            self.body.height + 2
        }
    }
    pub fn small_h(&self) -> i32 {
        if self.pixel {
            10
        } else {
            self.small.height + 1
        }
    }

    fn use_pixel(&self, s: &str) -> bool {
        self.pixel && pixfont::covers(s)
    }

    /// Body text with its top at `y`; returns the width.
    pub fn text(&mut self, x: i32, y: i32, s: &str, color: u32) -> i32 {
        if self.use_pixel(s) {
            return pixfont::draw(self.cv, x, y + 1, s, 1, color);
        }
        let size = self.body;
        if y + size.height < self.cv.clip().y || y > self.cv.clip().bottom() {
            return self.text.width(s, size);
        }
        self.text.draw(self.cv, x, y, s, size, color)
    }
    pub fn small_text(&mut self, x: i32, y: i32, s: &str, color: u32) -> i32 {
        if self.use_pixel(s) {
            return pixfont::draw(self.cv, x, y + 1, s, 1, color);
        }
        let size = self.small;
        if y + size.height < self.cv.clip().y || y > self.cv.clip().bottom() {
            return self.text.width(s, size);
        }
        self.text.draw(self.cv, x, y, s, size, color)
    }
    pub fn tw(&mut self, s: &str) -> i32 {
        if self.use_pixel(s) {
            return pixfont::width(s, 1);
        }
        let size = self.body;
        self.text.width(s, size)
    }
    pub fn small_w(&mut self, s: &str) -> i32 {
        if self.use_pixel(s) {
            return pixfont::width(s, 1);
        }
        let size = self.small;
        self.text.width(s, size)
    }
    /// Right-aligned body text ending at `right`.
    pub fn text_r(&mut self, right: i32, y: i32, s: &str, color: u32) -> i32 {
        let w = self.tw(s);
        self.text(right - w, y, s, color);
        w
    }
    pub fn small_r(&mut self, right: i32, y: i32, s: &str, color: u32) -> i32 {
        let w = self.small_w(s);
        self.small_text(right - w, y, s, color);
        w
    }
    /// Text cut to `max` pixels.
    pub fn text_fit(&mut self, x: i32, y: i32, s: &str, max: i32, color: u32) -> i32 {
        if self.tw(s) <= max {
            return self.text(x, y, s, color);
        }
        if self.use_pixel(s) {
            let n = (max / 8).max(0) as usize;
            let t: String = s.chars().take(n).collect();
            return pixfont::draw(self.cv, x, y + 1, &t, 1, color);
        }
        let size = self.body;
        let t = self.text.ellipsize(s, size, max.max(0));
        self.text.draw(self.cv, x, y, &t, size, color)
    }
    pub fn small_fit(&mut self, x: i32, y: i32, s: &str, max: i32, color: u32) -> i32 {
        if self.small_w(s) <= max {
            return self.small_text(x, y, s, color);
        }
        let size = self.small;
        let t = self.text.ellipsize(s, size, max.max(0));
        self.text.draw(self.cv, x, y, &t, size, color)
    }

    /// A heading in the pixel font (when on) at `scale`.
    pub fn head(&mut self, x: i32, y: i32, s: &str, scale: i32, color: u32) -> i32 {
        if (self.pixel_heads || self.pixel) && pixfont::covers(s) {
            return pixfont::draw(self.cv, x, y, s, scale, color);
        }
        let size = if scale >= 2 { self.body } else { self.small };
        let dy = (8 * scale - size.height) / 2;
        self.text.draw(self.cv, x, y + dy, s, size, color)
    }
    pub fn head_w(&mut self, s: &str, scale: i32) -> i32 {
        if (self.pixel_heads || self.pixel) && pixfont::covers(s) {
            return pixfont::width(s, scale);
        }
        let size = if scale >= 2 { self.body } else { self.small };
        self.text.width(s, size)
    }

    /// A bar of `frac` (0..=1) with a track.
    pub fn bar(&mut self, r: Rect, frac: f32, color: u32) {
        if !self.sees(r) {
            return;
        }
        self.fill(r, self.c.graph);
        let w = ((r.w as f32) * frac.clamp(0.0, 1.0)).round() as i32;
        if w > 0 {
            let f = Rect::new(r.x, r.y, w, r.h);
            self.fill(f, color);
            // A lighter top edge: a little relief.
            self.tint(Rect::new(r.x, r.y, w, 1), 0xffffff, 50);
        }
        // Tick marks every quarter on the track.
        for q in 1..4 {
            let x = r.x + r.w * q / 4;
            if x >= r.x + w {
                self.fill(Rect::new(x, r.y + r.h - 2, 1, 2), self.c.line);
            }
        }
    }

    /// A segmented bar: (fraction, colour) parts in order.
    pub fn stack(&mut self, r: Rect, parts: &[(f32, u32)]) {
        if !self.sees(r) {
            return;
        }
        self.fill(r, self.c.graph);
        let mut x = r.x as f32;
        for &(f, col) in parts {
            let w = r.w as f32 * f.clamp(0.0, 1.0);
            let x0 = x.round() as i32;
            let x1 = (x + w).round().min(r.right() as f32) as i32;
            if x1 > x0 {
                self.fill(Rect::new(x0, r.y, x1 - x0, r.h), col);
            }
            x += w;
        }
        self.tint(Rect::new(r.x, r.y, r.w, 1), 0xffffff, 40);
    }

    /// The panel frame: fill, border, corner brackets, and the title row
    /// "[01] CPU ........ summary". Returns the content's top.
    pub fn panel(
        &mut self,
        r: Rect,
        index: Option<usize>,
        title: &str,
        summary: &str,
        collapsed: bool,
    ) -> i32 {
        let c = *self.c;
        if !self.sees(r) {
            return r.y + title_h();
        }
        self.fill(r, c.panel);
        self.cv.frame(r, c.border, 1);
        // Brackets in the corners.
        let k = 6;
        for (x, y, dx, dy) in [
            (r.x, r.y, 1, 1),
            (r.right() - 1, r.y, -1, 1),
            (r.x, r.bottom() - 1, 1, -1),
            (r.right() - 1, r.bottom() - 1, -1, -1),
        ] {
            let hx = if dx > 0 { x } else { x - k + 1 };
            let vy = if dy > 0 { y } else { y - k + 1 };
            self.fill(Rect::new(hx, y, k, 1), c.accent);
            self.fill(Rect::new(x, vy, 1, k), c.accent);
        }
        let ty = r.y + 5;
        let mut x = r.x + 8;
        if let Some(i) = index {
            const TAGS: [&str; 10] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"];
            let tag = TAGS[i.min(9)];
            let w = 8 + 4;
            self.fill(
                Rect::new(x - 2, ty - 2, w, 12),
                if collapsed { c.dim } else { c.accent },
            );
            pixfont::draw(self.cv, x, ty, tag, 1, c.panel);
            x += w + 4;
        }
        let tw = self.head(x, ty, title, 1, c.accent);
        x += tw + 6;
        let sw = if summary.is_empty() {
            0
        } else {
            self.small_w(summary)
        };
        let sx = r.right() - 8 - sw;
        // A dotted leader between the title and the summary.
        let mut lx = x;
        while lx < sx - 6 {
            self.fill(Rect::new(lx, ty + 6, 1, 1), c.line);
            lx += 3;
        }
        if sw > 0 {
            let sy = ty + 4 - self.small.height / 2;
            self.small_text(sx, sy, summary, c.fg);
        }
        r.y + title_h()
    }

    /// A one-pixel line between two points.
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: u32) {
        let (dx, dy) = ((x1 - x0).abs(), (y1 - y0).abs());
        let n = dx.max(dy).max(1);
        for i in 0..=n {
            let x = x0 + (x1 - x0) * i / n;
            let y = y0 + (y1 - y0) * i / n;
            self.cv.fill(Rect::new(x, y, 1, 1), color);
        }
    }

    /// A tooltip box with lines of small text, kept inside `bounds`.
    pub fn tooltip(&mut self, at: (i32, i32), lines: &[&str], bounds: Rect) {
        let w = lines.iter().map(|l| self.small_w(l)).max().unwrap_or(0) + 12;
        let h = lines.len() as i32 * self.small_h() + 8;
        let mut x = at.0 + 12;
        let mut y = at.1 + 12;
        if x + w > bounds.right() - 2 {
            x = at.0 - 12 - w;
        }
        if y + h > bounds.bottom() - 2 {
            y = at.1 - 8 - h;
        }
        x = x.max(bounds.x + 2);
        y = y.max(bounds.y + 2);
        let r = Rect::new(x, y, w, h);
        let c = *self.c;
        self.fill(r, blend(c.panel, c.fg, 0.06));
        self.cv.frame(r, c.accent, 1);
        let mut ly = y + 4;
        for (i, l) in lines.iter().enumerate() {
            self.small_text(x + 6, ly, l, if i == 0 { c.accent } else { c.fg });
            ly += self.small_h();
        }
    }
}

pub fn title_h() -> i32 {
    20
}

/// One graph: its place, scale and look. `get(series, column)` gives the
/// value of a column (0 is the oldest); NaN is no data.
pub struct Graph {
    pub r: Rect,
    pub max: f32,
    pub two: bool,
    pub mirror: bool,
    pub c1: u32,
    pub c2: u32,
    pub unit: Unit,
    /// Columns between vertical grid lines, and the sample counter that
    /// makes them scroll with the data.
    pub grid: u64,
    pub stamp: u64,
    pub label: bool,
    /// The largest sample of the main series (column, value).
    pub peak: Option<(usize, f32)>,
    /// New samples scroll the cached picture (live); otherwise any change
    /// of `stamp` draws it all again (the 24-hour view).
    pub scroll: bool,
}

pub fn fmt_value(s: &mut String, v: f32, unit: Unit) {
    use std::fmt::Write;
    match unit {
        Unit::Pct => {
            let _ = write!(s, "{v:.0} %");
        }
        Unit::Rate => nirusys::fmt::rate(s, v as f64),
        Unit::Temp => {
            let _ = write!(s, "{v:.0} °C");
        }
        Unit::Watts => {
            let _ = write!(s, "{v:.1} W");
        }
    }
}

/// The scale of a graph: 100 for shares, a nice ceiling over the peak for
/// the rest.
pub fn auto_max(unit: Unit, peak: f32) -> f32 {
    match unit {
        Unit::Pct => 100.0,
        Unit::Rate => scale::nice_ceiling(peak as f64, 4096.0) as f32,
        Unit::Temp => scale::nice_ceiling(peak as f64, 50.0).max(60.0) as f32,
        Unit::Watts => scale::nice_ceiling(peak as f64, 5.0) as f32,
    }
}

/// The rendered phosphor of one graph, kept between frames: a new sample
/// shifts it one column left and draws only the new column, instead of
/// the whole graph.
#[derive(Default)]
pub struct GraphCache {
    buf: Vec<u32>,
    r: Rect,
    key: u64,
    stamp: u64,
}

impl Graph {
    fn key(&self, p: &Painter) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for v in [
            self.max.to_bits() as u64,
            self.two as u64
                | (self.mirror as u64) << 1
                | (p.glow as u64) << 2
                | (p.scanlines as u64) << 3,
            self.c1 as u64,
            self.c2 as u64,
            p.c.graph as u64,
            p.c.fg as u64,
            self.grid,
            self.scroll as u64,
        ] {
            h = (h ^ v).wrapping_mul(0x100_0000_01b3);
        }
        h
    }
}

/// Draw columns `c0..` of a graph's phosphor (background, grid, traces,
/// glow, scanlines) into `cv`.
fn render(
    cv: &mut Canvas,
    c: &Colors,
    g: &Graph,
    get: &dyn Fn(usize, usize) -> f32,
    c0: usize,
    glow: bool,
    scanlines: bool,
) {
    let r = g.r;
    let n = r.w as usize;
    // One column more than asked: the new column's glow reaches into it.
    let c0 = c0.saturating_sub(1);
    let strip = Rect::new(r.x + c0 as i32, r.y, r.w - c0 as i32, r.h);
    let old_clip = cv.clip();
    cv.set_clip(strip.intersect(&old_clip));
    cv.fill(strip, c.graph);
    let gridc = blend(c.graph, c.fg, 0.10);
    // The dots scroll with the samples, like the minute lines.
    for i in c0..n {
        let age = (n - 1 - i) as u64;
        if g.stamp.wrapping_sub(age) % 4 == 0 {
            for q in 1..4 {
                cv.fill(Rect::new(r.x + i as i32, r.y + r.h * q / 4, 1, 1), gridc);
            }
        }
    }
    if g.grid > 0 {
        for i in c0..n {
            let age = (n - 1 - i) as u64;
            if g.stamp >= age && (g.stamp - age) % g.grid == 0 {
                let x = r.x + i as i32;
                let mut y = r.y + 1;
                while y < r.bottom() {
                    cv.fill(Rect::new(x, y, 1, 1), gridc);
                    y += 3;
                }
            }
        }
    }
    let mid = r.y + r.h / 2;
    if g.mirror {
        cv.fill(
            Rect::new(strip.x, mid, strip.w, 1),
            blend(c.graph, c.fg, 0.18),
        );
    }
    let series = if g.two { 2 } else { 1 };
    for s in 0..series {
        let col = if s == 0 { g.c1 } else { g.c2 };
        let down = g.mirror && s == 1;
        let (base, h) = if g.mirror {
            (mid, r.h / 2 - 1)
        } else {
            (r.bottom(), r.h - 1)
        };
        let top_of = |v: f32| {
            let dy = scale::y_of(v, g.max, h);
            if down {
                base + 1 + dy
            } else {
                base - dy
            }
        };
        // Start one column early: its trace joins and its glow reaches in.
        let start = c0.saturating_sub(1);
        let mut prev: Option<i32> = if start > 0 {
            let v = get(s, start - 1);
            v.is_finite().then(|| top_of(v))
        } else {
            None
        };
        for i in start..n {
            let v = get(s, i);
            let x = r.x + i as i32;
            if !v.is_finite() {
                prev = None;
                continue;
            }
            let dy = scale::y_of(v, g.max, h);
            let top = top_of(v);
            if dy > 0 {
                if down {
                    cv.vgrad(x, base + 1, top, col, 22, 110);
                } else {
                    cv.vgrad(x, top, base, col, 110, 22);
                }
            }
            let (a, b) = match prev {
                Some(p) => (p.min(top), p.max(top)),
                None => (top, top),
            };
            cv.fill(Rect::new(x, a, 1, b - a + 1), col);
            if glow {
                cv.vgrad(x, a - 3, a, col, 0, 70);
                cv.vgrad(x, b + 1, b + 4, col, 70, 0);
                cv.vgrad(x - 1, a, b + 1, col, 45, 45);
                cv.vgrad(x + 1, a, b + 1, col, 45, 45);
            }
            prev = Some(top);
        }
    }
    if scanlines {
        cv.scanlines(strip, if c.light { 12 } else { 30 });
    }
    cv.set_clip(old_clip);
}

impl Painter<'_> {
    pub fn graph(
        &mut self,
        g: &Graph,
        get: &dyn Fn(usize, usize) -> f32,
        cache: Option<&mut GraphCache>,
    ) {
        let r = g.r;
        if !self.sees(r) || r.w < 4 || r.h < 4 {
            return;
        }
        let c = *self.c;
        let n = r.w as usize;
        match cache {
            Some(gc) => {
                let key = g.key(self);
                let size = (r.w * r.h) as usize;
                let fresh = gc.r != r || gc.key != key || gc.buf.len() != size;
                let k = g.stamp.wrapping_sub(gc.stamp);
                let c0 = if fresh || g.stamp < gc.stamp || k >= n as u64 || (!g.scroll && k > 0) {
                    Some(0)
                } else if k > 0 {
                    Some(n - k as usize)
                } else {
                    None
                };
                if let Some(c0) = c0 {
                    if gc.buf.len() != size {
                        gc.buf = vec![0; size];
                    }
                    // SAFETY: the canvas lives only in this block, while
                    // the buffer is borrowed mutably.
                    let mut cv = unsafe { Canvas::from_raw(gc.buf.as_mut_ptr(), size) };
                    cv.set_tile(r);
                    if c0 > 0 {
                        cv.shift_left((n - c0) as i32);
                    }
                    render(&mut cv, &c, g, get, c0, self.glow, self.scanlines);
                    gc.r = r;
                    gc.key = key;
                    gc.stamp = g.stamp;
                }
                self.cv.blit(r, &gc.buf);
            }
            None => render(self.cv, &c, g, get, 0, self.glow, self.scanlines),
        }
        let mid = r.y + r.h / 2;
        // The peak of the main series: a marker and its value.
        if let Some((pi, pv)) = g.peak {
            if pv > 0.0 {
                let (base, h) = if g.mirror {
                    (mid, r.h / 2 - 1)
                } else {
                    (r.bottom(), r.h - 1)
                };
                let x = r.x + pi as i32;
                let y = base - scale::y_of(pv, g.max, h);
                for k in 0..3 {
                    self.fill(Rect::new(x - k, (y - 3 - k).max(r.y), 2 * k + 1, 1), c.fg);
                }
                if g.label {
                    let mut s = std::mem::take(&mut self.s);
                    s.clear();
                    s.push_str("pk ");
                    fmt_value(&mut s, pv, g.unit);
                    self.small_r(r.right() - 3, r.y + 1, &s, blend(c.fg, c.graph, 0.25));
                    self.s = s;
                }
            }
        }
        if g.label {
            let mut s = std::mem::take(&mut self.s);
            s.clear();
            fmt_value(&mut s, g.max, g.unit);
            let w = self.small_w(&s);
            self.tint(
                Rect::new(r.x + 1, r.y + 1, w + 4, self.small.height + 1),
                c.graph,
                170,
            );
            self.small_text(r.x + 3, r.y + 1, &s, c.muted);
            self.s = s;
        }
        self.cv.frame(r, blend(c.graph, c.border, 0.5), 1);
    }

    /// A small sparkline without decoration.
    pub fn spark(&mut self, r: Rect, max: f32, color: u32, get: &dyn Fn(usize) -> f32) {
        if !self.sees(r) {
            return;
        }
        let c = *self.c;
        self.fill(r, c.graph);
        for i in 0..r.w as usize {
            let v = get(i);
            if !v.is_finite() {
                continue;
            }
            let dy = scale::y_of(v, max, r.h - 1);
            let x = r.x + i as i32;
            if dy > 0 {
                self.cv
                    .vgrad(x, r.bottom() - dy, r.bottom(), color, 160, 40);
            }
            self.fill(Rect::new(x, r.bottom() - 1 - dy, 1, 1), color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::theme;

    fn painter_draw(
        cv: &mut Canvas,
        text: &mut Text,
        c: &Colors,
        g: &Graph,
        get: &dyn Fn(usize, usize) -> f32,
        cache: Option<&mut GraphCache>,
    ) {
        let body = text.size(13.0);
        let small = text.size(11.0);
        let mut p = Painter {
            cv,
            text,
            c,
            body,
            small,
            pixel: false,
            pixel_heads: true,
            glow: true,
            scanlines: true,
            s: String::new(),
        };
        p.graph(g, get, cache);
    }

    /// A scrolled cached graph is the same picture as one drawn whole.
    #[test]
    fn cached_graph_equals_a_full_redraw() {
        let Ok(mut text) = Text::new(None) else {
            return; // no font on this machine
        };
        let c = Colors::from_theme(
            &theme::load_from(std::path::Path::new("/nonexistent"), None).palette,
        );
        let r = Rect::new(10, 5, 60, 30);
        let data = |stamp: u64, i: usize, n: usize| {
            let t = stamp as i64 - (n - 1 - i) as i64;
            if t < 0 {
                f32::NAN
            } else {
                ((t * 37 % 100) as f32).abs()
            }
        };
        let graph = |stamp: u64| Graph {
            r,
            max: 100.0,
            two: false,
            mirror: false,
            c1: c.accent,
            c2: c.second,
            unit: Unit::Pct,
            grid: 7,
            stamp,
            label: false,
            peak: None,
            scroll: true,
        };
        let mut cache = GraphCache::default();
        let mut a = Canvas::new(80, 40);
        for stamp in [20u64, 21, 22, 25] {
            let g = graph(stamp);
            let get = |_s: usize, i: usize| data(stamp, i, 60);
            painter_draw(&mut a, &mut text, &c, &g, &get, Some(&mut cache));
        }
        let mut b = Canvas::new(80, 40);
        let g = graph(25);
        let get = |_s: usize, i: usize| data(25, i, 60);
        painter_draw(&mut b, &mut text, &c, &g, &get, None);
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                assert_eq!(a.get(x, y), b.get(x, y), "pixel {x},{y}");
            }
        }
    }

    #[test]
    fn scales_and_levels() {
        assert_eq!(auto_max(Unit::Pct, 3.0), 100.0);
        assert_eq!(auto_max(Unit::Rate, 0.0), 5.0 * 1024.0);
        assert_eq!(auto_max(Unit::Temp, 20.0), 60.0);
        assert_eq!(auto_max(Unit::Watts, 7.3), 10.0);
        let c = Colors::from_theme(
            &theme::load_from(std::path::Path::new("/nonexistent"), None).palette,
        );
        assert_eq!(c.level(10.0, 70.0, 90.0), c.ok);
        assert_eq!(c.level(75.0, 70.0, 90.0), c.warn);
        assert_eq!(c.level(95.0, 70.0, 90.0), c.err);
    }
}
