# NIRUSYS

A retro system monitor for the NIRUX desktop: framed panels with pixel
headings, phosphor graphs with a slight glow, and everything a nerd wants to
see about the computer, drawn so cheaply that it can stay on screen all day.

**Status: alpha** · Part of the [NIRUX](https://github.com/nirucon/nirux) suite · [MIT License](LICENSE)

![NIRUSYS](docs/screenshots/main.png)

More screenshots: [widget mode](docs/screenshots/widget.png),
[mini strip](docs/screenshots/mini.png). They are taken by the GUI test
from a made-up computer called "mainframe" (a fake /proc and /sys), so no
real host data is shown.

## About

NIRUSYS is an optional NIRUX extra. It reads /proc and /sys directly, the
same way on Debian, Arch and Void, draws its own window on X11 in the live
NIRUX theme colours, and is built to be left running: one main thread
wakes once a second, reads a few kept-open files, redraws only what
changed, and sleeps. When the window is hidden or covered nothing is drawn
at all; the history keeps being sampled.

There are three ways to run it: the full window with every panel, a narrow
widget column that sits on the desktop below the other windows (like
conky), and a one-line mini strip.

## Features

- **Header:** host name with a blinking cursor, distribution, kernel, NIRUX
  version, window manager, uptime, load averages, task count, the clock with
  the ISO week, a heartbeat trace, and the day the operating system was
  installed with its age ("installed 2024-03-02, 1 y 268 d ago"; hover
  for where that date comes from).
- **CPU:** a graph of the busy share (with iowait as a second trace), user,
  system, iowait, irq and steal, context switches and interrupts per
  second, the model, governor and temperature, and per core a bar, the
  frequency and a sparkline.
- **Memory:** used, cache, buffers and available in one bar, swap, zram
  with the compression algorithm and ratio, a graph of memory and swap, and
  pressure stall information (PSI) for CPU, memory and I/O.
- **Disks:** every real file system with its usage, and per disk the read
  and write rates in a mirrored graph, busy time, temperature (NVMe and
  drivetemp sensors) and SMART health when `smartctl` works without root,
  else the SMART line of the NIRUX weekly checkup.
- **Network:** per interface the receive and send rates in a mirrored graph
  and the address; for Wi-Fi the SSID, band, signal and bit rates (from
  nl80211); Tailscale on or off and your own computers on the tailnet,
  online first.
- **GPU:** Intel i915 and xe (actual and maximum frequency, busy estimated
  from the RC6 residency), AMD amdgpu (busy, VRAM, temperature, power) and
  NVIDIA through `nvidia-smi`.
- **Sensors:** every hwmon chip with its labels: temperatures (coloured as
  they near the critical value), fans, voltages, power and current, and a
  graph of the CPU temperature.
- **Battery:** charge, state, power draw with a graph, time left or to
  full, health (full against design capacity) and cycle count.
- **Processes:** the five busiest by CPU and by memory.
- **System:** pending updates (the count NIRUBAR keeps), failed services
  (systemd, or runit on Void), the last NIRUX update, install and boot
  dates.
- **History:** 24 hours at one-minute resolution survive restarts (a 68 KiB
  file); `h` switches every graph between live and the last day.
- **Alerts:** a desktop notification when a value crosses its threshold
  (CPU temperature, a full file system, low battery, memory pressure,
  failed services), once, with hysteresis and a cooldown. Only a file
  system at 95 % and the CPU at 95 °C are on by default.
- **Hover** shows exact values: the time and values under the pointer on
  any graph, the split of a core, a file system's sizes.
- **The look:** live NIRUX theme colours, the 8x8 pixel font of NIRUSID for
  headings, numbered panels with corner brackets, phosphor graphs with a
  glow, scanlines and a grid that scrolls with the data, a peak marker and
  the scale on every graph. Glow and scanlines can be turned off.

## Requirements

- Linux with an X11 session (Debian, Arch or Void, as NIRUX).
- For building: Rust 1.85 or newer and a C compiler (for linking).
- Optional, each adds a little: `notify-send` or `gdbus` (alerts),
  `fc-match` (the theme font, Nirufont Mono when it is installed, else
  JetBrains Mono; DejaVu Sans Mono otherwise), `tailscale`,
  `smartctl`, `nvidia-smi`, `systemctl` (systemd systems).

## Installation

NIRUX installs the prebuilt bundle from the GitHub release
(`nirusys-VERSION-x86_64-linux.tar.gz`, checked against the SHA-256 that
NIRUX pins): no cargo and no build, a few seconds. To install a
downloaded bundle yourself, unpack it and run
`./install.sh --prebuilt .` in its folder. The steps below build from
source.

Every release also publishes the program, its desktop entry and icon as separate
assets, a `nirux-app` file that tells NIRUX what each one is, and
`SHA256SUMS` over all assets. Newer NIRUX versions install these into a
program generation and update them with small deltas; the bundle stays for
older ones.

### With NIRUX

```sh
nirux extras install nirusys
nirux extras update            # later, for the extras you selected
```

NIRUX downloads the pinned source of a NIRUSYS release, verifies it and runs
its `install.sh`, which builds NIRUSYS on the computer. In NIRUX,
`nirux manual extras` has the short tour.

### Standalone

```sh
git clone https://github.com/nirucon/nirusys
cd nirusys
./install.sh                   # asks before installing build packages
./install.sh --yes             # installs them without asking
./install.sh --no-deps         # never installs system packages
```

What `install.sh` does:

1. Installs the missing build packages with the distribution's package
   manager and `sudo` (after asking, or at once with `--yes` or when NIRUX
   sets `NIRUX_ASSUME_YES=1`):

   | Distribution | Packages |
   |---|---|
   | Debian, Ubuntu | `cargo gcc` |
   | Arch | `rust gcc` |
   | Void | `cargo gcc` |

2. Builds with `cargo build --release --locked` and installs
   `~/.local/bin/nirusys`, the icon and
   `~/.local/share/applications/nirusys.desktop` (Categories
   `System;Monitor;`, with actions for the widget and the mini strip).

NIRUSYS never needs root while it runs.

## Usage

```sh
nirusys              # the full window
nirusys --widget     # the desktop column
nirusys --mini       # the strip
nirusys --text       # one sample as plain text (and every install date witness)
nirusys --version
```

| Key | Action |
|---|---|
| `1` … `9`, `0` | Collapse or expand panel 1 … 10 (a click on a title does the same) |
| `a` / `c` | Expand / collapse every panel |
| `h` | Live graphs or the last 24 hours |
| `t` | °C or °F |
| `g` / `s` | Glow / scanlines on or off |
| `r` | Read the configuration again |
| `PgUp` `PgDn` `Home` `End`, wheel | Scroll when the panels do not fit |
| `?` or `F1` | All keys (the help is drawn from the same table the keys are read with) |
| `Esc` | Close the help |
| `Ctrl+Q`, `Ctrl+W` or `q` | Quit |

The keys follow the NIRUX key standard from NIRUKIT's `keys` (`?`/`F1`
help, `Esc` closes the top layer, `Ctrl+Q`/`Ctrl+W` quit).

