#!/usr/bin/env bash
# Builds "626 Labs Terminal.app" for this Mac's architecture and checks it.
#
#   bash scripts/build-mac.sh          release: <target>/package-mac/
#   bash scripts/build-mac.sh --debug  debug:   <target>/package-mac-debug/
#
# The bundle is written by hand with tools that macOS ships. It is signed ad
# hoc, under the hardened runtime: it is for local use. Nothing is uploaded,
# notarized or installed. The debug bundle is for the smoke run
# (scripts/smoke-mac.sh --bundle).
#
# custom-protocol makes Tauri serve the ui/ files that are inside the program
# (what the Tauri CLI turns on for a production build, and what
# build-release.ps1 does). Without it the program is the development form.
set -euo pipefail

case "$#:${1-}" in
  0:)
    profile=release
    kind=package-mac
    flags=(--release)
    ;;
  1:--debug)
    profile=debug
    kind=package-mac-debug
    flags=()
    ;;
  *)
    echo "build-mac: the only argument is --debug." >&2
    exit 2
    ;;
esac

fail() {
  echo "build-mac: $*" >&2
  exit 1
}

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
export PATH="$HOME/.cargo/bin:$PATH"

version="$(sed -n 's/^version = "\([^"]*\)".*$/\1/p' apps/terminal/Cargo.toml)"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "no X.Y.Z version in apps/terminal/Cargo.toml: '$version'."

cargo build --locked ${flags[@]+"${flags[@]}"} -p terminal --features tauri/custom-protocol

target="${CARGO_TARGET_DIR:-target}"
case "$target" in
  /*) ;;
  *) target="$root/$target" ;;
esac

# Only this script's own bundle and iconset are removed. Each removal spells
# out a fixed end of the path, and an empty part stops the script.
app="${target:?}/${kind:?}/626 Labs Terminal.app"
iconset="${target:?}/${kind:?}/terminal.iconset"
rm -rf "${target:?}/${kind:?}/626 Labs Terminal.app" "${target:?}/${kind:?}/terminal.iconset"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$iconset"

bin="$app/Contents/MacOS/terminal"
cp "$target/$profile/terminal" "$bin"
sed "s/__VERSION__/$version/g" packaging/mac/Terminal.Info.plist > "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"

# The icon: each size of an iconset that the source can give without being
# scaled up.
icon=apps/terminal/icons/icon.png
width="$(sips -g pixelWidth "$icon" | awk '/pixelWidth/ { print $2 }')"
for entry in 16:16x16 32:16x16@2x 32:32x32 64:32x32@2x 128:128x128 256:128x128@2x \
  256:256x256 512:256x256@2x 512:512x512 1024:512x512@2x; do
  size="${entry%%:*}"
  if [ "$size" -le "$width" ]; then
    sips -z "$size" "$size" "$icon" --out "$iconset/icon_${entry#*:}.png" >/dev/null
  fi
done
iconutil --convert icns --output "$app/Contents/Resources/terminal.icns" "$iconset"
rm -rf "${target:?}/${kind:?}/terminal.iconset"

codesign --force --sign - --options runtime \
  --entitlements packaging/mac/terminal.entitlements "$app"

# The checks of the finished bundle. CI runs this script, so they run there.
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
[ -x "$bin" ] || fail "no program in the bundle."
[ -s "$app/Contents/Resources/terminal.icns" ] || fail "no icon in the bundle."

codesign --verify --deep --strict --verbose=2 "$app"
signature="$(codesign -d -v "$app" 2>&1)"
flags_line="$(grep 'flags=' <<<"$signature")" || fail "codesign gave no flags."
echo "build-mac: $flags_line"
grep -Eq 'flags=0x[0-9a-f]+\([a-z,-]*runtime' <<<"$flags_line" || fail "not under the hardened runtime."
# The file in packaging/mac has no key, so the signature must have none.
entitlements="$(codesign -d --entitlements - --xml "$app" 2>/dev/null)"
echo "build-mac: entitlements in the signature: ${entitlements:-none}"
if grep -q '<key>' <<<"$entitlements"; then
  fail "the signature holds an entitlement."
fi

# The development form carries an Info.plist inside the program
# (tauri-codegen); the production form carries none.
count() {
  strings - "$bin" | grep -cF -- "$1" || true
}
[ "$(count '<key>CFBundleShortVersionString</key>')" = 0 ] ||
  fail "this is the development form of the program."
if [ "$profile" = release ]; then
  for text in LABS_SMOKE localhost: 127.0.0.1; do
    [ "$(count "$text")" = 0 ] || fail "the release program holds '$text'."
  done
fi

echo "build-mac: $app"
