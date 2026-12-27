#!/usr/bin/env bash
# The smoke run of the Agent on macOS. Builds the debug Agent and starts it
# with a temporary HOME whose lane.json says local, so it never calls the Lab
# and never opens the Keychain. It starts as a login start does (no window),
# puts its item in the menu bar for a few seconds, takes one second start that
# must hand over and exit, writes one JSON result and exits
# (apps/agent/src/smoke.rs). This prints the result and exits nonzero when
# there is none, "ok" is not true, or a check after the run fails.
#
# While the Agent runs, this asks macOS about 4 times a second which app is in
# front (lsappinfo). A run in which the Agent was in front fails. It also asks
# what kind of app the Agent is: a menu bar app with no Dock icon is a
# "UIElement".
#
# --restart is a run of its own: the Agent calls the real restart of the lane
# switch once, with the lane unchanged, and the new process writes the result
# (with "restarted": true). No second start by hand. The lane file must be the
# same file with the same bytes afterwards, and both processes gone. The menu
# bar item shows twice.
#
# --bundle <path to .app> makes no build: it starts the program of the helper
# app inside that bundle (scripts/build-mac.sh --debug makes one), and the
# result must name the bundle and its Terminal.
#
# An Agent that is already running takes the launch over: quit it first.
set -euo pipefail

app=""
restart=""
case "$#:${1-}" in
  0:) ;;
  1:--restart) restart=1 ;;
  2:--bundle)
    # Before the cd below, so a relative path is read from here.
    app="$(cd "$2" && pwd -P)" || exit 2
    ;;
  *)
    echo "smoke: the only arguments are --restart, or --bundle <path to .app>." >&2
    exit 2
    ;;
esac

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
export PATH="$HOME/.cargo/bin:$PATH"

if [ -n "$app" ]; then
  bin="$app/Contents/Helpers/626 Labs Agent.app/Contents/MacOS/agent"
  # A release build has no smoke run: it would be a real Agent.
  if [ ! -x "$bin" ] || ! LC_ALL=C grep -qaF LABS_AGENT_SMOKE_OUT "$bin"; then
    echo "smoke: that bundle has no smoke run. Make one with scripts/build-mac.sh --debug." >&2
    exit 2
  fi
