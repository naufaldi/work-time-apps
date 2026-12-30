#!/usr/bin/env bash
# Isolated native smoke for the packaged macOS DMG: mounts it, copies the app out, opens it through
# LaunchServices on a fresh profile, quits and relaunches it, then upgrades a profile written by the
# previous public app. Never touches /Applications or the real app data folder.
# Usage: macos-smoke.sh <dmg> <previous dmg> <work dir> <evidence dir> <previous schema> <new schema>
set -euo pipefail
DMG=$(realpath "$1")
PREVIOUS=$(realpath "$2")
HERE=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$3" "$4"
WORK=$(realpath "$3")
OUT=$(realpath "$4")
OLD_SCHEMA=$5
NEW_SCHEMA=$6
PID=""
MOUNT=""
pass=0

cleanup() {
  [ -z "$PID" ] || kill "$PID" 2>/dev/null || true
  [ -z "$MOUNT" ] || hdiutil detach "$MOUNT" -force >/dev/null 2>&1 || true
}
trap cleanup EXIT
die() { echo "FAIL $1"; screencapture -x "$OUT/macos-failure.png" || true; exit 1; }
ok() { echo "PASS $1"; pass=$((pass + 1)); }
wait_for() { for _ in $(seq 1 150); do eval "$1" && return 0; sleep 0.2; done; return 1; }

swiftc -O -o "$WORK/macos-app" "$HERE/macos-app.swift"

# Copies the app out of a DMG, as dragging it to Applications does.
install() {
  MOUNT="$WORK/mount"
  mkdir -p "$MOUNT" "$2"
  hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$MOUNT" "$1" >/dev/null
  ditto "$MOUNT/Work Time.app" "$2/Work Time.app"
  hdiutil detach "$MOUNT" >/dev/null
  MOUNT=""
  codesign --verify --deep --strict "$2/Work Time.app"
}
app_pid() { pgrep -f "^$1/Contents/MacOS/work-time" || true; }
windows() { "$WORK/macos-app" windows "$PID"; }
running() { kill -0 "$PID" 2>/dev/null; }
launch() {
  [ -z "$(app_pid "$1")" ] || die "$3 was already running"
  open -n --env "WORK_TIME_DATA_DIR=$2" "$1"
  wait_for '[ -n "$(app_pid "'"$1"'")" ]' || die "$3 did not start"
  PID=$(app_pid "$1")
  [[ "$PID" =~ ^[0-9]+$ ]] || die "$3 started more than once: $PID"
  wait_for '[ -n "$(windows)" ]' || die "$3 opened no window"
  sleep 3
  running || die "$3 stopped after opening"
  local window
  window=$(windows | head -1)
  [ -n "$window" ] || die "$3 closed its window"
  echo "$3 window: $window"
  capture "$3" "$4"
}
capture() {
  local window
  window=$(windows | head -1)
  [ -n "$window" ] || die "$1 has no window to capture"
  screencapture -x -o -l"${window%% *}" "$OUT/$2" || die "$1 window could not be captured"
  [ -s "$OUT/$2" ] || die "$1 window capture is empty"
}
# The window buttons leave the header's controls clear, and both work with the pointer.
header() {
  local failed=""
  "$WORK/macos-app" header "$PID" "$1" "$2" || failed=yes
  capture "the $1 wide window" "macos-header-$1.png"
  [ -z "$failed" ] || HEADER_FAILED=yes
}
quit() {
  "$WORK/macos-app" quit "$PID"
  wait_for '! running' || die "$1 did not quit when asked"
  PID=""
}
sql() { sqlite3 "$1/profiles/local/work-time.db" "$2"; }
version() { sql "$1" "PRAGMA user_version"; }
schema() { sql "$1" "SELECT type, name, sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name"; }
records() {
  echo "[meta]"
  sql "$1" "SELECT key, value FROM meta WHERE key IN ('device_id', 'created_at') ORDER BY key"
  for table in tasks sessions segments gaps breaks water sync_dirty; do
    echo "[$table]"
    sql "$1" "SELECT * FROM $table ORDER BY 1, 2, 3"
  done
}

NEW="$WORK/new/Work Time.app"
OLD="$WORK/previous/Work Time.app"
install "$DMG" "$WORK/new"
install "$PREVIOUS" "$WORK/previous"
ok "both DMGs mount and the copied apps keep a valid signature"

