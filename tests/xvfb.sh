#!/bin/sh
# X11 end-to-end checks in a private Xvfb with HOME and every XDG directory
# in a temporary folder, and a fake /proc and /sys (NIRUSYS_ROOT, written
# by tests/fake-root.py), so the run is the same on every computer and no
# real host data shows: first frame, memory, CPU at the default interval,
# allocations per tick, the worker's slow sources (file systems, birth
# date, Tailscale, failed services, NIRUX and NIRUBAR files), keys, hover,
# no drawing while hidden, the 24-hour history file, the live theme, an
# alert through a stand-in notify-send, widget and mini mode, and quit.
#
#   tests/xvfb.sh PATH/TO/nirusys [DISPLAY_NUMBER]
#
# With NIRUSYS_SHOTS=DIR it also takes the README screenshots into DIR
# (ffmpeg's x11grab), after letting the graphs fill.
set -eu
BIN=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
HERE=$(cd "$(dirname "$0")/.." && pwd)
N=${2:-}
if [ -z "$N" ]; then
    N=$((70 + $$ % 20))
    while [ -e "/tmp/.X$N-lock" ]; do N=$((N + 1)); done
fi
D=:$N
SB=$(mktemp -d)
PIDS=""
cleanup() {
    if [ -n "${NIRUSYS_TEST_LOG:-}" ] && [ -f "$SB/err" ]; then cp "$SB/err" "$NIRUSYS_TEST_LOG"; fi
    for p in $PIDS; do kill "$p" 2>/dev/null || true; done
    rm -rf "$SB"
}
trap cleanup EXIT INT TERM
fail() { echo "FAIL: $*" >&2; grep -v 'trace|tick\|trace|fps' "$SB/err" 2>/dev/null | tail -15 >&2 || true; exit 1; }

export HOME="$SB/home" XDG_CONFIG_HOME="$SB/config" XDG_DATA_HOME="$SB/data" \
    XDG_CACHE_HOME="$SB/cache" XDG_STATE_HOME="$SB/state" XDG_RUNTIME_DIR="$SB/run"
mkdir -p "$HOME" "$XDG_CONFIG_HOME/nirusys" "$XDG_CONFIG_HOME/niruwm" "$XDG_DATA_HOME" \
    "$XDG_CACHE_HOME" "$XDG_STATE_HOME" "$XDG_RUNTIME_DIR" "$SB/bin"
chmod 700 "$XDG_RUNTIME_DIR"
unset DBUS_SESSION_BUS_ADDRESS WAYLAND_DISPLAY || true
export NIRUSYS_ROOT="$SB/root" XDG_CURRENT_DESKTOP=NIRUWM PATH="$SB/bin:$PATH"
python3 "$HERE/tests/fake-root.py" "$NIRUSYS_ROOT" "$HOME" "$SB/bin"
# Notifications go to a log.
printf '#!/bin/sh\nprintf "%%s|" "$@" >> "%s/notify.log"\necho >> "%s/notify.log"\n' "$SB" "$SB" > "$SB/bin/notify-send"
chmod +x "$SB/bin/notify-send"
echo 'theme = "niru-forest-vigil"' > "$XDG_CONFIG_HOME/niruwm/config.toml"

python3 "$HERE/tests/fake-root.py" "$NIRUSYS_ROOT" "$HOME" "$SB/bin" --loop 0.5 &
PIDS="$PIDS $!"
Xvfb "$D" -screen 0 1600x1000x24 -nolisten tcp >/dev/null 2>&1 &
PIDS="$PIDS $!"
export DISPLAY="$D"
sleep 1

wait_for() { # PATTERN [TENTHS]
    n=0
    while ! grep -q -- "$1" "$SB/err" 2>/dev/null; do
        n=$((n + 1)); [ $n -lt "${2:-80}" ] || fail "no '$1'"; sleep 0.1
    done
}
count() { grep -c -- "$1" "$SB/err" 2>/dev/null || true; }
k() { xdotool key --delay 40 "$@"; sleep 0.3; }
ticks() { awk '{print $14+$15}' "/proc/$1/stat"; }

"$BIN" --version | grep -q '^NIRUSYS [0-9]' || fail "--version"
"$BIN" --text > "$SB/text" || fail "--text"
grep -q '^host *mainframe' "$SB/text" || fail "--text host"
grep -q '^installed 2024-03-02' "$SB/text" || fail "--text birth date"
echo "text ok"