The widget and the mini strip take no keyboard focus; they have no keys.
Collapsed panels and the live or 24-hour choice are remembered.

## Configuration

`~/.config/nirusys/config.toml`; every key is optional.

```toml
interval = 1.0                 # seconds between samples (0.25 to 10)
panels = ["cpu", "memory", "disks", "network", "gpu", "sensors",
          "battery", "processes", "system"]
temperature = "c"              # or "f"
font = "mixed"                 # pixel headings and theme font values; "pixel" or "ttf"
history = true                 # keep 24 hours in ~/.local/state/nirusys
glow = true
scanlines = true
net_ignore = ["lo", "veth*", "br-*", "docker*", "virbr*", "vnet*"]
disk_ignore = []               # e.g. ["sdz"]
fs_ignore = []                 # mount points, e.g. ["/var/lib/docker*"]
sensor_ignore = []             # hwmon chip names, e.g. ["iwlwifi_1"]

[widget]
corner = "top-right"           # top-left, top-right, bottom-left, bottom-right
margin_x = 16
margin_y = 40                  # leaves room for NIRUBAR at the top
width = 300
panels = ["cpu", "memory", "network", "disks", "sensors"]
mode = "desktop"               # or "override" (see below)

[mini]
corner = "bottom-right"
margin_x = 16
margin_y = 16
items = ["host", "cpu", "mem", "net", "temp"]   # also "gpu", "bat", "clock"
mode = "desktop"

[alerts]
enabled = true
cooldown = 600                 # seconds before the same alert again
cpu_temp = 95                  # °C, 0 is off
disk_full = 95                 # percent used of any file system, 0 is off
battery_low = 0                # percent left while discharging, 0 is off
memory_pressure = 0            # PSI memory "some" over 10 s in percent, 0 is off
failed_services = false
```

