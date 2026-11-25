#!/usr/bin/env python3
"""A fake /proc and /sys for NIRUSYS (NIRUSYS_ROOT): a made-up computer
called "mainframe" with 8 threads, an NVMe and a SATA disk, Ethernet,
Wi-Fi and Tailscale, an Intel GPU, sensors, a battery and a few processes.
Nothing comes from the real host.

  fake-root.py ROOT HOME BIN          make the tree, the fake programs and
                                      the files NIRUX and NIRUBAR would write
  fake-root.py ROOT HOME BIN --loop S rewrite the counters every S seconds
"""
import math, os, random, sys, time, calendar

root, home, bindir = sys.argv[1], sys.argv[2], sys.argv[3]
loop = float(sys.argv[5]) if len(sys.argv) > 5 and sys.argv[4] == "--loop" else None
NCPU = 8
BIRTH = calendar.timegm((2024, 3, 2, 10, 15, 0))


def w(rel, text, base=None):
    p = os.path.join(base or root, rel.lstrip("/"))
    os.makedirs(os.path.dirname(p), exist_ok=True)
    # In place (the program keeps its files open): write, then cut.
    mode = "r+" if os.path.exists(p) else "w"
    with open(p, mode) as f:
        f.write(text)
        f.truncate()


def link(target, rel):
    p = os.path.join(root, rel.lstrip("/"))
    os.makedirs(os.path.dirname(p), exist_ok=True)
    if not os.path.lexists(p):
        os.symlink(os.path.join(root, target.lstrip("/")), p)


