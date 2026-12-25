#!/usr/bin/env bash
# GUI end-to-end run: start NexDesk on a private Xvfb display with a throwaway home directory
# (sample connections and logs, never your real config, vault or logs), play each scenario from
# tools/e2e/scenarios with nexdesk-e2e and keep the screenshots in target/e2e/<scenario>/.
# A local test RDP server (tools/rdp-test-server, 127.0.0.1 only, account test/test, throwaway
# certificate) is the "remote computer" for the session scenarios; it is saved as the
# connection "Test Server" and its input log is $E2E_SERVER_LOG.
#
#   scripts/e2e.sh                 all scenarios
#   scripts/e2e.sh logs quick      only these (file names without .scn)
#
# Needs: Xvfb and Mesa's software Vulkan (lavapipe, mesa-vulkan-drivers). Exit status 1 when a
# scenario fails; its last picture is saved as FAILED.png.
set -euo pipefail
cd "$(dirname "$0")/.."

command -v Xvfb >/dev/null || { echo "Xvfb is missing: sudo apt install xvfb" >&2; exit 2; }
LVP=$(ls /usr/share/vulkan/icd.d/lvp_icd*.json 2>/dev/null | head -1 || true)
[ -n "$LVP" ] || { echo "software Vulkan is missing: sudo apt install mesa-vulkan-drivers" >&2; exit 2; }

command -v openssl >/dev/null || { echo "openssl is missing" >&2; exit 2; }
cargo build -q -p nexdesk -p nexdesk-rdp -p nexdesk-e2e
cargo build -q --manifest-path tools/rdp-test-server/Cargo.toml --target-dir target
APP=target/debug/nexdesk
DRIVER=target/debug/nexdesk-e2e
OUT=target/e2e
mkdir -p "$OUT"

