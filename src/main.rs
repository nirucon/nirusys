//! NIRUSYS: a retro system monitor for the NIRUX desktop.
mod app;
mod draw;
mod gui;
mod keymap;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::Ordering;

/// The system allocator, counting allocations (one relaxed add each) so
/// the GUI test can check that a steady tick allocates nothing.
struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        gui::shell::ALLOCS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        gui::shell::ALLOCS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static A: Counting = Counting;

const HELP: &str = "NIRUSYS, a retro system monitor for NIRUX

Usage:
  nirusys            the full window: every panel
  nirusys --widget   a narrow column on the desktop, below other windows
  nirusys --mini     one strip: CPU, memory, network, temperature
  nirusys --text     one sample as plain text
  nirusys --bench    draw every panel off screen and print the time each takes
  nirusys --version

Settings: ~/.config/nirusys/config.toml. Press ? in the window for every key.";

fn main() {
    nirukit::app::init("nirusys");
    let started = std::time::Instant::now();
    let mut mode = draw::Mode::Full;
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "--version" | "-V" => {
                println!("NIRUSYS {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--help" | "-h" => {
                println!("{HELP}");
                return;
            }
            "--widget" | "-w" => mode = draw::Mode::Widget,
            "--mini" | "-m" => mode = draw::Mode::Mini,
            "--bench" => {
                app::bench();
                return;
            }
            "--text" | "-t" => {
                print!("{}", app::text_report());
                return;
            }
            other => {
                eprintln!("nirusys: unknown option {other} (try --help)");
                std::process::exit(2);
            }
        }
    }
    // One connection for the screen size and the window: a second connect
    // costs as much as the rest of the start.
    let conn = x11rb::connect(None).ok();
    let screen = conn
        .as_ref()
        .map(|(c, n)| gui::x::screen_of(c, *n))
        .unwrap_or((1920, 1080));
    let mut a = app::SysApp::new(mode, screen);
    let opts = gui::shell::Opts {
        title: "NIRUSYS",
        class: "nirusys",
        size: a.initial_size(),
        pos: a.initial_pos(),
        min: (240, 26),
        kind: a.kind(),
        icon: gui::icons,
        watch: Vec::new(),
        claim: None,
        conn,
    };
    if let Err(e) = gui::shell::run(&mut a, opts, started) {
        eprintln!("nirusys: {e}");
        std::process::exit(1);
    }
}
