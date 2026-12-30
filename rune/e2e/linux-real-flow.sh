#!/usr/bin/env bash
# Linux real flow for the joined app (NAU-431): the real work-time binary in real windows under
# Xvfb + openbox, its tray on a private session bus, a real notification server (dunst) and the
# real profile on disk. Every run uses fresh data folders made inside <work dir>.
#
#   cargo build --locked --profile real-flow --features e2e-clock
#   bash e2e/linux-real-flow.sh target/real-flow/work-time <work dir> <screens dir>
#
# The real-flow profile is for local iterations; for a release-equivalence run, build with
# --release and pass target/release/work-time.
#
# The e2e-clock feature is test only: <data dir>/clock-offset-ms moves the app's clock. Never
# enable it in a build you ship.
#
# Needs: Xvfb, openbox, dbus-daemon, dbus-monitor, gdbus, busctl, dunst, wmctrl, xdotool,
# ImageMagick import, sqlite3, python3.
set -u
BIN=$(realpath "$1"); mkdir -p "$2" "$3"; WORK=$(realpath "$2"); SHOTS=$(realpath "$3")
pass=0; fail=0
check() { if eval "$2"; then echo "PASS $1"; pass=$((pass+1)); else echo "FAIL $1"; fail=$((fail+1)); fi; }
wait_for() { for _ in $(seq 1 "${2:-50}"); do eval "$1" && return 0; sleep 0.2; done; return 1; }
stop() { for p in "$@"; do [[ "$p" =~ ^[0-9]+$ ]] && [ "$p" -gt 1 ] && kill "$p" 2>/dev/null; done; return 0; }

export DISPLAY=:${E2E_DISPLAY:-95}
export XDG_RUNTIME_DIR=$(mktemp -d); chmod 700 "$XDG_RUNTIME_DIR"
Xvfb "$DISPLAY" -noreset -screen 0 1280x800x24 >/dev/null 2>&1 & XVFB=$!
PIDS=()
APP=""
DUNSTRC="$XDG_RUNTIME_DIR/dunstrc"
printf '[global]\n    origin = bottom-left\n    offset = (10, 10)\n' >"$DUNSTRC"
cleanup() { stop "$APP" "${PIDS[@]}" "${WM:-}" "$XVFB"; }
trap cleanup EXIT
wait_for 'xdotool getdisplaygeometry >/dev/null 2>&1' 100 || { echo "FAIL Xvfb did not start"; exit 1; }
openbox >/dev/null 2>&1 & WM=$!
wait_for 'wmctrl -m >/dev/null 2>&1' 100 || { echo "FAIL openbox did not start"; exit 1; }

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

win() { wmctrl -l | awk -v t="$1" '{ $1=$1; id=$1; $1=$2=$3=""; sub(/^ +/,""); if ($0==t) print id }'; }
count() { win "$1" | wc -l; }
tray_conn() { for u in $(busctl --address="$BUS" list 2>/dev/null | awk -v p="$APP" '$2==p && $1 ~ /^:/ {print $1}'); do
  busctl --address="$BUS" tree "$u" 2>/dev/null | grep -q /StatusNotifierItem && { echo "$u"; return; }; done; }
menu() { DBUS_SESSION_BUS_ADDRESS=$BUS gdbus call --session -d "$TRAY" -o /MenuBar -m com.canonical.dbusmenu.GetLayout -- 0 -1 '["label","enabled"]'; }
label_of() { menu | grep -o "($1, {[^}]*}" | grep -o "'label': <'[^']*'>" | sed "s/'label': <'//; s/'>//"; }
tray() { DBUS_SESSION_BUS_ADDRESS=$BUS gdbus call --session -d "$TRAY" -o /MenuBar -m com.canonical.dbusmenu.Event -- "$1" clicked '<int32 0>' 0 >/dev/null; sleep 1; }
shot() { sleep 0.8; import -window "$(win "Work Time" | head -1)" "$SHOTS/$1.png"; }
at() { local w; w=$(win "Work Time" | head -1); xdotool mousemove --window "$w" "$1" "$2"; sleep 0.3; xdotool mousedown 1; sleep 0.1; xdotool mouseup 1; sleep 1.2; }
key() { local w; w=$(win "Work Time" | head -1); xdotool windowactivate --sync "$w" >/dev/null 2>&1; xdotool key --window "$w" "$1"; sleep 1; }

