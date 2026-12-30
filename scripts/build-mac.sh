#!/usr/bin/env bash
# Builds "Terminal 626.app" for this Mac's architecture and checks it.
# The Agent is a helper app inside it:
# Contents/Helpers/626 Labs Agent.app. The pipe's layout rule
# (crates/pipe/src/unix.rs) looks for it there.
#
# The bundle has no update helper: "vpk pack" (scripts/pack-mac.sh) adds it,
# so a bundle from this script alone does not update itself.
#
#   bash scripts/build-mac.sh          release: <target>/package-mac/
#   bash scripts/build-mac.sh --debug  debug:   <target>/package-mac-debug/
#
# --terminal-only, alone or with --debug, makes the same app with no Agent in
# it (no Contents/Helpers), in <target>/package-mac-terminal-only/ or
# <target>/package-mac-terminal-only-debug/. That app is a plain terminal
# (apps/terminal/src/connected.rs). It cannot update itself: the program that
# updates is the Agent.
#
# The bundle is written by hand with tools that macOS ships. It is signed ad
# hoc, under the hardened runtime: it is for local use. Nothing is uploaded,
# notarized or installed. The debug bundle is for the smoke run
# (scripts/smoke-mac.sh --bundle).
#
# The release job alone signs with a certificate (scripts/release-mac.sh): it
# sets SIGN_APP_IDENTITY to the name of a Developer ID Application identity,
# and SIGN_KEYCHAIN to the keychain that holds it. A release build only.
#
# The pipe between the Terminal and the Agent follows the signature. A bundle
# signed ad hoc has the Unix socket, with its known gap (docs/mac-parity.md).
# A bundle signed with a certificate has the XPC transport, which holds each
# program to the certificate's team, and no path to the socket. The team is
# read from the identity's name and given to the compiler as T626_TEAM_ID.
# The finished programs are then asked which transport they have.
#
# custom-protocol makes Tauri serve the ui/ files that are inside the program
# (what the Tauri CLI turns on for a production build, and what
# build-release.ps1 does). Without it the program is the development form.
set -euo pipefail

refuse() {
  echo "build-mac: the arguments are --debug and --terminal-only, each at most once." >&2
  exit 2
}
profile=release
flags=(--release)
with_agent=1
for argument in "$@"; do
  case "$argument" in
    --debug)
      [ "$profile" = release ] || refuse
      profile=debug
      flags=()
      ;;
    --terminal-only)
      [ "$with_agent" = 1 ] || refuse
      with_agent=0
      ;;
    *) refuse ;;
  esac
done
kind=package-mac
[ "$with_agent" = 1 ] || kind="$kind-terminal-only"
[ "$profile" = release ] || kind="$kind-debug"

fail() {
  echo "build-mac: $*" >&2
  exit 1
}

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
export PATH="$HOME/.cargo/bin:$PATH"

