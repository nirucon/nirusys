//! System sources. Every path goes through [`root::path`], so with
//! `NIRUSYS_ROOT=/some/dir` the whole program reads a fake /proc and /sys
//! (the GUI test and the screenshots use that; no real host data).
pub mod cpu;
pub mod disk;
pub mod gpu;
pub mod hwmon;
pub mod info;
pub mod mem;
pub mod net;
pub mod nl80211;
pub mod parse;
pub mod power;
pub mod procs;
pub mod rd;
pub mod root;
pub mod services;
pub mod tailscale;
pub mod updates;
