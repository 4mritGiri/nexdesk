#!/usr/bin/env bash
# Viewer performance against the local test RDP server on a private Xvfb (never your desktop):
# CPU use of nexdesk-rdp and pictures shown per second while the server's square moves
# FPS times a second.   scripts/perf.sh [release|debug] [FPS] [WIDTHxHEIGHT of the window]
set -euo pipefail
cd "$(dirname "$0")/.."
PROFILE=${1:-release}; FPS=${2:-60}; SECS=${SECS:-10}
flag=$([ "$PROFILE" = release ] && echo --release || true)
cargo build -q $flag -p nexdesk-rdp
cargo build -q $flag --manifest-path tools/rdp-test-server/Cargo.toml --target-dir target
BIN=target/$PROFILE
# VIEWER_BIN: compare another build of nexdesk-rdp (e.g. the last commit) against this server
VBIN=${VIEWER_BIN:-$BIN/nexdesk-rdp}
WORK=$(mktemp -d /tmp/nexdesk-perf.XXXXXX)
DISP=$((200 + RANDOM % 300)); while [ -e "/tmp/.X11-unix/X$DISP" ]; do DISP=$((DISP + 1)); done
PIDS=()
trap 'kill "${PIDS[@]}" 2>/dev/null; rm -rf "$WORK"' EXIT
Xvfb ":$DISP" -screen 0 1920x1080x24 -nolisten tcp >/dev/null 2>&1 & PIDS+=($!)
for _ in $(seq 50); do [ -e "/tmp/.X11-unix/X$DISP" ] && break; sleep 0.1; done
PORT=$((36000 + DISP))
openssl req -x509 -newkey rsa:2048 -nodes -subj /CN=perf -days 1 \
    -keyout "$WORK/k.pem" -out "$WORK/c.pem" 2>/dev/null
"$BIN/nexdesk-test-rdp" --port "$PORT" --cert "$WORK/c.pem" --key "$WORK/k.pem" --fps "$FPS" ${SCROLL:+--scroll} \
    > "$WORK/server.log" 2>&1 & PIDS+=($!)
sleep 0.5
env -u WAYLAND_DISPLAY DISPLAY=":$DISP" HOME="$WORK" XDG_CONFIG_HOME="$WORK/c" \
    XDG_DATA_HOME="$WORK/d" XDG_CACHE_HOME="$WORK/k" XDG_RUNTIME_DIR="$WORK" \
    NEXDESK_PERF=1 NEXDESK_LOG=info NEXDESK_PASSWORD=test "$VBIN" --host "127.0.0.1:$PORT" -u test --tls insecure \
    --new-window --width 1280 --height 720 --no-clipboard > "$WORK/viewer.log" 2>&1 & VIEWER=$!
PIDS+=($VIEWER)
for _ in $(seq 100); do grep -q '^connected' "$WORK/server.log" && break; sleep 0.2; done
sleep 3 # settle
ticks() { awk '{print $14 + $15}' "/proc/$VIEWER/stat"; }
t0=$(ticks); fsum=0; n=0
for _ in $(seq "$SECS"); do
    sleep 1
    f=$(awk -F= '$1=="fps"{print $2}' "$WORK"/nexdesk-live/*.stats 2>/dev/null | head -1)
    fsum=$((fsum + ${f:-0})); n=$((n + 1))
done
t1=$(ticks)
hz=$(getconf CLK_TCK)
cpu=$(awk -v a="$t0" -v b="$t1" -v hz="$hz" -v s="$SECS" 'BEGIN{printf "%.0f", (b-a)/hz/s*100}')
fps=$((fsum / n))
echo "$(basename "$(dirname "$VBIN")")${VIEWER_BIN:+ (other build)}${SCROLL:+, scrolling}, server $FPS updates/s: viewer CPU ${cpu}% of one core, shown ${fps:-?} fps"
grep -o "perf .*" "$WORK/viewer.log" | tail -3
