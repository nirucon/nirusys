//! The key table (NIRUKIT's key standard: `?`/`F1` help, `Esc` closes the
//! help, `Ctrl+Q`/`Ctrl+W` quit) and the help screen's lines drawn from it.
use crate::gui::shell::KeyEv;
use nirukit::keys::{Keymap, CLOSE_KEYS, HELP_KEYS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Collapse or expand a panel: the digit says which.
    Panel,
    ExpandAll,
    CollapseAll,
    History,
    Units,
    Glow,
    Scanlines,
    Reload,
    PageUp,
    PageDown,
    Top,
    Bottom,
    Help,
    Close,
    Quit,
}

pub fn keymap() -> Keymap<Act> {
    Keymap::new()
        .bind(
            "1, 2, 3, 4, 5, 6, 7, 8, 9, 0",
            Act::Panel,
            "collapse or expand that panel",
        )
        .bind("a", Act::ExpandAll, "expand every panel")
        .bind("c", Act::CollapseAll, "collapse every panel")
        .bind("h", Act::History, "live graphs or the last 24 hours")
        .bind("t", Act::Units, "°C or °F")
        .bind("g", Act::Glow, "glow on or off")
        .bind("s", Act::Scanlines, "scanlines on or off")
        .bind("r", Act::Reload, "read the configuration again")
        .bind("PgUp", Act::PageUp, "scroll up")
        .bind("PgDn", Act::PageDown, "scroll down")
        .bind("Home", Act::Top, "to the top")
        .bind("End", Act::Bottom, "to the bottom")
        .bind(HELP_KEYS, Act::Help, "this help")
        .bind(CLOSE_KEYS, Act::Close, "close the help")
        .bind("Ctrl+Q, Ctrl+W, q", Act::Quit, "quit")
}

/// What the mouse does, under the keys.
pub const MOUSE: &[(&str, &str)] = &[
    ("wheel", "scroll when the panels do not fit"),
    ("mouse", "hover for exact values; click a title to collapse"),
];

/// The help screen's lines: the table, then the mouse.
pub fn help_rows(map: &Keymap<Act>) -> Vec<(String, &'static str)> {
    let mut rows: Vec<(String, &'static str)> =
        map.help().into_iter().flat_map(|s| s.rows).collect();
    rows.extend(MOUSE.iter().map(|(k, v)| (k.to_string(), *v)));
    rows
}

/// The action of a key. As before, the keys do not mind Shift, Ctrl or
/// Alt held with them (`Q` quits too), except where the table says.
pub fn lookup(map: &Keymap<Act>, k: &KeyEv) -> Option<Act> {
    map.lookup(k).or_else(|| {
        let ch = k.ch.map(|c| c.to_ascii_lowercase());
        let sym = match ch {
            Some(c) if c.is_ascii() => c as u32,
            _ => k.sym,
        };
        let plain = KeyEv {
            sym,
            ctrl: false,
            shift: false,
            alt: false,
            logo: false,
            base: k.base,
            ch,
        };
        map.lookup(&plain)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(sym: u32, ctrl: bool, shift: bool) -> KeyEv {
        KeyEv {
            sym,
            ctrl,
            shift,
            alt: false,
            logo: false,
            base: if (0x41..=0x5a).contains(&sym) {
                sym + 0x20
            } else {
                sym
            },
            ch: crate::gui::shell::keysym_char(sym),
        }
    }

    #[test]
    fn table_is_sound() {
        assert!(keymap().problems().is_empty(), "{:?}", keymap().problems());
    }

    #[test]
    fn keys_as_before_and_the_standard() {
        let m = keymap();
        assert_eq!(lookup(&m, &ev(0x3f, false, true)), Some(Act::Help));
        assert_eq!(lookup(&m, &ev(0xffbe, false, false)), Some(Act::Help));
        assert_eq!(lookup(&m, &ev(0xff1b, false, false)), Some(Act::Close));
        assert_eq!(lookup(&m, &ev(0x71, true, false)), Some(Act::Quit));
        assert_eq!(lookup(&m, &ev(0x77, true, false)), Some(Act::Quit));
        assert_eq!(lookup(&m, &ev(0x71, false, false)), Some(Act::Quit));
        // Shift and Ctrl never mattered.
        assert_eq!(lookup(&m, &ev(0x51, false, true)), Some(Act::Quit));
        assert_eq!(lookup(&m, &ev(0x47, false, true)), Some(Act::Glow));
        assert_eq!(lookup(&m, &ev(0x67, true, false)), Some(Act::Glow));
        assert_eq!(lookup(&m, &ev(0x30, false, false)), Some(Act::Panel));
        assert_eq!(lookup(&m, &ev(0x35, false, false)), Some(Act::Panel));
        assert_eq!(lookup(&m, &ev(0xff55, true, false)), Some(Act::PageUp));
        assert_eq!(lookup(&m, &ev(0xff57, false, false)), Some(Act::Bottom));
        // Plain w is nothing; only Ctrl+W closes.
        assert_eq!(lookup(&m, &ev(0x77, false, false)), None);
    }

    #[test]
    fn help_is_the_table() {
        let rows = help_rows(&keymap());
        assert_eq!(rows[0].0, "1, 2, 3, 4, 5, 6, 7, 8, 9, 0");
        assert!(rows.iter().any(|r| r.0 == "?, F1" && r.1 == "this help"));
        assert!(rows.iter().any(|r| r.0 == "Ctrl+Q, Ctrl+W, q"));
        assert_eq!(rows.last().map(|r| r.0.as_str()), Some("mouse"));
    }
}