else
  cargo build -p agent
  target="${CARGO_TARGET_DIR:-target}"
  case "$target" in
    /*) ;;
    *) target="$root/$target" ;;
  esac
  bin="$target/debug/agent"
fi

# The removal below spells out the fixed start of the folder's name, so it can
# reach no other folder, whatever the variable holds.
work="$(mktemp -d /tmp/626-agent-smoke.XXXXXX)"
tag="${work#/tmp/626-agent-smoke.}"

# What the run must leave as it found it: the real Agent home and the real
# login item. A Mac with an installed Agent has both, so the run compares
# them with their state at this point. "absent" is a state too.
state_of() {
  if [ -e "$1" ] || [ -L "$1" ]; then
    find "$1" -exec stat -f '%m %z %p %N' {} + 2>/dev/null | LC_ALL=C sort | shasum | cut -d' ' -f1
  else
    echo absent
  fi
}
real_home="$HOME/.626labs"
real_item="$HOME/Library/LaunchAgents/dev.626labs.agent.plist"
home_before="$(state_of "$real_home")"
item_before="$(state_of "$real_item")"
pid=""
second=""
finish() {
  if [ -n "$pid" ]; then
    kill -9 "$pid" 2>/dev/null || true
  fi
  if [ -n "$second" ]; then
    kill -9 "$second" 2>/dev/null || true
  fi
  # The process that a restart started, if it is still there and is the Agent.
  local new
  new="$(cat "$work/out/smoke.json.second" 2>/dev/null || true)"
  if [[ "$new" =~ ^[0-9]+$ ]] && [ "$(ps -o comm= -p "$new" 2>/dev/null || true)" = "$bin" ]; then
    kill -9 "$new" 2>/dev/null || true
  fi
  rm -rf "/tmp/626-agent-smoke.${tag:?}"
}
trap finish EXIT
trap 'exit 130' INT TERM

home="$work/home"
mkdir "$home" "$work/out"
out="$work/out/smoke.json"

# The lane, before the launch. Without it the Agent must not be started.
lane_text='{"version":1,"lane":"local"}'
(umask 077 && mkdir -p "$home/.626labs/agent" &&
  printf '%s' "$lane_text" >"$home/.626labs/agent/lane.json")
chmod 700 "$home/.626labs" "$home/.626labs/agent"
if [ "$(cat "$home/.626labs/agent/lane.json")" != "$lane_text" ]; then
  echo "smoke: the lane file was not written. Nothing was started." >&2
  exit 1
fi
# Its file number and time of change: a rewrite would change them.
lane_file="$home/.626labs/agent/lane.json"
lane_stat="$(stat -f '%i %Fm %z' "$lane_file")"

if [ -n "$restart" ]; then
  mode=(LABS_AGENT_SMOKE_RESTART=1)
else
  mode=(LABS_AGENT_SMOKE_SECOND=1)
fi
launch=(env -u ZDOTDIR -u BASH_ENV -u ENV -u XDG_CONFIG_HOME -u XDG_DATA_HOME
  -u LABS_AGENT_SMOKE_RESTART -u LABS_AGENT_SMOKE_SECOND
  HOME="$home" CFFIXED_USER_HOME="$home"
  LABS_AGENT_SMOKE_OUT="$out" "${mode[@]}"
  "$bin")
"${launch[@]}" &
pid=$!
first="$pid"

front=0
samples=0
kind=""
new=""
new_front=""
end=$((SECONDS + 30))
[ -z "$restart" ] || end=$((SECONDS + 45))
# The Agent that was started, and after a restart the process it started.
running() {
  kill -0 "$pid" 2>/dev/null && return 0
  [ -n "$restart" ] || return 1
  # The old one ends a moment before the new one says its id.
  new="$(cat "$out.second" 2>/dev/null || true)"
  if [[ "$new" =~ ^[0-9]+$ ]]; then
    kill -0 "$new" 2>/dev/null
  else
    [ ! -f "$out" ] && [ -f "$out.restarted" ]
  fi
}
locked=0
while running && [ "$SECONDS" -lt "$end" ]; do
  # A locked screen: no app can come to the front, so the samples below say
  # nothing about this run. It is counted and said at the end.
  if ioreg -n Root -d1 2>/dev/null | grep -qF '"IOConsoleLocked" = Yes'; then
    locked=$((locked + 1))
  fi
  # The process of the app in front. Older systems answer "pid"=123; macOS 27
  # answers with several lines, one of them `pid = 123`. No answer is no
  # sample, and a run with no sample fails below.
  answer="$(lsappinfo info -only pid "$(lsappinfo front 2>/dev/null)" 2>/dev/null || true)"
  now="$(printf '%s\n' "$answer" | sed -nE 's/.*"?pid"? *= *"?([0-9]+)"?.*/\1/p' | head -1 || true)"
  if [ -n "$now" ]; then
    samples=$((samples + 1))
    if [ "$now" = "$first" ] || [ "$now" = "$second" ] ||
      [ "$(ps -o comm= -p "$now" 2>/dev/null || true)" = "$bin" ]; then
      front=$((front + 1))
    fi
  fi
  if [ -n "$restart" ]; then
    # Ask what each process is, while it is there.
    for p in "$first" "$new"; do
      [[ "$p" =~ ^[0-9]+$ ]] || continue
      asn="$(lsappinfo find "pid=$p" 2>/dev/null || true)"
      [ -n "$asn" ] || continue
      said="$(lsappinfo info -only ApplicationType "$asn" 2>/dev/null |
        sed -nE 's/.*(ApplicationType"|type) *= *"([A-Za-z]+)".*/\2/p' | head -1 || true)"
      if [ "$p" = "$first" ]; then
        kind="${said:-$kind}"
      else
        new_front="${said:-$new_front}"
      fi
    done
  fi
  # The Agent says that its set-up is done: ask what it is, then start it again.
  if [ -z "$second" ] && [ -f "$out.waiting" ]; then
    asn="$(lsappinfo find "pid=$first" 2>/dev/null || true)"
    if [ -n "$asn" ]; then
      # Older systems answer "ApplicationType"="UIElement"; macOS 27 answers
      # with several lines, one of them holding type="UIElement".
      kind="$(lsappinfo info -only ApplicationType "$asn" 2>/dev/null |
        sed -nE 's/.*(ApplicationType"|type) *= *"([A-Za-z]+)".*/\2/p' | head -1 || true)"
    fi
    "${launch[@]}" &
    second=$!
  fi
  sleep 0.25
done

second_status="not started"
if [ -n "$second" ]; then
  for _ in 1 2 3 4 5 6 7 8; do
    kill -0 "$second" 2>/dev/null || break
    sleep 0.25
  done
  if kill -0 "$second" 2>/dev/null; then
    second_status="still running"
    kill -9 "$second" 2>/dev/null || true
    wait "$second" 2>/dev/null || true
  else
    second_status=0
    wait "$second" || second_status=$?
  fi
fi
if kill -0 "$pid" 2>/dev/null; then
  echo "smoke: the Agent did not exit in 30 s. Stopping it." >&2
  kill "$pid" 2>/dev/null || true
  sleep 2
  kill -9 "$pid" 2>/dev/null || true
