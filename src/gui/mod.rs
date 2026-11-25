//! The NIRU X11 toolkit as NIRUSYS uses it: a tile canvas in shared memory,
//! text in the theme font and an 8x8 pixel font, the NIRUX theme, and the
//! event loop. The pixel font, text and theme modules are shared by copy
//! with NIRUSID and the other NIRU tools, so not every function is used.
#![allow(dead_code)]
pub mod canvas;
pub mod paint;
pub mod pixfont;
pub mod shell;
pub mod text;
pub mod theme;
pub mod x;

use canvas::{Canvas, Rect};
use theme::{blend, Palette};

/// ARGB window icons: a framed screen with a phosphor graph.
pub fn icons(p: &Palette) -> Vec<(u32, u32, Vec<u32>)> {
    [16u32, 32, 48]
        .iter()
        .map(|&s| {
            let si = s as i32;
            let mut cv = Canvas::new(si, si);
            let b = (si / 10).max(1);
            cv.fill(Rect::new(0, 0, si, si), blend(p.border, p.accent, 0.5));
            cv.fill(
                Rect::new(b, b, si - 2 * b, si - 2 * b),
                blend(p.background, 0, 0.3),
            );
            // A rising and falling trace.
            let pts = [0.3f32, 0.45, 0.35, 0.7, 0.55, 0.85, 0.6, 0.4];
            let w = si - 2 * b - 2;
            let h = si - 2 * b - 2;
            for x in 0..w {
                let f = x as f32 / w as f32 * (pts.len() - 1) as f32;
                let i = (f as usize).min(pts.len() - 2);
                let v = pts[i] + (pts[i + 1] - pts[i]) * (f - i as f32);
                let y = b + 1 + h - (v * h as f32) as i32;
                cv.vgrad(b + 1 + x, y, si - b - 1, p.accent, 140, 20);
                cv.fill(Rect::new(b + 1 + x, y, 1, (si / 24).max(1)), p.foreground);
            }
            let argb = cv.pixels().iter().map(|v| 0xff00_0000 | v).collect();
            (s, s, argb)
        })
        .collect()
}