def static():
    w("/proc/sys/kernel/hostname", "mainframe\n")
    w("/proc/sys/kernel/osrelease", "6.12.48+deb13-amd64\n")
    w("/etc/os-release", 'PRETTY_NAME="Debian GNU/Linux 13 (trixie)"\nNAME="Debian GNU/Linux"\n'
      'VERSION_ID="13"\nID=debian\n')
    w("/proc/cpuinfo", "".join(
        f"processor\t: {i}\nmodel name\t: 11th Gen Intel(R) Core(TM) i7-1165G7 @ 2.80GHz\n\n"
        for i in range(NCPU)))
    for i in range(NCPU):
        w(f"/sys/devices/system/cpu/cpu{i}/cpufreq/scaling_governor", "powersave\n")
    for d in ["nvme0n1", "sda", "zram0", "loop0"]:
        w(f"/sys/block/{d}/size", "1000\n")
    w("/sys/block/zram0/disksize", str(8 << 30) + "\n")
    w("/sys/block/zram0/comp_algorithm", "lzo lzo-rle lz4 [zstd]\n")
    w("/proc/self/mounts", "sysfs /sys sysfs rw 0 0\n"
      "/dev/nvme0n1p2 / ext4 rw,relatime 0 0\n"
      "/dev/nvme0n1p1 /boot/efi vfat rw 0 0\n"
      "/dev/sda1 /srv/archive ext4 rw 0 0\n"
      "tmpfs /tmp tmpfs rw 0 0\n")
    w("/statvfs", f"/ {476 << 30} {131 << 30} {321 << 30}\n/boot/efi {1 << 30} {64 << 20} {960 << 20}\n"
      f"/srv/archive {1863 << 30} {1702 << 30} {161 << 30}\n")
    w("/ipv4", "eth0 192.168.20.14/24\nwlan0 192.168.20.31/24\ntailscale0 100.64.0.1/32\n")
    w("/proc/net/if_inet6", "fd7a115c0000000000000000000000ab 05 80 00 80 tailscale0\n")
    w("/wifi", "wlan0 Mainframe-5G 5180 -52 8667 6000\n")
    for n, st in [("eth0", "up"), ("wlan0", "up"), ("tailscale0", "unknown"), ("docker0", "down")]:
        w(f"/sys/class/net/{n}/operstate", st + "\n")
    os.makedirs(os.path.join(root, "sys/class/net/wlan0/wireless"), exist_ok=True)
    w("/btime", f"{BIRTH}\n")
    os.makedirs(os.path.join(root, "var/log/installer"), exist_ok=True)
    os.utime(os.path.join(root, "var/log/installer"), (BIRTH + 3600, BIRTH + 3600))
    os.makedirs(os.path.join(root, "run/systemd/system"), exist_ok=True)
    w("/var/lib/nirux/checkup/latest", "NIRUX checkup: mainframe · 2026-11-23 07:00 · OK\n"
      "SMART            OK (2 drives)\n")
    w("/usr/share/hwdata/pci.ids", "8086  Intel Corporation\n\t9a49  TigerLake-LP GT2 [Iris Xe Graphics]\n")
    # hwmon chips.
    w("/sys/class/hwmon/hwmon0/name", "acpitz\n")
    w("/sys/class/hwmon/hwmon1/name", "coretemp\n")
    w("/sys/class/hwmon/hwmon1/temp1_label", "Package id 0\n")
    w("/sys/class/hwmon/hwmon1/temp1_crit", "100000\n")
    for c in range(4):
        w(f"/sys/class/hwmon/hwmon1/temp{c + 2}_label", f"Core {c}\n")
        w(f"/sys/class/hwmon/hwmon1/temp{c + 2}_crit", "100000\n")
    w("/sys/class/hwmon/hwmon2/name", "nvme\n")
    w("/sys/class/hwmon/hwmon2/temp1_label", "Composite\n")
    w("/sys/class/hwmon/hwmon2/temp1_crit", "84850\n")
    os.makedirs(os.path.join(root, "sys/devices/nvme0"), exist_ok=True)
    link("/sys/devices/nvme0", "/sys/class/hwmon/hwmon2/device")
    w("/sys/class/hwmon/hwmon3/name", "nct6775\n")
    w("/sys/class/hwmon/hwmon3/fan1_label", "CPU fan\n")
    w("/sys/class/hwmon/hwmon3/fan2_label", "case\n")
    w("/sys/class/hwmon/hwmon3/in0_label", "Vcore\n")
    w("/sys/class/hwmon/hwmon3/in1_label", "+12V\n")
    # Battery and mains.
    b = "/sys/class/power_supply/BAT0/"
    w(b + "type", "Battery\n")
    w("/sys/class/power_supply/AC/type", "Mains\n")
    w("/sys/class/power_supply/AC/online", "0\n")
    # The GPU.
    os.makedirs(os.path.join(root, "sys/bus/pci/drivers/i915"), exist_ok=True)
    link("/sys/bus/pci/drivers/i915", "/sys/class/drm/card0/device/driver")
    w("/sys/class/drm/card0/device/vendor", "0x8086\n")
    w("/sys/class/drm/card0/device/device", "0x9a49\n")
    w("/sys/class/drm/card0/gt_max_freq_mhz", "1300\n")
    # Fake programs and the files of NIRUX and NIRUBAR.
    ts = """{"BackendState": "Running",
 "Self": {"HostName": "mainframe", "OS": "linux", "UserID": 1, "TailscaleIPs": ["100.64.0.1"], "Online": true},
 "Peer": {
  "a": {"HostName": "workstation", "OS": "linux", "UserID": 1, "TailscaleIPs": ["100.64.0.2"], "Online": true},
  "b": {"HostName": "media-box", "OS": "linux", "UserID": 1, "TailscaleIPs": ["100.64.0.3"], "Online": true},
  "c": {"HostName": "laptop", "OS": "linux", "UserID": 1, "TailscaleIPs": ["100.64.0.4"], "Online": false},
  "d": {"HostName": "phone", "OS": "android", "UserID": 1, "TailscaleIPs": ["100.64.0.5"], "Online": true},
  "e": {"HostName": "build-server", "OS": "linux", "UserID": 1, "TailscaleIPs": ["100.64.0.6"], "Online": true},
  "f": {"HostName": "someone-else", "OS": "linux", "UserID": 9, "TailscaleIPs": ["100.64.0.9"], "Online": true}}}"""
    os.makedirs(bindir, exist_ok=True)
    w("tailscale", "#!/bin/sh\ncat <<'JSON'\n" + ts + "\nJSON\n", bindir)
    w("systemctl", "#!/bin/sh\necho 'backup-offsite.service loaded failed failed Offsite backup'\n", bindir)
    for f in ["tailscale", "systemctl"]:
        os.chmod(os.path.join(bindir, f), 0o755)
    w(".local/bin/nirux", "#!/usr/bin/env bash\n# NIRUX\nset -euo pipefail\n\nVERSION=0.12.371\n", home)
    os.makedirs(os.path.join(home, ".local/share/nirux/generations/0.12.371-a1"), exist_ok=True)
    cur = os.path.join(home, ".local/share/nirux/current")
    if not os.path.lexists(cur):
        os.symlink("generations/0.12.371-a1", cur)
    t = time.time() - 4 * 86400
    os.utime(cur, (t, t), follow_symlinks=False)
    cache = os.environ.get("XDG_CACHE_HOME", os.path.join(home, ".cache"))
    w("nirubar/updates", "7", cache)


