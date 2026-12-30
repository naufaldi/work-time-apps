#!/usr/bin/env bash
# Linux real flow for the shell (NAU-423): real Rune windows under Xvfb + openbox, the tray over
# the session bus (StatusNotifierItem + com.canonical.dbusmenu), and real processes.
#
#   bash e2e/linux-real-flow.sh <harness binary> <work dir> <screens dir>
#
# The app's data goes in a fresh folder made inside <work dir>; nothing else there is touched.
#
# Needs: Xvfb, openbox, dbus-daemon, gdbus, wmctrl, xdotool, xprop, ImageMagick import.
# Takes about 2 minutes: the sleep check freezes the app for 65 s.
set -u
BIN=$(realpath "$1"); mkdir -p "$2" "$3"; SHOTS=$3
DATA=$(mktemp -d "$2/wt-e2e.XXXXXX")
export WORK_TIME_DATA_DIR=$DATA
pass=0; fail=0
check() { if eval "$2"; then echo "PASS $1"; pass=$((pass+1)); else echo "FAIL $1"; fail=$((fail+1)); fi; }

export DISPLAY=:${E2E_DISPLAY:-97}
export XDG_RUNTIME_DIR=$(mktemp -d); chmod 700 "$XDG_RUNTIME_DIR"
wait_for() { for _ in $(seq 1 ${2:-50}); do eval "$1" && return 0; sleep 0.2; done; return 1; }
stop() { for p in "$@"; do [[ "$p" =~ ^[0-9]+$ ]] && [ "$p" -gt 1 ] && kill "$p" 2>/dev/null; done; }
cleanup() { stop "${APP:-}" "${WM:-}" "$XVFB" "${BUS:-}"; }
Xvfb "$DISPLAY" -noreset -screen 0 1280x800x24 >/dev/null 2>&1 & XVFB=$!
trap cleanup EXIT
wait_for 'xdotool getdisplaygeometry >/dev/null 2>&1' 100 || { echo "FAIL Xvfb did not start"; exit 1; }
openbox >/dev/null 2>&1 & WM=$!
wait_for 'wmctrl -m >/dev/null 2>&1' 100 || { echo "FAIL openbox did not start"; exit 1; }
ADDR=$(dbus-daemon --session --fork --print-address=1 --print-pid=3 3>"$XDG_RUNTIME_DIR/bus.pid" | head -1)
export DBUS_SESSION_BUS_ADDRESS=$ADDR
BUS=$(cat "$XDG_RUNTIME_DIR/bus.pid" 2>/dev/null)
[ -n "$ADDR" ] || { echo "no session bus"; exit 1; }

win() { wmctrl -l | awk -v t="$1" '{ $1=$1; id=$1; $1=$2=$3=""; sub(/^ +/,""); if ($0==t) print id }'; }
count() { win "$1" | wc -l; }
tray_conn() { for u in $(busctl --user list 2>/dev/null | awk -v p="$APP" '$2==p && $1 ~ /^:/ {print $1}'); do
  busctl --user tree "$u" 2>/dev/null | grep -q /StatusNotifierItem && { echo "$u"; return; }; done; }
menu() { gdbus call --session -d "$TRAY" -o /MenuBar -m com.canonical.dbusmenu.GetLayout -- 0 -1 '["label","enabled"]'; }
label_of() { menu | grep -o "($1, {[^}]*}" | grep -o "'label': <'[^']*'>" | sed "s/'label': <'//; s/'>//"; }
click() { gdbus call --session -d "$TRAY" -o /MenuBar -m com.canonical.dbusmenu.Event -- "$1" clicked '<int32 0>' 0 >/dev/null; }
tooltip() { gdbus call --session -d "$TRAY" -o /StatusNotifierItem -m org.freedesktop.DBus.Properties.Get org.kde.StatusNotifierItem ToolTip | grep -o "'[^']*', '')" | sed "s/', '')//; s/^'//"; }
shot() { sleep 0.6; import -window "$(win "$1" | head -1)" "$SHOTS/$2.png"; }
start() { "$BIN" >>"$DATA/app.log" 2>&1 & APP=$!; wait_for '[ "$(count "Work Time")" = 1 ]' 100; wait_for '[ -n "$(tray_conn)" ]' 50; TRAY=$(tray_conn); }

# 1. Launch: one main window, the app's id on the session bus, the tray menu.
start
check "main window opens once" '[ "$(count "Work Time")" = 1 ]'
check "the app owns its id on the session bus" 'busctl --user list | grep -q "^dev.naufaldi.worktime "'
check "tray is exported" '[ -n "$TRAY" ]'
check "tray menu: Start focus, Finish now (partial), Show Work Time, Mini window, Quit" \
  '[ "$(label_of 1)|$(label_of 2)|$(label_of 4)|$(label_of 5)|$(label_of 6)" = "Start focus|Finish now (partial)|Show Work Time|Mini window|Quit" ]'
check "tray tooltip ready" '[ "$(tooltip)" = "Work Time · ready" ]'

# 2. Closing the main window hides it; a second launch exits and brings it back.
wmctrl -c "Work Time"; wait_for '[ "$(count "Work Time")" = 0 ]'
check "close hides the main window, the app keeps running" '[ "$(count "Work Time")" = 0 ] && kill -0 $APP'
SECOND=$( { timeout 10 "$BIN"; echo "exit=$?"; } 2>&1 )
check "a second launch exits at once" 'echo "$SECOND" | grep -q "exit=0" && echo "$SECOND" | grep -q "another copy"'
wait_for '[ "$(count "Work Time")" = 1 ]'
check "the second launch brought the one main window back" '[ "$(count "Work Time")" = 1 ] && [ "$(pgrep -fc "^$BIN")" = 1 ]'

