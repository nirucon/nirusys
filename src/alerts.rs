//! Alerts: a freedesktop notification when a value crosses its threshold,
//! once. It is armed again only after the value has fallen back past the
//! threshold by the hysteresis, and the same alert never fires twice within
//! the cooldown.

#[derive(Clone, Copy, Debug, Default)]
struct State {
    active: bool,
    last: Option<i64>,
}

#[derive(Debug, Default)]
pub struct Alerts {
    states: Vec<(String, State)>,
}

impl Alerts {
    /// `value` against `threshold` (above is bad; pass negated values for
    /// "below is bad"). True when a notification should go out now.
    pub fn check(
        &mut self,
        id: &str,
        value: f32,
        threshold: f32,
        hysteresis: f32,
        now: i64,
        cooldown: i64,
    ) -> bool {
        if !value.is_finite() {
            return false;
        }
        let st = match self.states.iter().position(|(n, _)| n == id) {
            Some(i) => &mut self.states[i].1,
            None => {
                self.states.push((id.to_string(), State::default()));
                &mut self.states.last_mut().unwrap().1
            }
        };
        if st.active {
            if value < threshold - hysteresis {
                st.active = false;
            }
            return false;
        }
        if value < threshold {
            return false;
        }
        st.active = true;
        if st.last.is_some_and(|t| now - t < cooldown) {
            return false;
        }
        st.last = Some(now);
        true
    }
}

/// The command that shows a notification: notify-send, else gdbus.
pub fn notify_command(title: &str, body: &str, critical: bool) -> Option<(String, Vec<String>)> {
    let have = |p: &str| {
        std::env::var_os("PATH")
            .is_some_and(|path| std::env::split_paths(&path).any(|d| d.join(p).is_file()))
    };
    if have("notify-send") {
        return Some((
            "notify-send".into(),
            vec![
                "-a".into(),
                "NIRUSYS".into(),
                "-i".into(),
                "nirusys".into(),
                "-u".into(),
                if critical { "critical" } else { "normal" }.into(),
                title.into(),
                body.into(),
            ],
        ));
    }
    if have("gdbus") {
        let q = |s: &str| format!("\"{}\"", s.replace(['\\', '"'], ""));
        return Some((
            "gdbus".into(),
            vec![
                "call".into(),
                "--session".into(),
                "--dest=org.freedesktop.Notifications".into(),
                "--object-path=/org/freedesktop/Notifications".into(),
                "--method=org.freedesktop.Notifications.Notify".into(),
                "NIRUSYS".into(),
                "0".into(),
                "nirusys".into(),
                q(title),
                q(body),
                "[]".into(),
                format!("{{\"urgency\": <byte {}>}}", if critical { 2 } else { 1 }),
                "-1".into(),
            ],
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fires_once_with_hysteresis_and_cooldown() {
        let mut a = Alerts::default();
        let c = 600;
        assert!(!a.check("t", 90.0, 95.0, 5.0, 0, c));
        assert!(a.check("t", 96.0, 95.0, 5.0, 10, c));
        // Still hot: no repeat.
        assert!(!a.check("t", 99.0, 95.0, 5.0, 20, c));
        // Within the hysteresis band: still armed off.
        assert!(!a.check("t", 92.0, 95.0, 5.0, 30, c));
        assert!(!a.check("t", 96.0, 95.0, 5.0, 40, c));
        // Cooled down, hot again, but inside the cooldown.
        assert!(!a.check("t", 80.0, 95.0, 5.0, 50, c));
        assert!(!a.check("t", 97.0, 95.0, 5.0, 60, c));
        // Cooled again and after the cooldown: fires.
        assert!(!a.check("t", 80.0, 95.0, 5.0, 700, c));
        assert!(a.check("t", 97.0, 95.0, 5.0, 710, c));
        // "Below is bad" with negated values: battery at 8 % with 10 %.
        assert!(a.check("bat", -8.0, -10.0, 3.0, 0, c));
        assert!(!a.check("t", f32::NAN, 95.0, 5.0, 2000, c));
    }
}