launch() { # <bus> <data dir>
  BUS=$1; DATA=$2; mkdir -p "$DATA"
  DBUS_SESSION_BUS_ADDRESS=$BUS WORK_TIME_DATA_DIR=$DATA "$BIN" >>"$DATA/app.log" 2>&1 & APP=$!
  wait_for '[ "$(count "Work Time")" = 1 ]' 100 || { echo "FAIL the window never opened"; tail -3 "$DATA/app.log"; exit 1; }
  wait_for '[ -n "$(tray_conn)" ]' 50; TRAY=$(tray_conn)
  [ -n "$TRAY" ] || { echo "FAIL no tray on the bus"; exit 1; }
  sleep 1
}
gone() { ! kill -0 "$APP" 2>/dev/null; }
quit_app() {
  tray 6
  wait_for 'gone' 50 || { echo "FAIL tray Quit did not exit"; exit 1; }
  wait "$APP" 2>/dev/null
}

# The clock moves forward to <ms> in 30 s steps, each seen by the 1 Hz tick, as an awake
# computer's would (one jump past a minute reads as a sleep, which asks keep or discard).
NOW_OFFSET=0
offset() { while [ "$NOW_OFFSET" -lt "$1" ]; do
    NOW_OFFSET=$(( NOW_OFFSET + 30000 < $1 ? NOW_OFFSET + 30000 : $1 ))
    echo "$NOW_OFFSET" >"$DATA/clock-offset-ms"; sleep 1.1; done; sleep 1.5; }
jump() { NOW_OFFSET=$1; echo "$NOW_OFFSET" >"$DATA/clock-offset-ms"; }

# The summary of each Notify call seen on the bus, one per line.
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
notify_count() { notifies | grep -c "^$1|"; }
sound_of() { notifies | grep "^$1|" | head -1 | cut -d'|' -f2; }
sql() { sqlite3 "$DATA/profiles/local/work-time.db" "$1"; }
sessions() { sql "SELECT count(*) FROM sessions WHERE outcome = '$1'"; }
drinks() { sql "SELECT count(*) FROM water WHERE kind = 'drank'"; }
MIN=60000
# Points in the 1100x720 window (the bar is 56 high), from the headless layout.
WATER_LOG="901 28"; BELL="815 28"; QUIT_CONFIRM="713 419"
# The bell's panel: its on/off switch and Send a test.
SWITCH="790 168"; SEND_TEST="759 266"
# AI limits on an empty Today: its control, the panel's Codex switch, and the strip's buttons.
LIMITS_OPEN="904 243"; LIMITS_CODEX="902 384"; LIMITS_CHECK="809 296"; LIMITS_DETAILS="895 296"

# ---------------------------------------------------------------- 1. a normal day, then a relaunch
OK=$(bus ok ""); PIDS+=("$(cat "$XDG_RUNTIME_DIR/ok.pid")")
DBUS_SESSION_BUS_ADDRESS=$OK dunst -config "$DUNSTRC" >/dev/null 2>&1 & PIDS+=($!)
MON=$WORK/notify-ok.log
dbus-monitor --address "$OK" "interface='org.freedesktop.Notifications',member='Notify'" >"$MON" 2>&1 & PIDS+=($!)
sleep 1
D1=$(mktemp -d "$WORK/wt-day.XXXXXX")
launch "$OK" "$D1"
check "one main window opens on the real profile" '[ "$(count "Work Time")" = 1 ] && [ -f "$DATA/profiles/local/work-time.db" ]'
check "the tray offers Start focus" '[ "$(label_of 1)" = "Start focus" ]'
check "nothing is announced at a fresh launch" '[ "$(notifies | wc -l)" = 0 ]'
shot 01-today-fresh

tray 1
wait_for '[ "$(notify_count "Focus started")" = 1 ]' 25
check "tray Start focus runs the one timer (the tray offers Pause)" '[ "$(label_of 1)" = "Pause" ]'
check "focus start reaches the notification server once, with sound" '[ "$(notify_count "Focus started")" = 1 ] && [ "$(sound_of "Focus started")" = named ]'
check "the running focus is on disk" '[ "$(sessions running)" = 1 ]'
shot 02-focus-running