version="$(sed -n 's/^version = "\([^"]*\)".*$/\1/p' apps/terminal/Cargo.toml)"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "no X.Y.Z version in apps/terminal/Cargo.toml: '$version'."
agent_version="$(sed -n 's/^version = "\([^"]*\)".*$/\1/p' apps/agent/Cargo.toml)"
[ "$agent_version" = "$version" ] || fail "the Agent is version '$agent_version', the Terminal '$version'."

# Who signs: "-" is ad hoc. The team of a certificate is the last thing in
# its name: "Developer ID Application: <name> (<team>)".
identity="${SIGN_APP_IDENTITY:--}"
team=
pipe_trust="pipe trust: socket (no team)"
if [ "$identity" != - ]; then
  [ "$profile" = release ] || fail "a debug bundle is signed ad hoc: unset SIGN_APP_IDENTITY."
  [[ "$identity" =~ \(([A-Z0-9]{10})\)$ ]] ||
    fail "SIGN_APP_IDENTITY does not end in a team, as \"Developer ID Application: <name> (<team>)\" does."
  team="${BASH_REMATCH[1]}"
  pipe_trust="pipe trust: xpc, team $team"
fi

packages=(-p terminal)
[ "$with_agent" = 0 ] || packages+=(-p agent)
# The team of this signature and no other: a value left in the environment
# never reaches an ad hoc build.
unset T626_TEAM_ID
[ -z "$team" ] || export T626_TEAM_ID="$team"
cargo build --locked ${flags[@]+"${flags[@]}"} "${packages[@]}" --features tauri/custom-protocol

target="${CARGO_TARGET_DIR:-target}"
case "$target" in
  /*) ;;
  *) target="$root/$target" ;;
esac

# Only this script's own bundle and iconset are removed. Each removal spells
# out a fixed end of the path, and an empty part stops the script.
app="${target:?}/${kind:?}/Terminal 626.app"
helper="$app/Contents/Helpers/626 Labs Agent.app"
iconset="${target:?}/${kind:?}/bundle.iconset"
rm -rf "${target:?}/${kind:?}/Terminal 626.app" "${target:?}/${kind:?}/bundle.iconset"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

bin="$app/Contents/MacOS/terminal"
cp "$target/$profile/terminal" "$bin"
sed "s/__VERSION__/$version/g" packaging/mac/Terminal.Info.plist > "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"
agent_bin="$helper/Contents/MacOS/agent"
if [ "$with_agent" = 1 ]; then
  mkdir -p "$helper/Contents/MacOS" "$helper/Contents/Resources"
  cp "$target/$profile/agent" "$agent_bin"
  sed "s/__VERSION__/$version/g" packaging/mac/Agent.Info.plist > "$helper/Contents/Info.plist"
  printf 'APPL????' > "$helper/Contents/PkgInfo"
fi

# An icon: each size of an iconset that the source can give without being
# scaled up.
make_icon() {
  local icon="$1" out="$2" width size entry
  rm -rf "${target:?}/${kind:?}/bundle.iconset"
  mkdir "$iconset"
  width="$(sips -g pixelWidth "$icon" | awk '/pixelWidth/ { print $2 }')"
  for entry in 16:16x16 32:16x16@2x 32:32x32 64:32x32@2x 128:128x128 256:128x128@2x \
    256:256x256 512:256x256@2x 512:512x512 1024:512x512@2x; do
    size="${entry%%:*}"
    if [ "$size" -le "$width" ]; then
      sips -z "$size" "$size" "$icon" --out "$iconset/icon_${entry#*:}.png" >/dev/null
    fi
  done
  iconutil --convert icns --output "$out" "$iconset"
  rm -rf "${target:?}/${kind:?}/bundle.iconset"
}
make_icon apps/terminal/icons/icon.png "$app/Contents/Resources/terminal.icns"
if [ "$with_agent" = 1 ]; then
  make_icon apps/agent/icons/icon.png "$helper/Contents/Resources/agent.icns"
fi

# A certificate also gets Apple's time stamp, which the notary service asks
# for.
sign_args=(--force --sign "$identity" --options runtime)
if [ "$identity" != - ]; then
  sign_args+=(--timestamp)
  [ -z "${SIGN_KEYCHAIN:-}" ] || sign_args+=(--keychain "$SIGN_KEYCHAIN")
fi

# Inside out: the helper first, then the app that holds it. Never --deep for
# signing: each gets its own entitlements.
if [ "$with_agent" = 1 ]; then
  codesign "${sign_args[@]}" \
    --entitlements packaging/mac/agent.entitlements "$helper"
fi
codesign "${sign_args[@]}" \
  --entitlements packaging/mac/terminal.entitlements "$app"

# The checks of the finished bundle. CI runs this script, so they run there.

# Each program says which transport its pipe has. It must be the one that
# goes with this signature: the socket never ships under a certificate.
says_trust() {
  local said
  said="$("$1" --pipe-trust </dev/null 2>/dev/null)" || fail "$1 did not answer --pipe-trust."
  # The first line names the transport. A signed build adds its two rules.
  said="${said%%$'\n'*}"
  [ "$said" = "$pipe_trust" ] || fail "$1 says '$said', not '$pipe_trust'."
}
says_trust "$app/Contents/MacOS/terminal"
[ "$with_agent" = 0 ] || says_trust "$helper/Contents/MacOS/agent"
echo "build-mac: $pipe_trust"

plist="$app/Contents/Info.plist"
plutil -lint "$plist"

read_key() {
  plutil -extract "$1" raw -o - "$plist"
}
want() {
  local got
  got="$(read_key "$1")" || fail "Info.plist has no $1."
  [ "$got" = "$2" ] || fail "Info.plist $1 is '$got', not '$2'."
  echo "build-mac: $1 = $got"
}
identifier="$(plutil -extract identifier raw -o - apps/terminal/tauri.conf.json)"
want CFBundleIdentifier "$identifier"
want CFBundleShortVersionString "$version"
want CFBundleVersion "$version"
want CFBundleExecutable terminal
want LSMinimumSystemVersion 13.0
# For an array, plutil gives the number of its items.
want CFBundleDocumentTypes 2
want CFBundleDocumentTypes.0.LSItemContentTypes.0 public.folder
want CFBundleDocumentTypes.0.CFBundleTypeRole Viewer
want CFBundleDocumentTypes.0.LSHandlerRank Alternate
want CFBundleDocumentTypes.1.CFBundleTypeExtensions 3
want CFBundleDocumentTypes.1.CFBundleTypeExtensions.0 md
want CFBundleDocumentTypes.1.CFBundleTypeExtensions.1 markdown
want CFBundleDocumentTypes.1.CFBundleTypeExtensions.2 mmd
want CFBundleDocumentTypes.1.CFBundleTypeRole Editor
want CFBundleDocumentTypes.1.LSHandlerRank Alternate
if read_key NSServices >/dev/null 2>&1; then
  fail "Info.plist has NSServices."
fi
if read_key LSUIElement >/dev/null 2>&1; then
  fail "the Terminal's Info.plist has LSUIElement."
fi
for key in NSAppTransportSecurity; do
  if read_key "$key" >/dev/null 2>&1; then
    fail "Info.plist has $key."
  fi
done

if [ "$with_agent" = 1 ]; then
  plist="$helper/Contents/Info.plist"
  plutil -lint "$plist"
  agent_identifier="$(plutil -extract identifier raw -o - apps/agent/tauri.conf.json)"
  want CFBundleIdentifier "$agent_identifier"
  want CFBundleShortVersionString "$version"
  want CFBundleVersion "$version"
  want CFBundleExecutable agent
  want LSMinimumSystemVersion 13.0
  want LSUIElement true
  for key in NSAppTransportSecurity NSServices CFBundleDocumentTypes; do
    if read_key "$key" >/dev/null 2>&1; then
      fail "the helper's Info.plist has $key."
    fi
  done
fi

[ -x "$bin" ] || fail "no program in the bundle."
[ -s "$app/Contents/Resources/terminal.icns" ] || fail "no icon in the bundle."
if [ "$with_agent" = 1 ]; then
  [ -x "$agent_bin" ] || fail "no Agent in the bundle."
  [ -s "$helper/Contents/Resources/agent.icns" ] || fail "no icon in the helper."
fi

# These files and no other: nothing from a smoke run or a build.
h="Contents/Helpers/626 Labs Agent.app/Contents"
own_files=(Contents/Info.plist Contents/PkgInfo Contents/MacOS/terminal
  Contents/Resources/terminal.icns Contents/_CodeSignature/CodeResources)
agent_files=()
if [ "$with_agent" = 1 ]; then
  agent_files=("$h/Info.plist" "$h/PkgInfo" "$h/MacOS/agent" "$h/Resources/agent.icns"
    "$h/_CodeSignature/CodeResources")
fi
wanted_files="$(printf '%s\n' "${own_files[@]}" ${agent_files[@]+"${agent_files[@]}"} | LC_ALL=C sort)"
found_files="$(cd "$app" && find . ! -type d | sed 's|^\./||' | LC_ALL=C sort)"
[ "$found_files" = "$wanted_files" ] || fail "the bundle holds other files: $found_files"

check_signature() {
  local signature flags_line entitlements
  codesign --verify --deep --strict --verbose=2 "$1"
  signature="$(codesign -d -v "$1" 2>&1)"
  flags_line="$(grep 'flags=' <<<"$signature")" || fail "codesign gave no flags."
  echo "build-mac: $flags_line"
  grep -Eq 'flags=0x[0-9a-f]+\([a-z,-]*runtime' <<<"$flags_line" || fail "not under the hardened runtime."
  # The files in packaging/mac have no key, so the signatures must have none.
  entitlements="$(codesign -d --entitlements - --xml "$1" 2>/dev/null)"
  echo "build-mac: entitlements in the signature: ${entitlements:-none}"
  if grep -q '<key>' <<<"$entitlements"; then
    fail "the signature holds an entitlement."
  fi
  # A certificate: the first authority is the identity that was asked for,
  # and the signature has Apple's time stamp.
  if [ "$identity" != - ]; then
    signature="$(codesign -d -vv "$1" 2>&1)"
    [ "$(sed -n 's/^Authority=//p' <<<"$signature" | head -1)" = "$identity" ] ||
      fail "$1 is not signed by $identity."
    grep -q '^Timestamp=' <<<"$signature" || fail "$1 has no time stamp from Apple."
  fi
}
programs=("$bin")
if [ "$with_agent" = 1 ]; then
  check_signature "$helper"
  programs+=("$agent_bin")
else
  [ ! -e "$app/Contents/Helpers" ] || fail "the Terminal-only bundle has a Helpers folder."
fi
check_signature "$app"

# The development form carries an Info.plist inside the program
# (tauri-codegen); the production form carries none.
# The bytes, not "strings": that tool lists only text with a zero byte or a
# line end after it, and Rust's text has neither, so it can miss a word that
# is in the program.
count() {
  LC_ALL=C grep -caF -- "$2" "$1" || true
}
for program in "${programs[@]}"; do
  [ "$(count "$program" '<key>CFBundleShortVersionString</key>')" = 0 ] ||
    fail "this is the development form of $(basename "$program")."
  if [ "$profile" = release ]; then
    for text in LABS_SMOKE LABS_AGENT_SMOKE localhost: 127.0.0.1; do
      [ "$(count "$program" "$text")" = 0 ] || fail "the release $(basename "$program") holds '$text'."
    done
  fi
done

echo "build-mac: $app"
if [ "$with_agent" = 1 ]; then
  echo "build-mac: no update helper in this bundle; scripts/pack-mac.sh adds it."
else
  echo "build-mac: no Agent and no update helper: this bundle cannot update itself."
fi
