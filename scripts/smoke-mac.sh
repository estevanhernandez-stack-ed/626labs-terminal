#!/usr/bin/env bash
# The smoke run of the Terminal's window on macOS. Builds the debug Terminal
# and runs it once with a temporary HOME. The window runs its fixed scenario
# (apps/terminal/ui/smoke.js), writes one JSON result and exits. This prints
# the result and exits nonzero when there is none or a step failed.
#
# The default run leaves the person at the Mac alone. --full also runs the
# copy, paste and shortcut steps, which take the keyboard focus and use the
# clipboard: use it for a change to keys, paste, copy or the menu.
set -euo pipefail

full=()
case "$#:${1-}" in
  0:) ;;
  1:--full)
    echo "smoke: the full run takes the keyboard focus and uses the clipboard for a few seconds."
    full=(LABS_SMOKE_FULL=1)
    ;;
  *)
    echo "smoke: the only argument is --full." >&2
    exit 2
    ;;
esac

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
export PATH="$HOME/.cargo/bin:$PATH"

cargo build -p terminal
target="${CARGO_TARGET_DIR:-target}"
case "$target" in
  /*) ;;
  *) target="$root/$target" ;;
esac
bin="$target/debug/terminal"

# The removal below spells out the fixed start of the folder's name, so it can
# reach no other folder, whatever the variable holds.
work="$(mktemp -d /tmp/626-smoke.XXXXXX)"
tag="${work#/tmp/626-smoke.}"
pid=""
finish() {
  if [ -n "$pid" ]; then
    kill -9 "$pid" 2>/dev/null || true
  fi
  rm -rf "/tmp/626-smoke.${tag:?}"
}
trap finish EXIT
trap 'exit 130' INT TERM

mkdir "$work/home" "$work/out"
# A prompt that names no person and no machine, so a failed step that quotes
# the screen holds neither. The files also keep zsh from asking a new user to
# set it up.
printf "PS1='smoke$ '\n" > "$work/home/.zshrc"
cp "$work/home/.zshrc" "$work/home/.bash_profile"
out="$work/out/smoke.json"

# The tab's shell must find no start file of the person who runs this: the
# variables that point a shell past HOME are dropped. CFFIXED_USER_HOME asks
# macOS to take the temporary folder for the home folder too.
# An exported LABS_SMOKE_FULL does not make a default run a full one.
env -u ZDOTDIR -u BASH_ENV -u ENV -u XDG_CONFIG_HOME -u XDG_DATA_HOME -u LABS_SMOKE_FULL \
  HOME="$work/home" CFFIXED_USER_HOME="$work/home" LABS_SMOKE_OUT="$out" \
  ${full[@]+"${full[@]}"} \
  "$bin" &
pid=$!

# The Terminal gives up by itself after 60 s. This is for one that hangs.
for _ in $(seq 1 90); do
  kill -0 "$pid" 2>/dev/null || break
  sleep 1
done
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
  echo "smoke: no result (exit $status). A 626 Labs Terminal that is already open takes the launch over: close it and run this again." >&2
  exit 1
fi
cat "$out"
if [ "$status" -ne 0 ] || ! grep -q '^  "ok": true,$' "$out"; then
  echo "smoke: failed (exit $status)." >&2
  exit 1
fi