offset $((25 * MIN + 2000))
wait_for '[ "$(notify_count "Focus done")" = 1 ]' 25
check "focus done reaches the server once, with sound" '[ "$(notify_count "Focus done")" = 1 ] && [ "$(sound_of "Focus done")" = named ]'
check "the completed Pomodoro is saved" '[ "$(sessions completed)" = 1 ]'
shot 03-focus-done
offset $((NOW_OFFSET + 5 * MIN + 2000))
wait_for '[ "$(notify_count "Still outside the cycle")" = 1 ]' 25
check "the +5 follow-up arrives once and quiet" '[ "$(notify_count "Still outside the cycle")" = 1 ] && [ "$(sound_of "Still outside the cycle")" = suppress ]'
sleep 3
check "nothing repeats on later ticks" '[ "$(notifies | wc -l)" = 3 ]'

at $WATER_LOG
wait_for '[ "$(drinks)" = 1 ]' 25
check "the header drop logs one drink through the timer" '[ "$(drinks)" = 1 ]'
shot 04-water-logged

sleep 3
BEFORE=$(notifies | wc -l)
quit_app
launch "$OK" "$D1"
sleep 4
check "relaunch keeps the Pomodoro and the drink" '[ "$(sessions completed)" = 1 ] && [ "$(drinks)" = 1 ]'
check "relaunch announces nothing already announced" '[ "$(notifies | wc -l)" = "$BEFORE" ]'
shot 05-relaunch

# ------------------------------------- 2. a crash moments before 0:00; the end passes while closed
# Closed for under a minute, so it isn't an away gap: the focus ended while the app was gone and
# its alert is delivered at the next launch, once.
tray 1
wait_for '[ "$(notify_count "Focus started")" = 2 ]' 25
# Brings the app's clock to under 40 s before the deadline, then crashes it and reopens it
# 5 s past the deadline: closed for well under the one-minute gap threshold.
DEADLINE=$(( $(sql "SELECT json_extract(phase_json, '$.startedAt') FROM runtime") + 25 * MIN ))
left() { echo $(( DEADLINE - $(date +%s%3N) - NOW_OFFSET )); }
while [ "$(left)" -gt 40000 ]; do
  L=$(left); NOW_OFFSET=$(( NOW_OFFSET + (L - 35000 < 30000 ? L - 35000 : 30000) ))
  echo "$NOW_OFFSET" >"$DATA/clock-offset-ms"; sleep 1.1
done
sleep 1.2
check "the focus is still running just before 0:00" '[ "$(sessions running)" = 1 ] && [ "$(notify_count "Focus done")" = 1 ]'
kill -9 "$APP"; wait "$APP" 2>/dev/null
check "the running focus survived the crash on disk" '[ "$(sessions running)" = 1 ]'
jump $(( DEADLINE - $(date +%s%3N) + 5000 ))
launch "$OK" "$D1"
wait_for '[ "$(notify_count "Focus done")" = 2 ]' 25
sleep 3
check "the focus that ended while closed alerts once at launch" '[ "$(notify_count "Focus done")" = 2 ]'
check "and counts as the second Pomodoro" '[ "$(sessions completed)" = 2 ]'
shot 06-launch-alert
AFTER=$(notifies | wc -l)
quit_app
launch "$OK" "$D1"
sleep 4
check "a second relaunch never repeats the launch alert" '[ "$(notifies | wc -l)" = "$AFTER" ]'
quit_app

# ------------------------------------------- 2b. closed past the gap threshold: keep or discard
D2=$(mktemp -d "$WORK/wt-away.XXXXXX"); NOW_OFFSET=0
launch "$OK" "$D2"
tray 1
offset $((2 * MIN))
kill -9 "$APP"; wait "$APP" 2>/dev/null
jump $((NOW_OFFSET + 30 * MIN))
launch "$OK" "$D2"
check "a focus closed for 30 min asks keep or discard instead of finishing" '[ "$(label_of 1)" = "Keep or discard…" ]'
shot 06b-away-question
stop "$APP"; wait "$APP" 2>/dev/null