# 3. The tray starts the timer.
click 1
wait_for '[ "$(label_of 1)" = "Pause" ]'
check "tray Start focus: Pause offered, Finish enabled" '[ "$(label_of 1)" = "Pause" ] && menu | grep -q "(2, {[^}]*'"'"'enabled'"'"': <true>"'
check "tray tooltip counts down" 'tooltip | grep -Eq "^Focus · 2[45]:[0-9]{2} left$"'

# 4. One mini window, however many times it is asked for.
click 5; click 5
wait_for '[ "$(count "Work Time · mini")" -ge 1 ]'; sleep 1; click 5; sleep 1
check "three opens make one mini window" '[ "$(count "Work Time · mini")" = 1 ]'
[ "${E2E_UNTIL:-}" = mini ] && { echo "real flow (until mini): $pass passed, $fail failed"; [ "$fail" = 0 ]; exit; }
MINI=$(win "Work Time · mini")
check "mini window is 320x188 and fixed" 'xprop -id $MINI WM_NORMAL_HINTS | grep -q "minimum size: 320 by 188" && xprop -id $MINI WM_NORMAL_HINTS | grep -q "maximum size: 320 by 188"'
shot "Work Time · mini" mini-focus
wmctrl -c "Work Time · mini"; wait_for '[ "$(count "Work Time · mini")" = 0 ]'
check "closing the mini window hides it" '[ "$(count "Work Time · mini")" = 0 ] && kill -0 $APP'
click 5; wait_for '[ "$(count "Work Time · mini")" = 1 ]'
check "reopening shows the same one mini window" '[ "$(count "Work Time · mini")" = 1 ] && [ "$(win "Work Time · mini")" = "$MINI" ]'

# 5. Keyboard: Tab to the button, Space pauses; the tray follows.
wmctrl -i -a "$MINI"; sleep 0.5
xdotool key --window "$MINI" Tab Tab space
wait_for '[ "$(label_of 1)" = "Resume" ]'
check "keyboard Tab, Tab, Space in the mini pauses the run (tray shows Resume)" '[ "$(label_of 1)" = "Resume" ]'
shot "Work Time · mini" mini-paused
xdotool key --window "$MINI" space; wait_for '[ "$(label_of 1)" = "Pause" ]'
check "Space again resumes" '[ "$(label_of 1)" = "Pause" ]'

# 6. Always on top: the switch, the window and the file agree, and it survives a relaunch.
xdotool key --window "$MINI" shift+Tab Return; sleep 0.3
wait_for 'xprop -id $MINI _NET_WM_STATE | grep -q _NET_WM_STATE_ABOVE'
check "On top by keyboard puts the mini above other windows" 'xprop -id $MINI _NET_WM_STATE | grep -q _NET_WM_STATE_ABOVE'
check "On top saved for this computer" '[ "$(cat "$DATA/mini-window.json")" = "{\"alwaysOnTop\":true}" ]'
shot "Work Time · mini" mini-on-top

# 7. Quit during a focus asks first, in the main window; Esc keeps focusing.
wmctrl -c "Work Time"; wait_for '[ "$(count "Work Time")" = 0 ]'
click 6; wait_for '[ "$(count "Work Time")" = 1 ]'
check "tray Quit during focus keeps the app and shows the main window" 'kill -0 $APP && [ "$(count "Work Time")" = 1 ]'
shot "Work Time" quit-prompt
xdotool key --window "$(win "Work Time")" Escape; sleep 0.5
check "Esc keeps focusing: still running, still in focus" 'kill -0 $APP && [ "$(label_of 1)" = "Pause" ]'

# 8. Sleep: freeze the process past the 1-minute gap threshold, then wake it.
kill -STOP $APP; sleep 65; kill -CONT $APP
wait_for '[ "$(label_of 1)" = "Keep or discard…" ]' 50
check "after the sleep the tray asks keep or discard" '[ "$(label_of 1)" = "Keep or discard…" ] && [ "$(tooltip)" = "Answer keep or discard in the app" ]'
shot "Work Time · mini" mini-away
check "the alert log holds the focus start once" '[ "$(grep -c "alert focus-start:" "$DATA/app.log")" = 1 ]'

# 9. Quit outside a focus quits at once; the tray goes with it.
click 6
wait_for '! kill -0 $APP 2>/dev/null' 50
check "Quit outside a focus ends the process" '! kill -0 $APP 2>/dev/null'
check "the tray left the bus" '[ -z "$(busctl --user list | grep "^dev.naufaldi.worktime ")" ]'

# 10. Relaunch: Always on top restored, the same run still waiting for its answer.
start
click 5; wait_for '[ "$(count "Work Time · mini")" = 1 ]'; sleep 0.5
check "relaunch: mini opens on top again" 'xprop -id "$(win "Work Time · mini")" _NET_WM_STATE | grep -q _NET_WM_STATE_ABOVE'
check "relaunch: the run still asks keep or discard" '[ "$(label_of 1)" = "Keep or discard…" ]'
kill $APP 2>/dev/null; wait $APP 2>/dev/null

echo "real flow: $pass passed, $fail failed"
[ "$fail" = 0 ]
