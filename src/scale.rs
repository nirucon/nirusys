//! Graph scales: a fixed 0..100 for shares, and for rates a "nice"
//! ceiling (1, 2, 5 times a power of ten, in binary units) above the
//! largest visible value, never below a floor so that idle noise does not
//! fill the graph.

/// The smallest 1/2/5 x 10^n x 1024^k at or above `v` (at least `floor`).
pub fn nice_ceiling(v: f64, floor: f64) -> f64 {
    let v = v.max(floor).max(1e-9);
    let mut unit = 1.0;
    while v >= unit * 1024.0 {
        unit *= 1024.0;
    }
    let x = v / unit;
    let mag = 10f64.powf(x.log10().floor());
    for m in [1.0, 2.0, 5.0, 10.0] {
        if x <= m * mag * (1.0 + 1e-9) {
            let c = m * mag * unit;
            // 1000 KiB shows as "1000 KiB"; 1024 reads better as 1 MiB.
            return if m * mag >= 1000.0 { unit * 1024.0 } else { c };
        }
    }
    10.0 * mag * unit
}

/// The y offset (0 at the bottom, `h` at the top) of `v` on scale `max`.
pub fn y_of(v: f32, max: f32, h: i32) -> i32 {
    if max <= 0.0 || !v.is_finite() {
        return 0;
    }
    ((v / max).clamp(0.0, 1.0) * h as f32).round() as i32
}

/// The index and value of the largest finite sample.
pub fn peak(v: impl Iterator<Item = f32>) -> Option<(usize, f32)> {
    let mut best: Option<(usize, f32)> = None;
    for (i, x) in v.enumerate() {
        if x.is_finite() && best.is_none_or(|(_, b)| x > b) {
            best = Some((i, x));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ceilings() {
        assert_eq!(nice_ceiling(3.0, 1.0), 5.0);
        assert_eq!(nice_ceiling(0.0, 4096.0), 5.0 * 1024.0);
        assert_eq!(nice_ceiling(150.0 * 1024.0, 1.0), 200.0 * 1024.0);
        assert_eq!(nice_ceiling(900.0 * 1024.0, 1.0), 1024.0 * 1024.0);
        assert_eq!(nice_ceiling(1.5 * 1048576.0, 1.0), 2.0 * 1048576.0);
        assert_eq!(nice_ceiling(2.0 * 1048576.0, 1.0), 2.0 * 1048576.0);
        assert_eq!(nice_ceiling(42.0, 1.0), 50.0);
    }

    #[test]
    fn y_and_peak() {
        assert_eq!(y_of(50.0, 100.0, 40), 20);
        assert_eq!(y_of(500.0, 100.0, 40), 40);
        assert_eq!(y_of(f32::NAN, 100.0, 40), 0);
        assert_eq!(y_of(1.0, 0.0, 40), 0);
        let p = peak([1.0, f32::NAN, 7.0, 3.0].into_iter()).unwrap();
        assert_eq!(p, (2, 7.0));
        assert!(peak([f32::NAN].into_iter()).is_none());
    }
}