# ------------------------------------------- 2c. the bell: off records off, on again replays nothing
D4=$(mktemp -d "$WORK/wt-bell.XXXXXX"); NOW_OFFSET=0
launch "$OK" "$D4"
N0=$(notifies | wc -l)
at $BELL
at $SWITCH
wait_for 'grep -q "\"enabled\":false" "$DATA/notifications.json" 2>/dev/null' 25
check "the bell's switch turns alerts off, saved beside the profiles" 'grep -q "\"enabled\":false" "$DATA/notifications.json"'
shot 06c-bell-off
key Escape
tray 1
sleep 2
check "a focus start while off reaches nothing and is recorded off" '[ "$(notifies | wc -l)" = "$N0" ] && [ "$(sql "SELECT result FROM notifications")" = off ]'
at $BELL
at $SWITCH
sleep 3
check "turning alerts back on doesn't replay the focus start" '[ "$(notifies | wc -l)" = "$N0" ]'
at $SEND_TEST
wait_for '[ "$(notifies | wc -l)" = $((N0 + 1)) ]' 25
check "Send a test posts once through the same path" '[ "$(notifies | wc -l)" = $((N0 + 1)) ]'
shot 06d-bell-test
stop "$APP"; wait "$APP" 2>/dev/null

# ---------------------------------------------------------------- 3. quit during a focus asks first
D3=$(mktemp -d "$WORK/wt-quit.XXXXXX"); NOW_OFFSET=0
launch "$OK" "$D3"
tray 1
offset $((NOW_OFFSET + 3 * MIN))
tray 6
check "Quit during a focus keeps the app and asks" '! gone && [ "$(count "Work Time")" = 1 ]'
shot 07-quit-prompt
key Escape
check "Esc keeps focusing" '! gone && [ "$(label_of 1)" = "Pause" ]'
tray 6
at $QUIT_CONFIRM
wait_for 'gone' 50
check "Quit in the question ends the process" 'gone'
check "the focus so far is saved as partial" '[ "$(sessions partial)" = 1 ]'

# ---------------------------------------- 4. the bus refuses the notification server: failed, not sent
DENY=$(bus deny '<deny send_destination="org.freedesktop.Notifications"/>'); PIDS+=("$(cat "$XDG_RUNTIME_DIR/deny.pid")")
DBUS_SESSION_BUS_ADDRESS=$DENY dunst -config "$DUNSTRC" >/dev/null 2>&1 & PIDS+=($!)
MON=$WORK/notify-deny.log
dbus-monitor --address "$DENY" "interface='org.freedesktop.Notifications',member='Notify'" >"$MON" 2>&1 & PIDS+=($!)
sleep 1
NOW_OFFSET=0
launch "$DENY" "$(mktemp -d "$WORK/wt-deny.XXXXXX")"
tray 1
sleep 2
check "a refused focus start never reaches the server" '[ "$(notifies | wc -l)" = 0 ]'
check "it is recorded failed, and the timer still runs" '[ "$(sql "SELECT result FROM notifications")" = failed ] && [ "$(label_of 1)" = "Pause" ]'
at $BELL
shot 08-bell-denied
stop "$APP"; wait "$APP" 2>/dev/null

# ------------------------------- 4b. discovery works but the bus refuses Notify itself: failed
POST=$(bus post '<deny send_interface="org.freedesktop.Notifications" send_member="Notify"/>'); PIDS+=("$(cat "$XDG_RUNTIME_DIR/post.pid")")
DBUS_SESSION_BUS_ADDRESS=$POST dunst -config "$DUNSTRC" >/dev/null 2>&1 & PIDS+=($!)
MON=$WORK/notify-post.log; : >"$MON"
sleep 1
launch "$POST" "$(mktemp -d "$WORK/wt-post.XXXXXX")"
tray 1
sleep 3
check "a Notify the bus refuses is recorded failed, not sent" '[ "$(sql "SELECT result FROM notifications")" = failed ]'
stop "$APP"; wait "$APP" 2>/dev/null

# ----------------------------------------------- 4c. no notification server at all: failed
NONE=$(bus none ""); PIDS+=("$(cat "$XDG_RUNTIME_DIR/none.pid")")
MON=$WORK/notify-none.log; : >"$MON"
launch "$NONE" "$(mktemp -d "$WORK/wt-none.XXXXXX")"
tray 1
sleep 3
check "with no server the focus start is recorded failed and the timer runs" '[ "$(sql "SELECT result FROM notifications")" = failed ] && [ "$(label_of 1)" = "Pause" ]'
at $BELL
shot 09-bell-unavailable
stop "$APP"; wait "$APP" 2>/dev/null