PROCS = [(1, "systemd", 0.0, 3200), (412, "Xorg", 3.5, 21000), (733, "niruwm", 0.8, 4100),
         (901, "nirubar", 0.4, 2600), (1220, "firefox", 18.0, 210000), (1288, "Web Content", 9.0, 98000),
         (1390, "cargo", 35.0, 65000), (1404, "rustc", 62.0, 180000), (1555, "nplay", 1.2, 5400),
         (1601, "kitty", 0.6, 22000), (1702, "pipewire", 0.9, 3100), (2044, "tailscaled", 0.3, 11000)]


class State:
    def __init__(self):
        self.t = 0.0
        self.cpu = [[0] * 8 for _ in range(NCPU)]
        self.ctxt = 10_000_000
        self.intr = 5_000_000
        self.disk = {"nvme0n1": [0, 0, 0], "sda": [0, 0, 0], "loop0": [0, 0, 0]}
        self.net = {"lo": [0, 0], "eth0": [10 << 30, 2 << 30], "wlan0": [3 << 30, 1 << 30],
                    "tailscale0": [1 << 28, 1 << 27], "docker0": [0, 0], "veth12ab": [0, 0]}
        self.rc6 = 0
        self.ticks = {p[0]: 0.0 for p in PROCS}
        self.start = time.time()