`panels` chooses the panels of the full window and their order, like the
modules of NIRUPANEL; the digit keys follow that order. Colours and the font
come from the active NIRUX theme (`_NIRUWM_THEME` on the root window,
`~/.config/niruwm/`) and change as soon as the theme does.

## Widget mode and the window manager

`nirusys --widget` opens a column of the configured width in a corner, as
tall as its panels (within the screen). The window is a
`_NET_WM_WINDOW_TYPE_DESKTOP` window with the states `STICKY`, `BELOW`,
`SKIP_TASKBAR` and `SKIP_PAGER`, `_NET_WM_DESKTOP` 0xFFFFFFFF, no input
focus (WM_HINTS) and no decorations, and it puts itself at the bottom of the
stack whenever it becomes visible.

In NIRUWM today such a window is mapped, lowered once and then left alone:
it is not tiled, not bordered, never focused, not listed, and stays on every
workspace and monitor; NIRUSYS keeps it at the bottom. NIRUWM does not yet
read the sticky, below and skip states, so other window managers may treat
it differently. `mode = "override"` makes it an override-redirect window
instead, which no window manager touches at all (a compositor may then
treat it like a popup).

## Files and paths

| Path | Purpose |
|---|---|
| `~/.local/bin/nirusys` | The program |
| `~/.config/nirusys/config.toml` | Settings |
| `~/.local/state/nirusys/history.bin` | 24 hours at one-minute resolution (68 KiB) |
| `~/.local/state/nirusys/ui.toml` | Collapsed panels, live or 24 hours |
| `~/.cache/nirusys/font-*.txt` | The font fc-match found, so it is not asked again |
| `~/.cache/nirubar/updates` | Read: the pending update count NIRUBAR keeps |
| `~/.local/bin/nirux`, `~/.local/share/nirux/current` | Read: the NIRUX version and its last update |
| `/var/lib/nirux/checkup/latest` | Read: the SMART line of the NIRUX weekly checkup |

## How it works

- **Sampling.** One main thread with a timer (1 s by default). Every
  /proc and /sys file it reads stays open and is read again with `pread`
  into a kept buffer, parsed in place from bytes; a steady tick allocates
  nothing (the GUI test counts it with a counting allocator). With the
  window hidden only the series of the history are sampled.
- **One worker thread** does everything that can be slow or needs another
  program: file system sizes (`statvfs`, a stuck mount never blocks
  drawing), the sensors other than the CPU temperature, every 10 s while
  a panel shows them (ACPI zones evaluate AML, drive sensors send a command
  to the drive, coretemp interrupts a core), the battery (one `uevent` read, one ACPI evaluation, every 10 s), Wi-Fi details
  over nl80211, addresses, the install date, `tailscale status --json`
  every 60 s, `systemctl --failed` or the runit `supervise/stat` files
  every 60 s, `nvidia-smi` every 5 s and `smartctl` every 30 minutes, the
  last three only while their panel is visible. Programs run with a timeout
  and are killed after it. The main thread never waits for the worker.