NIRUSYS_TIMING=1 NIRUSYS_TRACE=1 "$BIN" 2>"$SB/err" &
A=$!
PIDS="$PIDS $A"
wait_for 'first frame after' 50
ms=$(sed -n 's/.*first frame after \([0-9.]*\) ms.*/\1/p' "$SB/err" | head -1)
[ "${ms%.*}" -lt 1000 ] || fail "first frame took $ms ms"
# The worker's results: file systems, birth date, Tailscale peers (one
# belongs to someone else) and the failed unit of the stand-in systemctl.
wait_for 'trace|slow|.*|fs|3|birth|1709374500|' 100
wait_for 'trace|slow|.*|ts|5|failed|1' 100
W=$(xdotool search --pid "$A" | head -1)
[ -n "$W" ] || fail "no window"
xdotool windowmove "$W" 0 0; sleep 0.5
echo "first frame ${ms} ms, slow sources ok"

# Memory and CPU at the default 1 s interval with the window visible.
sleep 3
a=$(ticks $A); t0=$(date +%s%N); sleep 10; b=$(ticks $A); t1=$(date +%s%N)
rss=$(awk '/VmRSS/ {print $2}' "/proc/$A/status")
anon=$(awk '/RssAnon/ {print $2}' "/proc/$A/status")
file=$(awk '/RssFile/ {print $2}' "/proc/$A/status")
shm=$(awk '/RssShmem/ {print $2}' "/proc/$A/status")
hz=$(getconf CLK_TCK)
cpu=$(awk -v d=$((b - a)) -v hz="$hz" -v ns=$((t1 - t0)) 'BEGIN { printf "%.2f", d / hz / (ns / 1e9) * 100 }')
allocs=$(grep 'trace|fps' "$SB/err" | tail -8 | sed -n 's/.*|allocs|\([0-9]*\)$/\1/p' | sort -n | head -4 | tr '\n' ' ')
echo "visible, 1 s interval: cpu ${cpu} % of one core, rss ${rss} kB (anon ${anon}, file ${file}, shm ${shm}), allocations per second (lowest 4 of 8): ${allocs}"
[ "$rss" -lt 30000 ] || fail "memory $rss kB"
awk -v c="$cpu" 'BEGIN { exit !(c < 5.0) }' || fail "cpu $cpu %"

# Keys.
xdotool windowfocus --sync "$W"
k 1
wait_for 'trace|collapsed|1|true'
k 1
wait_for 'trace|collapsed|1|false'
k h
wait_for 'trace|day|true'
k h
wait_for 'trace|day|false'
grep -q 'day = false' "$XDG_STATE_HOME/nirusys/ui.toml" || fail "ui state not saved"
k question
wait_for 'trace|help|true'
k Escape
echo "keys ok"

# Hover over the CPU graph shows a tooltip.
xdotool mousemove --window "$W" 200 175; sleep 0.5
xdotool mousemove --window "$W" 220 178; sleep 0.5
wait_for 'trace|hover|Graph(Cpu'
xdotool mousemove 1590 990; sleep 0.3
echo "hover ok"

# Hidden: sampling goes on (history), drawing stops.
xdotool windowunmap "$W"
wait_for 'trace|visible|false'
sleep 1.5
before=$(count 'trace|tick|')
sleep 3
after=$(count 'trace|tick|')
[ $((after - before)) -ge 2 ] || fail "no sampling while hidden"
frames=$(grep 'trace|fps' "$SB/err" | tail -2 | sed -n 's/trace|fps|\([0-9]*\)|.*/\1/p' | tr '\n' ' ')
case "$frames" in *[1-9]*) fail "drew while hidden: $frames";; esac
grep -q 'trace|panels-visible|0x0' "$SB/err" || fail "worker not told the panels are hidden"
xdotool windowmap "$W"; sleep 0.5
wait_for 'trace|visible|true'
echo "hidden ok"

# Live theme.
echo 'theme = "niru-nord"' > "$XDG_CONFIG_HOME/niruwm/config.toml"
wait_for 'trace|theme|niru-nord|2e3440'
echo "theme ok"

# An alert: the archive disk fills up (97 % against the default 95 %).
sed -i 's#^/srv/archive .*#/srv/archive 2000398934016 1940386966016 60011968000#' "$NIRUSYS_ROOT/statvfs"
wait_for 'trace|alert|/srv/archive is 97 % full' 250
sleep 0.5
grep -q 'NIRUSYS|.*|critical|/srv/archive is 97 % full|' "$SB/notify.log" || fail "notify-send not called"
echo "alert ok"