fi
status=0
wait "$pid" || status=$?
pid=""
if [ -n "$restart" ]; then
  new="$(cat "$out.second" 2>/dev/null || true)"
  # The new process ends itself once its result is written.
  for _ in 1 2 3 4 5 6 7 8 9 10 11 12; do
    [[ "$new" =~ ^[0-9]+$ ]] && kill -0 "$new" 2>/dev/null || break
    sleep 0.25
  done
fi

if [ ! -f "$out" ]; then
  echo "smoke: no result (exit $status). An Agent that is already running takes the launch over: quit it and run this again." >&2
  exit 1
fi
cat "$out"
echo "smoke: the Agent was in front in $front of $samples samples."
if [ "$locked" -gt 0 ]; then
  echo "smoke: the screen was locked in $locked looks of this run. A locked screen keeps every app back, so this run does not show that the Agent stays back. Run it again with the screen unlocked."
fi

failed=0
check() {
  # $1 is the line, the rest is the test that must pass.
  local line="$1"
  shift
  if "$@"; then
    echo "smoke: ok: $line"
  else
    echo "smoke: failed: $line" >&2
    failed=1
  fi
}
gone() { ! kill -0 "$1" 2>/dev/null; }
check "the result says ok (exit $status)" \
  test "$status" -eq 0 -a "$(grep -c '^  "ok": true,$' "$out" || true)" = 1
check "the front app was read ($samples samples)" test "$samples" -gt 0
check "the system calls it a menu bar app (${kind:-no answer})" test "$kind" = UIElement
has() { grep -qF -- "  $1" "$out"; }
if [ -n "$restart" ]; then
  check "the new process wrote the result: restarted" has '"restarted": true,'
  check "its lane is local" has '"lane": "local",'
  ids="$(sed -n '/^  "menu": \[$/,/^  \],$/p' "$out" | grep -c '^    "' || true)"
  check "the menu has 14 entries ($ids)" test "$ids" = 14
  check "it has the lane line" has '"laneState": "Wall up: local only",'
  check "it has the switch" has '"laneSwitch": "Take the wall down…",'
  check "the old process was gone before the new one built" has '"oldGone": true,'
  check "the pipe socket is bound again" has '"socketNew": true,'
  check "the Status view was asked for" has '"showStatusAsked": true'
  check "no host can be contacted" has '"hosts": [],'
  check "the new process is a menu bar app (${new_front:-no answer})" test "$new_front" = UIElement
  check "the lane file has the same bytes" test "$(cat "$lane_file")" = "$lane_text"
  check "and was not written ($lane_stat)" test "$(stat -f '%i %Fm %z' "$lane_file")" = "$lane_stat"
  new_is_other() { [[ "$new" =~ ^[0-9]+$ ]] && [ "$new" != "$first" ] && has "\"pid\": $new,"; }
  check "it is another process ($first then $new)" new_is_other
  check "the new process is gone" gone "${new:-0}"
else
  check "the second launch handed over and exited ($second_status)" test "$second_status" = 0
fi
check "the idle time is a number, 0 or more" \
  test "$(grep -cE '^  "idleSeconds": [0-9]+,$' "$out" || true)" = 1
check "a debug build does not update" has '"updater": "off: dev build",'
check "the person was not asked about notifications" has '  "asked": false,'
check "no notification was posted" has '  "posted": 0'
if [ -n "$app" ]; then
  check "the notification delegate is set" has '  "delegate": true,'
else
  check "outside a bundle there is no delegate" has '  "delegate": false,'
fi
if [ -n "$app" ]; then
  check "it runs as the helper app" has '"bundled": true,'
  check "with the Agent's identifier" has '"bundleIdentifier": "dev.626labs.agent",'
  check "its Terminal is the bundle's program" has '"terminal": "Contents/MacOS/terminal",'
  check "that program is there" has '"terminalThere": true,'
else
  check "it is in no bundle" has '"bundled": false,'
  check "its Terminal is beside it" has '"terminal": "terminal",'
fi
check "it was never in front" test "$front" -eq 0
was() { [ "$1" = absent ] && echo "absent" || echo "there, and no file of it changed"; }
check "the real ~/.626labs is as it was ($(was "$home_before"))" \
  test "$(state_of "$real_home")" = "$home_before"
check "the real login item dev.626labs.agent.plist is as it was ($(was "$item_before"))" \
  test "$(state_of "$real_item")" = "$item_before"
left=true
gone "$first" || left=false
if [ -n "$second" ]; then
  gone "$second" || left=false
fi
check "no process of this run's Agent is left" "$left"
second=""
exit "$failed"
