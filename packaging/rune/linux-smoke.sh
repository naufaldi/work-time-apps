#!/usr/bin/env bash
# Isolated smoke for the packaged Linux AppImage (or its extracted binary): real window,
# private D-Bus session, fresh profile on disk, one drink through the UI, tray Quit and
# relaunch persistence. No test-only clock or e2e feature is used.
set -euo pipefail
BIN=$(realpath "$1")
WORK=$(realpath -m "$2")
mkdir -p "$WORK"
unset XAUTHORITY || true
export DISPLAY=":${SMOKE_DISPLAY:-$((100 + $$ % 100))}"
export XDG_RUNTIME_DIR=$(mktemp -d "$WORK/runtime.XXXXXX")
chmod 700 "$XDG_RUNTIME_DIR"
pass=0
fail=0
PIDS=()
APP=""

wait_for() { for _ in $(seq 1 "${2:-50}"); do eval "$1" && return 0; sleep 0.2; done; return 1; }
check() { if eval "$2"; then echo "PASS $1"; pass=$((pass + 1)); else echo "FAIL $1"; fail=$((fail + 1)); fi; }

Xvfb "$DISPLAY" -screen 0 1280x800x24 >"$WORK/xvfb.log" 2>&1 &
XVFB=$!
cleanup() {
  for p in "$APP" "${PIDS[@]}" "$WM" "$XVFB"; do
    [[ "$p" =~ ^[0-9]+$ ]] && [ "$p" -gt 1 ] && kill "$p" 2>/dev/null || true
  done
}
trap cleanup EXIT
if ! wait_for 'xdotool getdisplaygeometry >/dev/null 2>&1' 100; then
  echo "FAIL Xvfb did not start"
  cat "$WORK/xvfb.log" || true
  exit 1
fi
openbox >"$WORK/openbox.log" 2>&1 &
WM=$!
if ! wait_for 'wmctrl -m >/dev/null 2>&1' 100; then
  echo "FAIL openbox did not start"
  cat "$WORK/openbox.log" || true
  exit 1
fi

CONF="$XDG_RUNTIME_DIR/bus.conf"
SOCK="$XDG_RUNTIME_DIR/bus.sock"
cat >"$CONF" <<EOF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path=$SOCK</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
EOF
BUS="unix:path=$SOCK"
dbus-daemon --config-file="$CONF" --fork --print-pid=1 >"$XDG_RUNTIME_DIR/bus.pid"
PIDS+=("$(cat "$XDG_RUNTIME_DIR/bus.pid")")

win() { wmctrl -l | awk -v t="$1" '{ $1=$1; id=$1; $1=$2=$3=""; sub(/^ +/,""); if ($0==t) print id }'; }
count() { win "Work Time" | wc -l; }
tray_conn() { for u in $(busctl --address="$BUS" list 2>/dev/null | awk '$1 ~ /^:/ {print $1}'); do
  busctl --address="$BUS" tree "$u" 2>/dev/null | grep -q /StatusNotifierItem && { echo "$u"; return; }
done; }
menu() { DBUS_SESSION_BUS_ADDRESS=$BUS gdbus call --session -d "$TRAY" -o /MenuBar -m com.canonical.dbusmenu.GetLayout -- 0 -1 '["label","enabled"]'; }
label_of() { menu | grep -o "($1, {[^}]*}" | grep -o "'label': <'[^']*'>" | sed "s/'label': <'//; s/'>//"; }
tray() { DBUS_SESSION_BUS_ADDRESS=$BUS gdbus call --session -d "$TRAY" -o /MenuBar -m com.canonical.dbusmenu.Event -- "$1" clicked '<int32 0>' 0 >/dev/null; sleep 1; }
at() { local w; w=$(win "Work Time" | head -1); xdotool mousemove --window "$w" "$1" "$2"; sleep 0.3; xdotool mousedown 1; sleep 0.1; xdotool mouseup 1; sleep 1.2; }
gone() { ! kill -0 "$APP" 2>/dev/null; }
sql() { sqlite3 "$DATA/profiles/local/work-time.db" "$1"; }
drink_count() { sql "SELECT count(*) FROM water WHERE kind = 'drank'"; }

DATA="$WORK/smoke-data"
rm -rf "$DATA"
launch() {
  mkdir -p "$DATA"
  DBUS_SESSION_BUS_ADDRESS=$BUS WORK_TIME_DATA_DIR="$DATA" "$BIN" >>"$DATA/app.log" 2>&1 & APP=$!
  wait_for '[ "$(count "Work Time")" = 1 ]' 100 || { echo "FAIL the window never opened"; tail -5 "$DATA/app.log" || true; exit 1; }
  wait_for '[ -n "$(tray_conn)" ]' 50 || { echo "FAIL no tray on the bus"; tail -5 "$DATA/app.log" || true; exit 1; }
  TRAY=$(tray_conn)
  sleep 1
}

launch
check "one main window opens on a fresh isolated profile" '[ "$(count "Work Time")" = 1 ] && [ -f "$DATA/profiles/local/work-time.db" ]'
check "the tray offers Start focus" '[ "$(label_of 1)" = "Start focus" ]'
at 901 28
wait_for '[ "$(drink_count)" = 1 ]' 25
check "the header drop logs one drink through the timer" '[ "$(drink_count)" = 1 ]'
tray 6
wait_for 'gone' 50
wait "$APP" 2>/dev/null || true
check "tray Quit ends the process" 'gone'
launch
sleep 2
check "relaunch keeps the logged drink" '[ "$(drink_count)" = 1 ] && [ "$(count "Work Time")" = 1 ]'
tray 6
wait_for 'gone' 50
wait "$APP" 2>/dev/null || true

echo "linux package smoke: $pass passed, $fail failed"
[ "$fail" = 0 ]