- **Processes** are scanned every 2 s while the panel is visible: /proc is
  read with `getdents64` into a kept buffer and every process's `stat` file
  stays open; kernel threads are read on every fifth scan only.
- **Drawing.** NIRUSYS keeps no picture of the whole window. A redraw goes
  rectangle by rectangle: a changed panel is drawn straight into one 1 MiB
  MIT-SHM segment, several tiles share it, and one round trip per frame
  waits for the X server. Each tick redraws the header and the panels whose
  content changed. A graph keeps its rendered phosphor; a new sample
  shifts it one column and draws only the new column (the test checks that
  this is pixel for pixel the full drawing). Unmapped, on another workspace
  or fully covered, nothing is drawn.
- **The install date.** Asked once, on the worker: the birth time of `/`
  (`statx` with `STATX_BTIME`: ext4, XFS and btrfs record when the root
  directory, that is the file system, was made), the birth times of
  `/lost+found` (made by mkfs.ext*) and `/etc/machine-id` (written at
  install), `/var/log/installer` (the Debian installer's logs), the first
  line of `/var/log/pacman.log` (pacstrap, on Arch) and the oldest
  `install-date` in xbps's package database (Void). The earliest plausible
  one wins (after 1995, not in the future); `tune2fs` would need root, so it
  is not asked. Hover the date, or run `nirusys --text`, to see them all.
- **History.** 1440 slots of one f32 per series, slot `minute % 1440`, in a
  file of 68 KiB; each minute one slot and the header are written with
  `pwrite`, nothing else.

## Performance

Measured on yggdrasil (Intel i7-1165G7 in power saving mode, Ubuntu 24.04,
425 processes) in Xvfb, release build, 1 s interval, the window visible,
over 90 s:

| | Full window | Widget | Mini strip |
|---|---|---|---|
| CPU, all threads (of one core) | 0.43 % | 0.19 % | 0.14 % |
| RSS | 6.4 MiB | 5.9 MiB | 4.4 MiB |
| PSS (shared pages split) | 3.7 MiB | 3.1 MiB | 2.3 MiB |
| Private memory (RssAnon), plus the 1 MiB drawing tile | 1.5 MiB | 0.9 MiB | 0.7 MiB |
| First frame | 28 ms | 24 ms | 21 ms |

- **CPU.** The goal was under 0.3 % of one core. The widget and the strip
  reach it; the full window does not quite: 0.30 % with the processes
  panel collapsed. Most of the rest is the processes panel (reading the
  `stat` files of a few hundred processes every 2 s costs the kernel about
  3 ms) and waking a power-saving CPU once a second: off screen the same
  frame draws in about 0.45 ms (`nirusys --bench`), but woken from idle at
  a low clock it takes three or four times longer. With the fake /proc of
  the GUI test (12 processes) the full window uses 0.2 %. The worker
  thread adds about 0.04 %.
- **Memory.** The goal was under 5 MB RSS. The strip reaches it, the window
  does not: about 4 MB of the RSS are shared, clean pages of files (libc,
  libm, the program and the font) that the kernel counts in full for every
  process that maps them. What NIRUSYS really adds is the private part:
  about 1 MiB of shared memory for the drawing tile, 0.7 MiB of cached graph
  pictures in the full window (traded for CPU) and under 1 MiB of other
  heap.
- **No allocation in a steady tick:** sampling and drawing allocate nothing;
  the X protocol library allocates two small buffers per tile sent (about
  20 per second for the full window).
- **Binary:** 1.5 MB.

## Troubleshooting

- **No temperature:** the CPU's hwmon driver is not loaded (k10temp,
  zenpower, coretemp). `nirusys --text` shows what was found; the Sensors
  panel lists every chip.