# The history file: 24 h of minutes, written in place.
[ "$(stat -c %s "$XDG_STATE_HOME/nirusys/history.bin")" = 69152 ] || fail "history file size"
xdotool windowfocus --sync "$W"
k q
sleep 0.5
kill -0 "$A" 2>/dev/null && fail "q did not quit"
echo "history and quit ok"

# Widget mode: a desktop window that sits below the others.
NIRUSYS_TRACE=1 "$BIN" --widget 2>"$SB/err" &
B=$!
PIDS="$PIDS $B"
wait_for 'trace|visible|true' 50
wait_for 'trace|layout|300x' 50
WB=$(xdotool search --pid "$B" | head -1)
if command -v xprop >/dev/null; then
    xprop -id "$WB" _NET_WM_WINDOW_TYPE | grep -q DESKTOP || fail "widget window type"
    xprop -id "$WB" _NET_WM_STATE | grep -q STICKY || fail "widget not sticky"
    xprop -id "$WB" _NET_WM_STATE | grep -q BELOW || fail "widget not below"
fi
sleep 1
geo=$(xwininfo -id "$WB" | awk '/Width:/ {w=$2} /Height:/ {h=$2} /Absolute upper-left X:/ {x=$4} END {print x, w, h}')
set -- $geo
[ "$2" = 300 ] || fail "widget width $2"
[ $(($1 + $2)) -eq $((1600 - 16)) ] || fail "widget not in the top right corner: $geo"
rssw=$(awk '/VmRSS/ {print $2}' "/proc/$B/status")
echo "widget ok (${2}x${3}, rss ${rssw} kB)"
kill "$B"

NIRUSYS_TRACE=1 "$BIN" --mini 2>"$SB/err" &
C=$!
PIDS="$PIDS $C"
wait_for 'trace|visible|true' 50
sleep 1
WC=$(xdotool search --pid "$C" | head -1)
h=$(xwininfo -id "$WC" | awk '/Height:/ {print $2}')
[ "$h" = 26 ] || fail "mini height $h"
rssm=$(awk '/VmRSS/ {print $2}' "/proc/$C/status")
echo "mini ok (rss ${rssm} kB)"
kill "$C"

if [ -n "${NIRUSYS_SHOTS:-}" ]; then
    mkdir -p "$NIRUSYS_SHOTS"
    pkill -f "fake-root.py $NIRUSYS_ROOT" || true
    python3 "$HERE/tests/fake-root.py" "$NIRUSYS_ROOT" "$HOME" "$SB/bin" --loop 0.01 &
    PIDS="$PIDS $!"
    echo 'theme = "niru-forest-vigil"' > "$XDG_CONFIG_HOME/niruwm/config.toml"
    sed -i 's#^/srv/archive .*#/srv/archive 2000398934016 1827367000000 173031934016#' "$NIRUSYS_ROOT/statvfs"
    echo 'interval = 0.1' > "$XDG_CONFIG_HOME/nirusys/config.toml"
    rm -f "$XDG_STATE_HOME/nirusys/ui.toml"
    shot() { # WINDOW FILE
        eval "$(xwininfo -id "$1" | awk '/Absolute upper-left X:/ {print "X=" $4} /Absolute upper-left Y:/ {print "Y=" $4} /Width:/ {print "WW=" $2} /Height:/ {print "HH=" $2}')"
        ffmpeg -loglevel error -y -f x11grab -draw_mouse 0 -video_size "${WW}x${HH}" -i "$D+$X,$Y" -frames:v 1 "$2"
    }
    "$BIN" 2>/dev/null &
    S=$!; PIDS="$PIDS $S"
    sleep 1
    WS=$(xdotool search --pid "$S" | head -1)
    xdotool windowmove "$WS" 0 0
    sleep 70
    shot "$WS" "$NIRUSYS_SHOTS/main.png"
    kill "$S"
    "$BIN" --widget 2>/dev/null &
    S=$!; PIDS="$PIDS $S"
    "$BIN" --mini 2>/dev/null &
    S2=$!; PIDS="$PIDS $S2"
    sleep 45
    shot "$(xdotool search --pid "$S" | head -1)" "$NIRUSYS_SHOTS/widget.png"
    shot "$(xdotool search --pid "$S2" | head -1)" "$NIRUSYS_SHOTS/mini.png"
    echo "screenshots in $NIRUSYS_SHOTS"
fi
echo PASS
