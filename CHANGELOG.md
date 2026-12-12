# Changelog

# NIRUSYS 0.3.0 (2026-12-12)

Nirufont via NIRUKIT 0.11.0; old fonts remain the fallback. The text is
drawn in Nirufont Mono (NIRUKIT's font pattern: Nirufont Mono,
JetBrainsMono Nerd Font, JetBrains Mono, DejaVu Sans Mono) when Nirufont
is installed; without it the app looks as before. A `font_path` the user
set still wins.

# NIRUSYS 0.2.0 (2026-12-07)

- The NIRUX key standard (NIRUKIT 0.6.0 `keys`): the keys are read from
  one key table and the help screen is drawn from the same table, so the
  two cannot drift apart. New: `Ctrl+W` quits, as in every NIRUX app.
  Every key works as before, also with Shift, Ctrl or Alt held as it did
  (`Q` quits, `Ctrl+G` toggles the glow).
- The help lists `PgUp`, `PgDn`, `Home` and `End` one by one, and is as
  wide as its lines (the mouse line no longer runs past the frame).
- Golden images: main window, widget and mini strip in three themes match
  within the clock and uptime digits; the help (three themes) changed as
  intended.

# NIRUSYS 0.1.3

- Built on NIRUKIT 0.5.0 (was 0.1.0), the shared toolkit of the NIRUX GUI apps.
- Releases also publish the program, its desktop entry and icon as separate assets
  with `SHA256SUMS` over every asset and a `nirux-app` descriptor, so
  NIRUX can stage the app into a program generation and update it with
  zstd deltas. The prebuilt bundle and its `.sha256` are still published
  for older NIRUX installers; `tools/bundle.sh` builds and checks both and
  packs the bundle with normalised file modes.

# NIRUSYS 0.1.2

- The window toolkit (canvas, text, pixel font, theme, window and event
  loop) now comes from NIRUKIT 0.1.0, the crate shared by the NIRUX GUI
  apps, instead of a copy of its own. A fix there reaches every app at
  once. The window looks the same pixel for pixel (checked with golden
  images in three themes).
- One X connection at the start instead of two (the screen size and the
  window share it).

# NIRUSYS 0.1.1

Prebuilt.

- Every release now carries a prebuilt x86_64 Linux bundle,
  `nirusys-VERSION-x86_64-linux.tar.gz` with its `.sha256`. It is built on
  Debian 12 and needs glibc 2.36 or newer (Debian 12 and 13, Arch, Void
  glibc). NIRUX installs it in seconds instead of building with cargo.
- `./install.sh --prebuilt DIR` installs an unpacked bundle after checking
  every file against its MANIFEST, with the same files and steps as before.
  Plain `./install.sh` still builds from source.
- `tools/bundle.sh` makes the bundle; the release workflow runs it for
  every tag.

# NIRUSYS 0.1.0

The first release: a retro system monitor for NIRUX, as an extra.

- Full window with nine panels (CPU, memory, disks, network, GPU, sensors,
  battery, processes, system) under a header with host name, distribution,
  kernel, NIRUX version, window manager, uptime, load, clock, ISO week and
  the date the operating system was installed.
- A retro console look in the live NIRUX theme colours: framed panels with
  numbered pixel-font headings, phosphor graphs with a glow, scanlines, a
  scrolling grid, a per-graph scale and a peak marker, a blinking cursor,
  a heartbeat trace and a CRT rule under the header.
- CPU: per-core bars, frequencies and sparklines, total and iowait graph,
  user, system, iowait, irq and steal, context switches and interrupts per
  second, governor, temperature.
- Memory: used, cache, buffers and available, swap, zram with its
  compression ratio, pressure stall information, a graph.
- Disks: usage of every real file system, read and write graphs per disk,
  busy time, drive temperatures, SMART health when smartctl works without
  root, or the line of the NIRUX weekly checkup.
- Network: receive and send graphs per interface, addresses, Wi-Fi SSID,
  band, signal and bit rates (nl80211), Tailscale state and your own
  computers.
- GPU: Intel (i915 and xe, busy estimated from RC6), AMD (amdgpu) and
  NVIDIA (nvidia-smi, every 5 s while shown).
- Sensors (every hwmon chip with labels), battery (draw, time left, health,
  cycles), the busiest processes by CPU and by memory, and the system
  panel (pending updates from NIRUBAR, failed systemd or runit services,
  the last NIRUX update, install and boot dates).
- The install date from the birth time of `/` and other witnesses
  (lost+found, machine-id, the Debian installer logs, pacman.log, the xbps
  database), the earliest plausible one, with its source on hover.
- Widget mode (`--widget`): a narrow column on the desktop, below other
  windows, on every workspace. Mini mode (`--mini`): one strip.
- 24 hours of history at one-minute resolution in a 68 KiB file, shown
  with `h`.
- Alerts as desktop notifications when a threshold is crossed, with
  hysteresis and a cooldown (on by default: a file system at 95 % and the
  CPU at 95 °C).
- Frugal: one main thread on a timer and one worker for everything slow,
  files kept open and read with pread, no allocation while sampling or
  drawing, only changed panels redrawn, scrolling graphs that draw one new
  column, nothing drawn while hidden.
- Tests: unit tests for every parser and the history, scales, birth date,
  configuration, alerts and the graph cache, and `tests/xvfb.sh` end to
  end in a private Xvfb with a fake /proc and /sys.
