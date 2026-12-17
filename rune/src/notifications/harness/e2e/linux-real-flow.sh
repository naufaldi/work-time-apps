#!/usr/bin/env bash
# Linux real flow for notifications (NAU-429): the real Rune window, the shell's timer over a
# real profile, rune-notify on a private session bus, and a real notification server (dunst).
#
#   bash e2e/linux-real-flow.sh <notifications-demo binary> <work dir> <screens dir>
#
# Three buses, each private to this run: one where dunst answers, one whose policy refuses
# org.freedesktop.Notifications (a genuine AccessDenied), and one with no server at all.
# Every Notify call is read off the bus with dbus-monitor. The app's data goes in fresh folders
# made inside <work dir>; the clock is moved with the demo's test-only clock-offset file.
#
# Needs: Xvfb, openbox, dbus-daemon, dbus-monitor, dunst, xdotool, ImageMagick import, python3.
set -u
BIN=$(realpath "$1"); mkdir -p "$2" "$3"; WORK=$(realpath "$2"); SHOTS=$(realpath "$3")
pass=0; fail=0
check() { if eval "$2"; then echo "PASS $1"; pass=$((pass+1)); else echo "FAIL $1"; fail=$((fail+1)); fi; }
wait_for() { for _ in $(seq 1 "${2:-50}"); do eval "$1" && return 0; sleep 0.2; done; return 1; }
stop() { for p in "$@"; do [[ "$p" =~ ^[0-9]+$ ]] && [ "$p" -gt 1 ] && kill "$p" 2>/dev/null; done; return 0; }

export DISPLAY=:${E2E_DISPLAY:-96}
export XDG_RUNTIME_DIR=$(mktemp -d); chmod 700 "$XDG_RUNTIME_DIR"
Xvfb "$DISPLAY" -screen 0 1280x800x24 >/dev/null 2>&1 & XVFB=$!
sleep 1
openbox >/dev/null 2>&1 & WM=$!
PIDS=()
# dunst shows its bubbles bottom-left so they never sit over the bell, which is top-right.
DUNSTRC="$XDG_RUNTIME_DIR/dunstrc"
printf '[global]\n    origin = bottom-left\n    offset = (10, 10)\n' >"$DUNSTRC"
cleanup() { stop "${PIDS[@]}" "$WM" "$XVFB"; }
trap cleanup EXIT

# bus <name> <extra policy>: a private session bus with no service activation.
bus() {
  local conf="$XDG_RUNTIME_DIR/$1.conf" sock="$XDG_RUNTIME_DIR/$1.sock"
  cat >"$conf" <<EOF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path=$sock</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
    $2
  </policy>
</busconfig>
EOF
  dbus-daemon --config-file="$conf" --fork --print-pid=1 >"$XDG_RUNTIME_DIR/$1.pid"
  echo "unix:path=$sock"
}
bus_pid() { cat "$XDG_RUNTIME_DIR/$1.pid"; }

APP=""
launch() { # <bus address> <data dir>
  NOW_OFFSET=0; DATA=$2; mkdir -p "$DATA"; : >"$DATA/app.log"
  DBUS_SESSION_BUS_ADDRESS=$1 WORK_TIME_DATA_DIR=$DATA "$BIN" --real >>"$DATA/app.log" 2>&1 & APP=$!
  PIDS+=("$APP")
  wait_for 'W=$(xdotool search --name "^Work Time$" 2>/dev/null | head -1); [ -n "$W" ]' 100
  wait_for 'grep -q "notifications-demo: status" "$DATA/app.log"' 50
  xdotool windowactivate --sync "$W" >/dev/null 2>&1; sleep 0.5
}
quit_app() { stop "$APP"; wait "$APP" 2>/dev/null; APP=""; }
status_now() { grep "notifications-demo: status" "$DATA/app.log" | tail -1 | sed 's/.*status //'; }
key() { xdotool windowactivate --sync "$W" >/dev/null 2>&1; xdotool key --window "$W" "$1"; sleep 1.5; }
at() { xdotool mousemove --window "$W" "$1" "$2"; sleep 0.4; xdotool mousedown 1; sleep 0.1; xdotool mouseup 1; sleep 1.2; }
# Moves the clock forward to <ms> in 40 s steps, each seen by a 1 Hz tick, as an awake computer
# would (a single jump past a minute reads as a sleep, which asks keep/discard instead).
NOW_OFFSET=0
offset() { while [ "$NOW_OFFSET" -lt "$1" ]; do
    NOW_OFFSET=$(( NOW_OFFSET + 40000 < $1 ? NOW_OFFSET + 40000 : $1 ))
    echo "$NOW_OFFSET" >"$DATA/clock-offset-ms"; sleep 1.1; done; sleep 1.5; }