FRESH="$WORK/fresh-data"
mkdir -p "$FRESH"
launch "$NEW" "$FRESH" "the new app" macos-fresh.png
[ "$(sql "$FRESH" "PRAGMA integrity_check")" = ok ] || die "the fresh profile is damaged"
[ "$(version "$FRESH")" = "$NEW_SCHEMA" ] || die "a fresh profile is not at schema $NEW_SCHEMA"
ok "the copied app opens a window on a fresh profile"
quit "the new app"
ok "the app quits when asked"

DATA="$WORK/upgrade-data"
mkdir -p "$DATA"
launch "$OLD" "$DATA" "the previous app" macos-previous.png
quit "the previous app"
[ "$(version "$DATA")" = "$OLD_SCHEMA" ] || die "the previous profile is not at schema $OLD_SCHEMA"
now=$(($(date +%s) * 1000))
sql "$DATA" "
INSERT INTO tasks (id, title, estimate, created_at, done_at) VALUES
  ('smoke-done', 'Gather references', 2, $now - 7200000, $now - 3600000),
  ('smoke-open', 'Sketch a cover', 1, $now - 7200000, NULL);
INSERT INTO sessions (id, device_id, category, started_at, ended_at, outcome, credited_at, credit_day) VALUES
  ('smoke-full', 'smoke', 'Deep work', $now - 7000000, $now - 5500000, 'completed', $now - 5500000, date('now', 'localtime')),
  ('smoke-part', 'smoke', 'General', $now - 3000000, $now - 1920000, 'partial', NULL, NULL);
INSERT INTO segments (session_id, task_id, start, end) VALUES
  ('smoke-full', 'smoke-done', $now - 7000000, $now - 5500000),
  ('smoke-part', 'smoke-open', $now - 3000000, $now - 1920000);
INSERT INTO gaps (id, session_id, start, end, extra_min) VALUES
  ('smoke-gap', 'smoke-full', $now - 5500000, $now - 5200000, 3);
INSERT INTO breaks (id, device_id, after_session_id, started_at, deadline, ended_at) VALUES
  ('smoke-break', 'smoke', 'smoke-full', $now - 5200000, $now - 4900000, $now - 4900000);
INSERT INTO water (id, at, kind, ml) VALUES ('smoke-water', $now - 4000000, 'drank', 250);
"
records "$DATA" >"$WORK/before.txt"
grep -q smoke-water "$WORK/before.txt" || die "the previous profile was not filled"
[ "$(grep -cE '^(device_id|created_at)\|.' "$WORK/before.txt")" = 2 ] || die "the previous profile has no identity"

launch "$NEW" "$DATA" "the upgraded app" macos-upgraded.png
quit "the upgraded app"
records "$DATA" >"$WORK/after.txt"
diff "$WORK/before.txt" "$WORK/after.txt" || die "the upgrade changed saved records"
[ "$(sql "$DATA" "PRAGMA integrity_check")" = ok ] || die "the upgraded profile is damaged"
links=$(sql "$DATA" "PRAGMA foreign_key_check") || die "the profile links could not be checked"
[ -z "$links" ] || die "the upgraded profile has broken links"
[ "$(version "$DATA")" = "$NEW_SCHEMA" ] || die "the profile was not upgraded to schema $NEW_SCHEMA"
[ "$(schema "$DATA")" = "$(schema "$FRESH")" ] || die "the upgraded profile differs from a new one"
ok "a profile from the previous app keeps every record and its identity (schema $OLD_SCHEMA to $NEW_SCHEMA)"

launch "$NEW" "$DATA" "the reopened app" macos-reopened.png
HEADER_FAILED=""
header 1024 640
header 720 520
[ -z "$HEADER_FAILED" ] || die "the header and the window buttons get in each other's way"
ok "Today, History and the window buttons work at 1024 and the minimum width"
quit "the reopened app"
records "$DATA" | diff "$WORK/before.txt" - || die "reopening changed saved records"
ok "the upgraded profile reopens unchanged"

echo "gatekeeper (recorded, not required): $(spctl --status 2>&1 || true)"
spctl --assess --type execute --verbose=2 "$NEW" 2>&1 | sed "s#$WORK/##" || true
echo "macos package smoke: $pass passed"
