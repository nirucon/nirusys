//! NIRUSYS library: everything that reads the system (from /proc and /sys,
//! through a root that the tests point at a fake tree), the history rings,
//! the graph scales, the configuration and the alerts. The window lives in
//! the binary (`src/main.rs`, `src/app.rs`, `src/draw.rs`, `src/gui`).
pub mod alerts;
pub mod birth;
pub mod config;
pub mod fmt;
pub mod history;
pub mod monitor;
pub mod scale;
pub mod sys;
pub mod worker;
