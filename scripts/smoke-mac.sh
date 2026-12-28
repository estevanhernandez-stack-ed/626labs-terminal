#!/usr/bin/env bash
# The smoke run of the Terminal's window on macOS. Builds the debug Terminal
# and runs it once with a temporary HOME. The window runs its fixed scenario
# (apps/terminal/ui/smoke.js), writes one JSON result and exits. This prints
# the result and exits nonzero when there is none or a step failed.
#
# It runs beside an installed Terminal 626, but not beside an open one: then it
# stops at once and says to quit it. It never stops or signals that app. The
# only processes that it ends are the ones that it started.
#
# The first tab opens at a folder given by --dir. The window then waits for
# one more tab, and this starts the binary a second time with --dir at another
# folder: that process must hand over and exit by itself.
#
# The first folder holds two Markdown files for the panel's steps. One step
# saves new text to smoke.md, and one types `mdv second.md` in the shell:
# that starts the binary again, and the temporary HOME gets the mdv script.
#
# The window also opens an approval tab for a fixed harmless line, clicks its
# Approve button from a script, and then takes the request back. No step can
# approve it.
#
# The default run leaves the person at the Mac alone. --full also runs the
# copy, paste and shortcut steps, which take the keyboard focus and use the
# clipboard: use it for a change to keys, paste, copy or the menu.
#
# --bundle <path to .app> makes no build: it runs the program inside that
# bundle (scripts/build-mac.sh --debug makes one), in the default run.
#
# With no Agent beside the program (a --terminal-only bundle, or a build
# folder without one) the run is of a plain terminal: the alone step says so,
# and the steps of the connected parts are skipped, not passed.
#
# The window also opens a folder and a Markdown file by the function that a
# macOS open event calls. With --bundle this also sends one real open event,
# with `open -g` (in the background) to the bundle, once. `open` gets the
# same temporary HOME and variables, so that a second copy, if macOS starts
# one, is a quiet smoke run too and hands over to the first.
#
# While the Terminal runs, this asks macOS about 4 times a second which app is
# in front (lsappinfo). A default run that was in front fails. A run with the
# screen locked cannot show that, and says so.
set -euo pipefail

full=()
app=""
case "$#:${1-}" in
  0:) ;;
  1:--full)
    echo "smoke: the full run takes the keyboard focus and uses the clipboard for a few seconds."
    full=(LABS_SMOKE_FULL=1)
    ;;
  2:--bundle)
    # Before the cd below, so a relative path is read from here.
    app="$(cd "$2" && pwd -P)" || exit 2
    ;;
  *)
    echo "smoke: the arguments are --full, or --bundle <path to .app>." >&2
    exit 2
    ;;
esac

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
export PATH="$HOME/.cargo/bin:$PATH"