def step(s, dt):
    s.t += dt
    # Faster than life, so short graphs show some shape.
    t = s.t * 3
    lines = []
    tot = [0] * 8
    for i in range(NCPU):
        busy = 0.30 + 0.25 * math.sin(t * 0.35 + i * 0.8) + 0.18 * math.sin(t * 1.7 + i) + random.uniform(-0.05, 0.05)
        if 6 < (t % 40) < 9:
            busy += 0.35
        busy = min(max(busy, 0.02), 0.98)
        j = 100 * dt * 10
        user, system, iow = busy * 0.72, busy * 0.22, 0.02 + 0.02 * math.sin(t)
        c = s.cpu[i]
        c[0] += int(j * user); c[2] += int(j * system); c[4] += int(j * max(iow, 0))
        c[3] += int(j * (1 - busy - max(iow, 0))); c[6] += int(j * 0.01)
        for k in range(8):
            tot[k] += c[k]
        lines.append(f"cpu{i} " + " ".join(map(str, c)) + " 0 0")
    s.ctxt += int(dt * (14000 + 6000 * math.sin(t)))
    s.intr += int(dt * (5200 + 1500 * math.sin(t * 0.7)))
    w("/proc/stat", "cpu  " + " ".join(map(str, tot)) + " 0 0\n" + "\n".join(lines) +
      f"\nintr {s.intr} 0 0\nctxt {s.ctxt}\nbtime 1764050000\nprocesses 99999\n"
      f"procs_running {2 + int(t) % 3}\nprocs_blocked 0\n")
    for i in range(NCPU):
        f = 1800 + 1300 * (0.5 + 0.5 * math.sin(t * 0.35 + i * 0.8))
        w(f"/sys/devices/system/cpu/cpu{i}/cpufreq/scaling_cur_freq", f"{int(f * 1000)}\n")
    total = 16_000_000
    used = 6_100_000 + int(900_000 * math.sin(t * 0.08)) + int(200_000 * math.sin(t * 0.9))
    w("/proc/meminfo", f"MemTotal:       {total} kB\nMemFree:        {total - used - 5_400_000} kB\n"
      f"MemAvailable:   {total - used} kB\nBuffers:          310000 kB\nCached:          5200000 kB\n"
      f"Shmem:            420000 kB\nSReclaimable:     310000 kB\nSwapTotal:       8388604 kB\n"
      f"SwapFree:        {8388604 - 1_200_000 - int(150_000 * math.sin(t * 0.05))} kB\nDirty:              980 kB\n")
    w("/sys/block/zram0/mm_stat", f"{1_610_000_000} {420_000_000} {470_000_000} 0 {520_000_000} 1200 0 30 0\n")
    for k, base in [("cpu", 1.2), ("memory", 0.3), ("io", 2.4)]:
        a = max(base + base * math.sin(t * 0.2), 0)
        w(f"/proc/pressure/{k}", f"some avg10={a:.2f} avg60={a * 0.7:.2f} avg300={a * 0.4:.2f} total=1\n"
          f"full avg10={a / 4:.2f} avg60=0.00 avg300=0.00 total=1\n")
    d = s.disk
    burst = 1 if (t % 23) < 4 else 0
    d["nvme0n1"][0] += int(dt * (3000 + 40000 * burst + 2000 * abs(math.sin(t * 0.6))))
    d["nvme0n1"][1] += int(dt * (1500 + 9000 * max(math.sin(t * 0.25), 0)))
    d["nvme0n1"][2] += int(dt * 1000 * (0.05 + 0.3 * burst))
    d["sda"][0] += int(dt * (200 if (t % 50) > 40 else 0) * 40)
    d["sda"][1] += int(dt * 300 * abs(math.sin(t * 0.1)))
    d["sda"][2] += int(dt * 1000 * 0.02)
    w("/proc/diskstats", "".join(
        f" 259 0 {n} 1000 0 {v[0]} 0 1000 0 {v[1]} 0 0 {v[2]} 0 0 0 0 0\n" for n, v in d.items()))
    n = s.net
    n["eth0"][0] += int(dt * (180_000 + 2_400_000 * max(math.sin(t * 0.3), 0) ** 3 + random.uniform(0, 40_000)))
    n["eth0"][1] += int(dt * (30_000 + 380_000 * max(math.sin(t * 0.3 + 2), 0) ** 4))
    n["wlan0"][0] += int(dt * (12_000 + 9_000 * abs(math.sin(t * 0.9))))
    n["wlan0"][1] += int(dt * (4_000 + 3_000 * abs(math.sin(t * 1.3))))
    n["tailscale0"][0] += int(dt * (2_000 + 60_000 * (1 if (t % 31) < 3 else 0)))
    n["tailscale0"][1] += int(dt * 1_500)
    w("/proc/net/dev", "Inter-|   Receive |  Transmit\n face |bytes packets|bytes packets\n" + "".join(
        f"{k:>7}: {v[0]} 100 0 0 0 0 0 0 {v[1]} 100 0 0 0 0 0 0\n" for k, v in n.items()))
    w("/proc/net/wireless", "Inter-| sta-|   Quality        |\n face | tus | link level noise |\n"
      f" wlan0: 0000   58.  {-52 - int(3 * math.sin(t * 0.4))}.  -256        0      0      0      0      0        0\n")
    pkg = 52 + 14 * (0.5 + 0.5 * math.sin(t * 0.35)) + random.uniform(-0.5, 0.5)
    w("/sys/class/hwmon/hwmon1/temp1_input", f"{int(pkg * 1000)}\n")
    for c in range(4):
        w(f"/sys/class/hwmon/hwmon1/temp{c + 2}_input", f"{int((pkg - 2 - c) * 1000)}\n")
    w("/sys/class/hwmon/hwmon0/temp1_input", "27800\n")
    w("/sys/class/hwmon/hwmon2/temp1_input", f"{int((39 + 4 * math.sin(t * 0.1)) * 1000)}\n")
    w("/sys/class/hwmon/hwmon3/fan1_input", f"{int(1450 + 500 * math.sin(t * 0.35))}\n")
    w("/sys/class/hwmon/hwmon3/fan2_input", "820\n")
    w("/sys/class/hwmon/hwmon3/in0_input", f"{int(900 + 80 * math.sin(t))}\n")
    w("/sys/class/hwmon/hwmon3/in1_input", "12096\n")
    b = "/sys/class/power_supply/BAT0/"
    pw = 7.8 + 3.5 * max(math.sin(t * 0.35), 0) + random.uniform(-0.3, 0.3)
    w(b + "uevent", "POWER_SUPPLY_NAME=BAT0\nPOWER_SUPPLY_TYPE=Battery\nPOWER_SUPPLY_STATUS=Discharging\n"
      "POWER_SUPPLY_PRESENT=1\nPOWER_SUPPLY_CYCLE_COUNT=214\nPOWER_SUPPLY_VOLTAGE_NOW=11980000\n"
      f"POWER_SUPPLY_POWER_NOW={int(pw * 1e6)}\nPOWER_SUPPLY_ENERGY_FULL_DESIGN=57000000\n"
      "POWER_SUPPLY_ENERGY_FULL=50120000\nPOWER_SUPPLY_ENERGY_NOW=36600000\nPOWER_SUPPLY_CAPACITY=73\n"
      "POWER_SUPPLY_MODEL_NAME=5B10W13930\n")
    busy = 0.25 + 0.2 * math.sin(t * 0.5) + (0.4 if (t % 29) < 5 else 0)
    s.rc6 += int(dt * 1000 * (1 - min(max(busy, 0.01), 0.99)))
    w("/sys/class/drm/card0/gt/gt0/rc6_residency_ms", f"{s.rc6}\n")
    w("/sys/class/drm/card0/gt_act_freq_mhz", f"{int(300 + 1000 * min(max(busy, 0), 1))}\n")
    w("/sys/class/drm/card0/gt_cur_freq_mhz", f"{int(350 + 950 * min(max(busy, 0), 1))}\n")
    up = 3 * 86400 + 4 * 3600 + 1000 + (time.time() - s.start)
    w("/proc/uptime", f"{up:.2f} {up * 6:.2f}\n")
    l1 = 1.4 + 0.8 * math.sin(t * 0.05)
    w("/proc/loadavg", f"{l1:.2f} {l1 * 0.9:.2f} {l1 * 0.8:.2f} {2 + int(t) % 3}/{412} 99999\n")
    for pid, name, cpu, rss in PROCS:
        s.ticks[pid] += dt * cpu * (0.7 + 0.6 * abs(math.sin(t * 0.3 + pid)))
        w(f"/proc/{pid}/stat", f"{pid} ({name}) S 1 {pid} {pid} 0 -1 0 0 0 0 0 {int(s.ticks[pid])} 0 0 0 20 0 1 0 100 "
          f"{rss * 4096} {rss} 18446744073709551615\n")


static()
st = State()
step(st, 1.0)
if loop:
    # Counters advance in small steps so that whatever moment NIRUSYS
    # samples, the rates come out smooth.
    last = time.time()
    while True:
        time.sleep(loop)
        now = time.time()
        step(st, now - last)
        last = now