if [ $# -gt 0 ]; then
    SCENARIOS=("$@")
else
    SCENARIOS=()
    for f in tools/e2e/scenarios/*.scn; do SCENARIOS+=("$(basename "$f" .scn)"); done
fi

# free display number
DISP=90
while [ -e "/tmp/.X11-unix/X$DISP" ] || [ -e "/tmp/.X$DISP-lock" ]; do DISP=$((DISP + 1)); done

WORK=$(mktemp -d /tmp/nexdesk-e2e.XXXXXX)
XVFB_PID=""
APP_PID=""
SERVER_PID=""
NLA_PID=""
# The app runs in its own process group, so the session windows it starts are stopped too.
stop_app() {
    if [ -n "$APP_PID" ]; then
        kill -- "-$APP_PID" 2>/dev/null || kill "$APP_PID" 2>/dev/null || true
        wait "$APP_PID" 2>/dev/null || true
        APP_PID=""
    fi
}
cleanup() {
    stop_app
    [ -n "$SERVER_PID" ] && kill "$SERVER_PID" 2>/dev/null || true
    [ -n "$NLA_PID" ] && kill "$NLA_PID" 2>/dev/null || true
    [ -n "$XVFB_PID" ] && kill "$XVFB_PID" 2>/dev/null || true
    if [ -n "${E2E_KEEP:-}" ]; then
        cp "$WORK"/*.log target/e2e/ 2>/dev/null
        for h in "$WORK"/home-*; do for k in console connection; do cp "$h/.local/share/nexdesk/logs/$k.log" "target/e2e/$k-${h##*home-}.log" 2>/dev/null; done; done
    fi
    rm -rf "$WORK"
}
trap cleanup EXIT

Xvfb ":$DISP" -screen 0 1600x1000x24 -nolisten tcp >/dev/null 2>&1 &
XVFB_PID=$!
for _ in $(seq 50); do [ -e "/tmp/.X11-unix/X$DISP" ] && break; sleep 0.1; done

# test RDP server on a free local port
PORT=$((34000 + DISP))
while ss -ltn 2>/dev/null | grep -q ":$PORT "; do PORT=$((PORT + 1)); done
openssl req -x509 -newkey rsa:2048 -nodes -subj /CN=nexdesk-test -days 1 \
    -keyout "$WORK/key.pem" -out "$WORK/cert.pem" 2>/dev/null
export E2E_RDP_PORT=$PORT E2E_SERVER_LOG="$WORK/server.log" E2E_UPLOADS="$WORK/uploads"
# files the server offers on F9: a small one (also present in Downloads, so Pull asks what to do)
# and an 8 MB one served slowly enough to pause it
mkdir -p "$WORK/files"
printf 'hello from the test server\n' > "$WORK/files/report.txt"
head -c 8388608 /dev/urandom > "$WORK/files/big.bin"
target/debug/nexdesk-test-rdp --port "$PORT" --cert "$WORK/cert.pem" --key "$WORK/key.pem" \
    --files "$WORK/files" --slow-ms 150 --uploads "$E2E_UPLOADS" > "$E2E_SERVER_LOG" 2>&1 &
SERVER_PID=$!
# a second one that requires Network Level Authentication (sign-in before the session starts)
NLA_PORT=$((PORT + 1))
while ss -ltn 2>/dev/null | grep -q ":$NLA_PORT "; do NLA_PORT=$((NLA_PORT + 1)); done
export E2E_NLA_PORT=$NLA_PORT E2E_NLA_LOG="$WORK/server-nla.log"
target/debug/nexdesk-test-rdp --port "$NLA_PORT" --cert "$WORK/cert.pem" --key "$WORK/key.pem" \
    --nla > "$E2E_NLA_LOG" 2>&1 &
NLA_PID=$!

# ---- fixtures ---------------------------------------------------------------------------
make_home() {
    local h="$1"
    rm -rf "$h"
    mkdir -p "$h/.config/nexdesk/connections" "$h/.local/share/nexdesk/logs"
    # password store chosen (no first-start wizard), no vault yet
    printf 'theme=midnight\ngrid_view=false\npassword_store=vault\nquick_recent=admin@127.0.0.9,ops@127.0.0.8:3390\n' \
        > "$h/.config/nexdesk/settings"
    local i=2
    printf 'full address:s:127.0.0.1:%s\r\nusername:s:test\r\ndesktopwidth:i:1280\r\ndesktopheight:i:720\r\n' \
        "$PORT" > "$h/.config/nexdesk/connections/Test Server.rdp"
    for n in "SBL Desktop" "MBL Desktop" "Yaman Desktop"; do
        printf 'full address:s:127.0.0.%s\r\nusername:s:user%s\r\ndesktopwidth:i:1920\r\ndesktopheight:i:1080\r\n' \
            "$i" "$i" > "$h/.config/nexdesk/connections/$n.rdp"
        i=$((i + 1))
    done
    local now logs="$h/.local/share/nexdesk/logs"
    now=$(($(date +%s) * 1000))
    # 900 connection events (enough for several pages), with the usual step lines in between
    for i in $(seq 900 -1 1); do
        local t=$((now - i * 60000)) host=$((i % 3 + 2))
        case $((i % 6)) in
            0) printf '%s\tI\tStarted\tSBL Desktop\t127.0.0.%s\tuser%s\tengine pid %s\n' $t $host $host $i ;;
            1) printf '%s\tI\tStep\tSBL Desktop\t127.0.0.%s\tuser%s\tNegotiating with the computer\n' $t $host $host ;;
            2) printf '%s\tI\tConnected\tMBL Desktop\t127.0.0.%s\tuser%s\tTLS 1.3, NLA\n' $t $host $host ;;
            3) printf '%s\tE\tFailed\tYaman Desktop\t127.0.0.%s\tuser%s\tThe computer did not answer\n' $t $host $host ;;
            *) printf '%s\tI\tEnded\tMBL Desktop\t127.0.0.%s\tuser%s\tafter %s min\n' $t $host $host $((i % 50)) ;;
        esac
    done > "$logs/connection.log"
    for i in $(seq 120 -1 1); do
        local t=$((now - i * 300000))
        if [ $((i % 2)) = 0 ]; then
            printf '%s\tI\tLocal -> remote\t%s\t%s.%s MB\tOffered\t127.0.0.2\n' $t $((i % 4 + 1)) $((i % 90)) $((i % 9))
        else
            printf '%s\tI\tRemote -> local\t1\t%s.0 KB\tDownloaded\t127.0.0.3\n' $t $((i * 7))
        fi
    done > "$logs/file.log"
    {
        # oldest first, like the real log
        printf '%s\tI\tPassword vault created\t\t\n' $((now - 10800000))
        printf '%s\tW\tUnknown certificate trusted by user\t127.0.0.3\tSHA-256 pinned for next time\n' $((now - 2940000))
        printf '%s\tE\tRepeated NLA authentication failure\t127.0.0.2\t3 failed sign-ins in a row\n' $((now - 720000))
    } > "$logs/alarm.log"
    printf '%s\tI\tnet\tProbing 3 saved computers...\n%s\tW\tnet\t127.0.0.4 did not answer\n' \
        $((now - 5000)) $((now - 4000)) > "$logs/console.log"
    chmod 600 "$logs"/*.log
    # Downloads (where Pull saves), with a file of the same name as one the server offers
    mkdir -p "$h/Downloads"
    printf 'XDG_DOWNLOAD_DIR="$HOME/Downloads"\n' > "$h/.config/user-dirs.dirs"
    printf 'my local copy\n' > "$h/Downloads/report.txt"
    # files the clipboard scenario copies to the remote computer (one larger than a chunk,
    # one with a space in its name)
    mkdir -p "$h/Documents"
    printf 'notes from this computer\n' > "$h/Documents/notes.txt"
    head -c 2500000 /dev/urandom > "$h/Documents/photo 1.bin"
    # an image the clipboard scenario copies (50x20, plain blue)
    mkdir -p "$h/Pictures"
    python3 -c 'import struct,sys,zlib
w,h=50,20
raw=b"".join(b"\0"+bytes([30,60,220])*w for _ in range(h))
c=lambda t,d: struct.pack(">I",len(d))+t+d+struct.pack(">I",zlib.crc32(t+d))
sys.stdout.buffer.write(b"\x89PNG\r\n\x1a\n"+c(b"IHDR",struct.pack(">IIBBBBB",w,h,8,2,0,0,0))+c(b"IDAT",zlib.compress(raw))+c(b"IEND",b""))' \
        > "$h/Pictures/blue.png"
}

FAILED=0
for s in "${SCENARIOS[@]}"; do
    scn="tools/e2e/scenarios/$s.scn"
    [ -f "$scn" ] || { echo "no scenario $scn" >&2; FAILED=1; continue; }
    echo "== $s"
    home="$WORK/home-$s"
    make_home "$home"
    # the folder tree scenario gets an address book (a sidebar folder; the rest are "Other");
    # the others keep the sidebar without one, so their clicks stay where they were
    if [ "$s" = tree ]; then
        printf 'Office\tSBL Desktop\nOffice\tMBL Desktop\n' > "$home/.config/nexdesk/addressbooks"
    fi
    # the resume scenario starts as if NexDesk had been cut off with two sessions open
    # (engine pids that do not exist)
    if [ "$s" = resume ]; then
        printf '4000001\tSBL Desktop\n4000002\tMBL Desktop\n' > "$home/.local/share/nexdesk/open-sessions"
    fi
    # the multi-monitor scenario: "Use all my monitors" on the test server, and two pretend
    # screens side by side on the one Xvfb screen (debug builds only); no key capture, as the
    # full-screen keyboard grab takes the driver's fake keys under Xvfb
    screens=()
    if [ "$s" = multimon ]; then
        printf 'use multimon:i:1\r\n' >> "$home/.config/nexdesk/connections/Test Server.rdp"
        echo key_capture=false >> "$home/.config/nexdesk/settings"
        screens=("NEXDESK_TEST_MONITORS=0,0,800x1000,p;800,0,800x1000")
    fi
    export E2E_HOME="$home"
    rm -rf "${OUT:?}/$s"
    setsid env -u WAYLAND_DISPLAY -u DBUS_SESSION_BUS_ADDRESS \
        DISPLAY=":$DISP" HOME="$home" \
        XDG_CONFIG_HOME="$home/.config" XDG_DATA_HOME="$home/.local/share" \
        XDG_CACHE_HOME="$home/.cache" XDG_RUNTIME_DIR="$WORK" \
        VK_ICD_FILENAMES="$LVP" "${screens[@]}" \
        "$APP" > "$WORK/app-$s.log" 2>&1 &
    APP_PID=$!
    if DISPLAY=":$DISP" "$DRIVER" "$scn" "$OUT/$s"; then
        echo "   ok"
    else
        FAILED=1
        echo "   app output:"; tail -20 "$WORK/app-$s.log" | sed 's/^/     /'
    fi
    stop_app
done
echo "screenshots: $OUT/"
exit $FAILED