shot() { sleep 0.6; import -window root "$SHOTS/$1.png"; }
# Notify calls seen on the bus, one line each: "<summary>|<sound hint>".
notifies() {
  python3 - "$MON" <<'PY'
import re, sys
out, cur = [], None
for line in open(sys.argv[1], errors="replace"):
    if "member=Notify" in line:
        cur = {"strings": [], "sound": "none"}
        out.append(cur)
        continue
    if cur is None:
        continue
    m = re.match(r'\s+string "(.*)"$', line)
    if m:
        cur["strings"].append(m.group(1))
    if '"suppress-sound"' in line:
        cur["sound"] = "suppress"
    if '"sound-name"' in line:
        cur["sound"] = "named"
for n in out:
    s = n["strings"]
    print(f"{s[2] if len(s) > 2 else '?'}|{n['sound']}")
PY
}
count_of() { notifies | grep -c "^$1|" ; }
results() { python3 -c "
import sqlite3,sys
c=sqlite3.connect(sys.argv[1])
print(' '.join(r for (r,) in c.execute('SELECT result FROM notifications ORDER BY attempted_at, rowid')))" \
  "$DATA/profiles/local/work-time.db"; }
MIN=60000
# Where the bell and the panel's controls sit in the 1120x760 window (logical points).
BELL="1085 28"; SWITCH="1064 169"; FIRST_ACTION="1028 267"

# 1. A notification server answers: real delivery.
OK=$(bus ok ""); PIDS+=("$(bus_pid ok)")
DBUS_SESSION_BUS_ADDRESS=$OK dunst -config "$DUNSTRC" >/dev/null 2>&1 & DUNST_OK=$!; PIDS+=($!)
MON=$WORK/notify-ok.log
dbus-monitor --address "$OK" "interface='org.freedesktop.Notifications',member='Notify'" >"$MON" 2>&1 & PIDS+=($!)
sleep 1
launch "$OK" "$(mktemp -d "$WORK/wt-ok.XXXXXX")"
check "status: the running server is reported as allowing" '[ "$(status_now)" = "This system allows Work Time'"'"'s notifications." ]'

key f
wait_for '[ "$(count_of "Focus started")" = 1 ]' 25
check "focus start reaches the server once, with sound" '[ "$(notifies | grep "^Focus started|")" = "Focus started|named" ]'
offset $((25 * MIN + 2000))
wait_for '[ "$(count_of "Focus done")" = 1 ]' 25
shot real-focus-done-popup
check "focus done reaches the server once, with sound" '[ "$(notifies | grep "^Focus done|")" = "Focus done|named" ]'
offset $((30 * MIN + 4000))
wait_for '[ "$(count_of "Still outside the cycle")" = 1 ]' 25
check "the +5 follow-up arrives once and quiet (suppress-sound)" '[ "$(notifies | grep "^Still outside the cycle|")" = "Still outside the cycle|suppress" ]'
sleep 4
check "nothing repeats on later ticks" '[ "$(notifies | wc -l)" = 3 ]'

at $BELL; shot real-panel-allowed
at $FIRST_ACTION
wait_for '[ "$(count_of "Notifications are on")" = 1 ]' 25
shot real-test-sent
check "Send a test posts through the same path" '[ "$(count_of "Notifications are on")" = 1 ]'

at $SWITCH
wait_for '[ "$(status_now)" = "Off. The tray badge, the dial and the cards in the app still show each moment." ]' 25
check "the switch turns alerts off" '[ "$(status_now)" = "Off. The tray badge, the dial and the cards in the app still show each moment." ]'
check "off is saved beside the profiles" 'grep -q "\"enabled\":false" "$DATA/notifications.json"'
shot real-panel-off
key b
check "break start while off reaches nothing" '[ "$(notifies | wc -l)" = 4 ]'
at $SWITCH
wait_for '[ "$(status_now)" = "This system allows Work Time'"'"'s notifications." ]' 25
sleep 4
check "turning back on doesn't replay the break start" '[ "$(notifies | wc -l)" = 4 ] && [ "$(count_of "Break started")" = 0 ]'
offset $((36 * MIN + 6000))
wait_for '[ "$(count_of "Break over")" = 1 ]' 25
check "the next new alert (break over) is sent once" '[ "$(count_of "Break over")" = 1 ] && [ "$(notifies | wc -l)" = 5 ]'
check "the profile records sent, sent, sent, off, sent" '[ "$(results)" = "sent sent sent off sent" ]'
quit_app; stop "$DUNST_OK"

# 2. The bus refuses Work Time's calls to the notification server: genuinely denied.
DENY=$(bus deny '<deny send_destination="org.freedesktop.Notifications"/>'); PIDS+=("$(bus_pid deny)")
DBUS_SESSION_BUS_ADDRESS=$DENY dunst -config "$DUNSTRC" >/dev/null 2>&1 & PIDS+=($!)
MON=$WORK/notify-deny.log
dbus-monitor --address "$DENY" "interface='org.freedesktop.Notifications',member='Notify'" >"$MON" 2>&1 & PIDS+=($!)
sleep 1
launch "$DENY" "$(mktemp -d "$WORK/wt-deny.XXXXXX")"
check "status: a refused bus reads as blocked" '[ "$(status_now)" = "This system'"'"'s notification service refused Work Time. The tray badge, the dial and the cards in the app still show each moment." ]'
at $BELL; shot real-panel-denied
key Escape
key f
sleep 2
check "a refused focus start never reaches the server" '[ "$(notifies | wc -l)" = 0 ]'
check "it is recorded failed, not sent" '[ "$(results)" = "failed" ]'
quit_app

# 2b. Discovery works but the bus refuses the Notify call itself: the post is queued by Rune,
# refused by the bus, and must still be recorded failed (verifier regression, NAU-429).
POST=$(bus post '<deny send_interface="org.freedesktop.Notifications" send_member="Notify"/>'); PIDS+=("$(bus_pid post)")
DBUS_SESSION_BUS_ADDRESS=$POST dunst -config "$DUNSTRC" >/dev/null 2>&1 & DUNST_POST=$!; PIDS+=($!)
MON=$WORK/notify-post.log; : >"$MON"
sleep 1
launch "$POST" "$(mktemp -d "$WORK/wt-post.XXXXXX")"
check "status: discovery answers, so it first reads as allowed" '[ "$(status_now)" = "This system allows Work Time'"'"'s notifications." ]'
key f
sleep 2
check "a Notify the bus refuses is recorded failed, not sent" '[ "$(results)" = "failed" ]'
wait_for '[ "$(status_now)" = "This system'"'"'s notification service refused Work Time. The tray badge, the dial and the cards in the app still show each moment." ]' 25
check "after the refusal the status reads blocked" '[ "$(status_now)" = "This system'"'"'s notification service refused Work Time. The tray badge, the dial and the cards in the app still show each moment." ]'
at $BELL; shot real-panel-post-refused
quit_app; stop "$DUNST_POST"

# 3. No notification server on the bus: unavailable, never shown as allowed.
NONE=$(bus none ""); PIDS+=("$(bus_pid none)")
MON=$WORK/notify-none.log; : >"$MON"
launch "$NONE" "$(mktemp -d "$WORK/wt-none.XXXXXX")"
check "status: no server reads as unavailable" '[ "$(status_now)" = "No notification service is running on this system, so desktop alerts can'"'"'t show." ]'
at $BELL; shot real-panel-unavailable
key Escape
key f
sleep 2
check "with no server the focus start is recorded failed" '[ "$(results)" = "failed" ]'
quit_app

echo "real flow: $pass passed, $fail failed"
[ "$fail" = 0 ]