# ------------------------------------------- 5. AI limits: off, on, exhausted, off again
# Stand-in codex and agy on the app's PATH, run as real processes; no real account.
FAKE="$WORK/tools"; mkdir -p "$FAKE"
cat >"$FAKE/codex" <<'EOF'
#!/bin/sh
[ "$1" = app-server ] || exit 9
here=$(dirname "$0"); echo run >>"$here/codex-runs"
read -r hello; echo '{"id":0,"result":{}}'
read -r ready; read -r ask
used=$(cat "$here/codex-used"); reset=$(( $(date +%s) + 7200 ))
echo "{\"id\":1,\"result\":{\"rateLimits\":{\"primary\":{\"usedPercent\":$used,\"windowDurationMins\":300,\"resetsAt\":$reset},\"secondary\":{\"usedPercent\":18,\"windowDurationMins\":10080,\"resetsAt\":$((reset + 300000))}}}}"
read -r end; exit 0
EOF
cat >"$FAKE/agy" <<'EOF'
#!/bin/sh
[ "$1" = --version ] && { echo 1.6.2; exit 0; }
echo "$*" >>"$(dirname "$0")/agy-runs"
echo '{"command":{"data":{"groups":[{"name":"Gemini Models","buckets":[{"window":"5h","remaining_fraction":0.86},{"window":"weekly","remaining_fraction":0.4}]},{"name":"Claude and GPT models","buckets":[{"window":"5h","disabled":true},{"window":"weekly","remaining_fraction":1}]}]}}}'
EOF
chmod +x "$FAKE/codex" "$FAKE/agy"; echo 62 >"$FAKE/codex-used"
runs() { cat "$FAKE/$1-runs" 2>/dev/null | wc -l; }
D5=$(mktemp -d "$WORK/wt-limits.XXXXXX"); NOW_OFFSET=0
PATH="$FAKE:$PATH" launch "$OK" "$D5"
check "no tool runs before it is switched on" '[ "$(runs codex)$(runs agy)" = 00 ] && [ ! -e "$DATA/ai-limits.json" ]'
shot 10-limits-off
at $LIMITS_OPEN
shot 11-limits-panel-off
at $LIMITS_CODEX
wait_for '[ "$(runs codex)" = 1 ]' 25
check "switching Codex on asks it once and leaves agy alone" '[ "$(runs codex)" = 1 ] && [ "$(runs agy)" = 0 ]'
shot 12-limits-codex-on
key Escape
shot 13-limits-strip
echo 100 >"$FAKE/codex-used"
at $LIMITS_CHECK
wait_for '[ "$(runs codex)" = 2 ]' 25
shot 14-limits-exhausted
echo '{"codex":true,"claude":true,"agy":true}' >"$DATA/ai-limits.json"
stop "$APP"; wait "$APP" 2>/dev/null
PATH="$FAKE:$PATH" launch "$OK" "$D5"
check "a launch never runs agy" '[ "$(runs agy)" = 0 ]'
at $LIMITS_CHECK
wait_for '[ "$(runs agy)" = 1 ]' 25
check "Check now runs agy usage --json" '[ "$(cat "$FAKE/agy-runs")" = "usage --json" ]'
echo "{\"session_id\":\"secret-session\",\"rate_limits\":{\"five_hour\":{\"used_percentage\":23.5,\"resets_at\":$(( $(date +%s) + 3600 ))}}}" |
  WORK_TIME_DATA_DIR=$DATA "$BIN" --claude-statusline >"$WORK/statusline.txt"
check "Claude's status line command prints the limit and keeps only the numbers" 'grep -q "5-hour 24% used" "$WORK/statusline.txt" && grep -q 23.5 "$DATA/claude-limits.json" && ! grep -rqs secret-session "$DATA"'
sleep 7
shot 15-limits-all
at $LIMITS_DETAILS
shot 16-limits-panel-all
key Escape
xdotool windowsize --sync "$(win "Work Time" | head -1)" 720 520
shot 16b-limits-smallest-window
check "no session is recorded and the app log says nothing about limits" '[ "$(sql "SELECT count(*) FROM sessions")" = 0 ] && ! grep -qiE "usedPercent|remaining_fraction|agy" "$DATA/app.log"'
offset $((31 * MIN))
shot 17-limits-stale
check "an idle window drops a limit once its reading is old" '! cmp -s "$SHOTS/16b-limits-smallest-window.png" "$SHOTS/17-limits-stale.png"'
stop "$APP"; wait "$APP" 2>/dev/null

echo "real flow: $pass passed, $fail failed"
[ "$fail" = 0 ]