- **No SMART health:** reading SMART needs root on most systems. NIRUSYS
  then shows the SMART line of the NIRUX weekly checkup, if there is one.
- **GPU "busy" on Intel is an estimate:** the kernel exposes the time the
  GPU spent in its RC6 sleep state, not a load counter; busy is the rest.
- **The widget is not on top of my windows:** that is the point: it sits on
  the desktop below them. Use the full window to look at something closely.
- **A broken configuration** shows its error in a red line at the bottom of
  the window; the defaults are used meanwhile.

## Uninstall

With NIRUX: `nirux extras uninstall nirusys` (add `--purge` to remove the
data too) runs the uninstaller of the pinned release.

```sh
./uninstall.sh            # keeps the settings and the history
./uninstall.sh --purge    # removes those too
```

## Building from source

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
tests/xvfb.sh target/release/nirusys          # end-to-end GUI test in Xvfb
NIRUSYS_SHOTS=docs/screenshots tests/xvfb.sh target/release/nirusys   # and the screenshots
```

The unit tests cover every parser with fixtures (/proc/stat, meminfo,
diskstats, net/dev, wireless, pressure, the hwmon layouts, power_supply
uevent, zram mm_stat, i915 and amdgpu sysfs, os-release, the first line of
pacman.log, the xbps plist date, runit supervise/stat, Tailscale's JSON,
nvidia-smi's CSV, nl80211 answers, mounts, pid stat), the install date
choice, the calendar, graph scales, the history file, the configuration,
alerts, the canvas, and that a scrolled cached graph equals a full drawing.
`tests/xvfb.sh` runs the program in a private Xvfb with `HOME` and every XDG
folder in a temporary directory and `NIRUSYS_ROOT` pointing at a fake /proc
and /sys written by `tests/fake-root.py` (with stand-ins for `tailscale`,
`systemctl` and `notify-send`), and checks the first frame, memory, CPU,
allocations, the worker's results, keys, hover, that nothing is drawn while
hidden, the history file, the live theme, an alert, widget and mini mode.
It needs Xvfb, xdotool, xwininfo and python3; xprop adds the widget
property checks and ffmpeg the screenshots.

## Status, disclaimer and how it's made

**Status: alpha.** It runs on my machines and passes its tests; it has not
been left on screen for weeks yet, and the look will still change.

NIRUX and every niru* project are made by me, Nicklas Rudolfsson
([@nirucon](https://github.com/nirucon)), for me. They are tailored to my own
needs, preferences and workflows, on my own machines. If they fit yours too,
that's a nice bonus.

- **Free and open source.** Anyone is free to use, study, change and share
  it under the [MIT License](LICENSE).
- **No guarantees.** There is no warranty of any kind. Use it at your own
  risk, read what you install and keep backups of anything that matters.
- **How it's made.** Some of these projects I built from scratch by hand. In
  more recent releases I have used Claude, Anthropic's AI, to do much of the
  heavy lifting under my direction: I decide what to build and how it should
  behave, and I test it on my own machines. It saves me a lot of time, and
  the result is quite OK.
- **Alpha, beta, dev, and maybe forever.** Most things here are alpha, beta
  or dev, and may stay that way. Maybe one day there will be a real stable
  release, but given how fast development moves, and how I am as a person,
  maybe never :)

| Label | Meaning |
|---|---|
| dev | Under active construction; may not build, install or work yet. |
| alpha | Works on my machines, but incomplete or rough; expect breaking changes. |
| beta | In daily use on my machines and mostly complete; rough edges remain. |

## License

MIT License, see [LICENSE](LICENSE). Copyright (c) 2026 Nicklas Rudolfsson.

The pixel font comes from NIRUSID, where it was drawn for NIRUX. The icon
is made for NIRUSYS.