version="$(sed -n 's/^version = "\([^"]*\)".*$/\1/p' apps/terminal/Cargo.toml)"
identifier="$(plutil -extract identifier raw -o - apps/terminal/tauri.conf.json)"
if [ -n "$app" ]; then
  exe="$(plutil -extract CFBundleExecutable raw -o - "$app/Contents/Info.plist")"
  bin="$app/Contents/MacOS/$exe"
  # A release build has no smoke run: it would open a window that takes the
  # keyboard, and stay open. Only a debug build knows the variable.
  # The bytes, not "strings": that lists only text with a zero byte or a line
  # end after it, and Rust's text has neither.
  if ! LC_ALL=C grep -qaF LABS_SMOKE_OUT "$bin"; then
    echo "smoke: that bundle has no smoke run. Make one with scripts/build-mac.sh --debug." >&2
    exit 2
  fi
  if [ -f "$app/Contents/Helpers/626 Labs Agent.app/Contents/MacOS/agent" ]; then
    alone=0
    bundle_want="bundle $identifier $version, production form; helper dev.626labs.agent, LSUIElement true"
  else
    alone=1
    bundle_want="bundle $identifier $version, production form; no helper"
  fi
  agent_want="agent Contents/Helpers/626 Labs Agent.app/Contents/MacOS/agent, there"
else
  cargo build -p terminal
  target="${CARGO_TARGET_DIR:-target}"
  case "$target" in
    /*) ;;
    *) target="$root/$target" ;;
  esac
  bin="$target/debug/terminal"
  bundle_want="no bundle"
  agent_want="agent beside this program"
  alone=0
  [ -f "$target/debug/agent" ] || alone=1
fi

# A Terminal that is already open takes the launch over: it would get a tab at
# the temporary folder and there would be no result. So stop before anything
# is started. This only lists the sockets that are open (lsof) and looks for
# the one of the single instance (tauri-plugin-single-instance). It does not
# connect, which would reach that Terminal, and it signals nothing. A socket
# file that no process holds is not listed. Looked at here, after the build.
socket="/tmp/$(printf '%s' "$identifier" | tr '.-' '__')_si.sock"
sockets="$(lsof -U -Fn 2>/dev/null || true)"
if grep -qxF -- "n$socket" <<<"$sockets"; then
  echo "smoke: not run: a Terminal 626 is open and would take the launch over. Quit your Terminal 626, then run this again." >&2
  exit 1
fi

# The removal below spells out the fixed start of the folder's name, so it can
# reach no other folder, whatever the variable holds.
work="$(mktemp -d /tmp/626-smoke.XXXXXX)"
tag="${work#/tmp/626-smoke.}"
pid=""
second=""
finish() {
  if [ -n "$pid" ]; then
    kill -9 "$pid" 2>/dev/null || true
  fi
  if [ -n "$second" ]; then
    kill -9 "$second" 2>/dev/null || true
  fi
  rm -rf "/tmp/626-smoke.${tag:?}"
}
trap finish EXIT
trap 'exit 130' INT TERM

mkdir "$work/home" "$work/out" "$work/proj-626" "$work/second-626" \
  "$work/opened-626" "$work/event-626"
# /tmp is a link: these are the folders as a shell in them names them.
first_real="$(cd "$work/proj-626" && pwd -P)"
second_real="$(cd "$work/second-626" && pwd -P)"
opened_real="$(cd "$work/opened-626" && pwd -P)"
event_real="$(cd "$work/event-626" && pwd -P)"
# A prompt that names no person and no machine, so a failed step that quotes
# the screen holds neither. The files also keep zsh from asking a new user to
# set it up.
printf "PS1='smoke$ '\n" > "$work/home/.zshrc"
cp "$work/home/.zshrc" "$work/home/.bash_profile"
out="$work/out/smoke.json"

# The panel's files: a heading, a link to the second file and a diagram.
printf '%s\n' '# Smoke 626' '' '[second](second.md)' '' '```mermaid' 'graph TD' '  A --> B' '```' \
  > "$work/proj-626/smoke.md"
printf '%s\n' '# Second 626' > "$work/proj-626/second.md"

# The tab's shell must find no start file of the person who runs this: the
# variables that point a shell past HOME are dropped. CFFIXED_USER_HOME asks
# macOS to take the temporary folder for the home folder too.
# An exported LABS_SMOKE_FULL does not make a default run a full one.
# The real open event is for the default run of a bundle alone.
variables=(HOME="$work/home" CFFIXED_USER_HOME="$work/home" LABS_SMOKE_OUT="$out" LABS_SMOKE_SECOND=1)
if [ -n "$app" ]; then
  variables+=(LABS_SMOKE_EVENT=1)
fi
launch=(env -u ZDOTDIR -u BASH_ENV -u ENV -u XDG_CONFIG_HOME -u XDG_DATA_HOME -u LABS_SMOKE_FULL
  -u LABS_SMOKE_EVENT "${variables[@]}"
  ${full[@]+"${full[@]}"}
  "$bin" --dir)
opened=()
for one in "${variables[@]}"; do
  opened+=(--env "$one")
done
event_sent=""
"${launch[@]}" "$work/proj-626" &
pid=$!

# The Terminal gives up by itself after 60 s. This is for one that hangs.
front=0
samples=0
unread=0
locked=0
end=$((SECONDS + 90))
while kill -0 "$pid" 2>/dev/null && [ "$SECONDS" -lt "$end" ]; do
  # A locked screen: no app can come to the front, so the samples below say
  # nothing about this run. It is counted and said at the end.
  if ioreg -n Root -d1 2>/dev/null | grep -qF '"IOConsoleLocked" = Yes'; then
    locked=$((locked + 1))
  fi
  if command -v lsappinfo >/dev/null 2>&1; then
    # The process of the app in front. Older systems answer "pid"=123; macOS
    # 27 answers with several lines, one of them `pid = 123`. No answer is no
    # sample. An answer with no pid in it is counted: see below.
    answer="$(lsappinfo info -only pid "$(lsappinfo front 2>/dev/null)" 2>/dev/null || true)"
    now="$(printf '%s\n' "$answer" | sed -nE 's/.*"?pid"? *= *"?([0-9]+)"?.*/\1/p' | head -1 || true)"
    if [ -z "$now" ] && [ -n "$answer" ]; then
      unread=$((unread + 1))
    fi
    if [ -n "$now" ]; then
      samples=$((samples + 1))
      # The last test catches a launch that the shell made (mdv).
      if [ "$now" = "$pid" ] || [ "$now" = "$second" ] ||
        [ "$(ps -o comm= -p "$now" 2>/dev/null || true)" = "$bin" ]; then
        front=$((front + 1))
      fi
    fi
  fi
  if [ -z "$second" ] && [ -f "$out.waiting" ]; then
    "${launch[@]}" "$work/second-626" &
    second=$!
  fi
  if [ -z "$event_sent" ] && [ -n "$app" ] && [ -f "$out.event" ]; then
    event_sent=1
    /usr/bin/open -g -a "$app" "${opened[@]}" "$work/event-626" ||
      echo "smoke: open did not send the event." >&2
  fi
  sleep 0.25
done
# The second launch has had all of the run to hand over and exit.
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
  second=""
fi
if kill -0 "$pid" 2>/dev/null; then
  echo "smoke: the Terminal did not exit in 90 s. Stopping it." >&2
  kill "$pid" 2>/dev/null || true
  sleep 2
  kill -9 "$pid" 2>/dev/null || true
fi
status=0
wait "$pid" || status=$?
pid=""

if [ ! -f "$out" ]; then
  echo "smoke: no result (exit $status). A copy of Terminal 626 that is already open takes the launch over: close it and run this again." >&2
  exit 1
fi
cat "$out"
if [ "$samples" -gt 0 ]; then
  echo "smoke: the window was in front in $front of $samples samples."
elif [ "$unread" -gt 0 ]; then
  # The tool answered and no answer had a pid: its form changed again. A run
  # that cannot measure must not pass as "never in front".
  echo "smoke: failed: lsappinfo answered $unread times and no answer had a pid, so the front app was not measured." >&2
  exit 1
else
  echo "smoke: the check of the front app did not run."
fi
if [ "$locked" -gt 0 ]; then
  echo "smoke: the screen was locked in $locked looks of this run. A locked screen keeps every app back, so this run does not show that the window stays back. Run it again with the screen unlocked."
fi
if [ "$status" -ne 0 ] || ! grep -q '^  "ok": true,$' "$out"; then
  echo "smoke: failed (exit $status)." >&2
  exit 1
fi
if [ "$second_status" != 0 ]; then
  echo "smoke: failed: the second launch did not exit by itself with 0 ($second_status)." >&2
  exit 1
fi
# The window gave the folders; only this knows which ones were asked for.
for want in "$first_real, title proj-626" "$second_real, title second-626"; do
  if ! grep -qF -- "\"detail\": \"folder $want\"" "$out"; then
    echo "smoke: failed: no tab reported the folder $want." >&2
    exit 1
  fi
done
# The opens, which only a bundle run also proves with a real event.
wanted=("folder $opened_real, title opened-626" "folder $first_real, title proj-626, panel second.md")
if [ -n "$app" ]; then
  wanted+=("folder $event_real, title event-626")
fi
for want in "${wanted[@]}"; do
  if ! grep -qF -- "\"detail\": \"$want\"" "$out"; then
    echo "smoke: failed: no open reported: $want" >&2
    exit 1
  fi
done
# The window says what it ran as; only this knows what was started.
if ! grep -qF -- "\"detail\": \"$bundle_want\"" "$out"; then
  echo "smoke: failed: the bundle step did not report: $bundle_want" >&2
  exit 1
fi
# A skipped panel step passes in the window: here the files are there.
for want in "heading Smoke 626" "data-file second.md" "an svg is in the panel" \
  "marked docs-none.md and ./smoke.md; " "disk holds the new text " \
  "mdv showed second.md" "nothing ran, also after Enter; "; do
  if ! grep -qF -- "\"detail\": \"$want" "$out"; then
    echo "smoke: failed: the Markdown panel did not report: $want" >&2
    exit 1
  fi
done
# No run makes an Agent folder: looked at here, after the program ended.
if [ -e "$work/home/.626labs/agent" ]; then
  echo "smoke: failed: the run made .626labs/agent in the temporary home." >&2
  exit 1
fi
echo "smoke: the temporary home has no .626labs/agent."
if [ "$alone" = 1 ]; then
  if ! grep -qF -- '"detail": "alone; no link element;' "$out"; then
    echo "smoke: failed: the alone step did not report a plain terminal." >&2
    exit 1
  fi
  # A step of a part that is not there must say that it was not run.
  for name in agent-link approval-bar approval-scripted-click approval-withdraw result-marks resume-list; do
    got="$(grep -A3 -F -- "\"name\": \"$name\"," "$out" || true)"
    if ! grep -qF '"skipped": true' <<<"$got" || ! grep -qF '"detail": "alone"' <<<"$got"; then
      echo "smoke: failed: the step $name was not skipped as alone." >&2
      exit 1
    fi
  done
  echo "smoke: a plain terminal: 6 steps of the connected parts were skipped, not passed."
else
  if ! grep -qF -- '"detail": "connected; the link element is there"' "$out"; then
    echo "smoke: failed: the alone step did not report a connected Terminal." >&2
    exit 1
  fi
  # The approval tab: a skipped step passes in the window, so each must say so.
  for want in "bar shows printf 'approve-%s\\\\n' 626 in the first tab's folder; shell " \
    "click() and sent events did nothing: still proposed, " \
    "bar said Withdrawn, not run"; do
    if ! grep -qF -- "\"detail\": \"$want" "$out"; then
      echo "smoke: failed: the approval tab did not report: $want" >&2
      exit 1
    fi
  done
  # The marks of a result tab, read by the page.
  if ! grep -qF -- '"detail": "exit 0, output result-626; the forged marks did nothing"' "$out"; then
    echo "smoke: failed: the result marks step did not report." >&2
    exit 1
  fi
  # A closed Claude tab is in the list, and a script cannot resume it.
  if ! grep -qF -- '"detail": "Smoke session in proj-626, no path; a scripted click opened no tab' "$out"; then
    echo "smoke: failed: the resume-list step did not report." >&2
    exit 1
  fi
  # No Agent runs here: the link is down, and the Terminal made no Agent folder.
  if ! grep -qF -- '"detail": "link down; no Agent folder; '"$agent_want"'"' "$out"; then
    echo "smoke: failed: the agent-link step did not report." >&2
    exit 1
  fi
fi
if [ "${#full[@]}" -eq 0 ] && [ "$front" -gt 0 ]; then
  echo "smoke: failed: a default run must not come to the front, and it did." >&2
  exit 1
fi
