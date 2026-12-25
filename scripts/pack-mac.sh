#!/usr/bin/env bash
# Packs the release bundle of macOS as a Velopack release, unsigned, for a
# test on this Mac's architecture. Nothing is signed, notarized, uploaded or
# installed: the .pkg it makes is not opened here.
#
#   bash scripts/pack-mac.sh
#
# It builds with scripts/build-mac.sh, then runs "vpk pack" with the packId
# that Windows uses and the channel osx. vpk copies the bundle and adds its
# update helper (Contents/MacOS/UpdateMac) and the version file (sq.version)
# to the copy. Output: <target>/package-mac/releases/.
#
# vpk is found on PATH, or at VPK=<path to vpk>. Use the version that
# .github/workflows/release.yml pins (VPK_VERSION), the velopack crate's.
set -euo pipefail

if [ "$#" -ne 0 ]; then
  echo "pack-mac: this takes no arguments." >&2
  exit 2
fi

fail() {
  echo "pack-mac: $*" >&2
  exit 1
}

vpk="${VPK:-$(command -v vpk || true)}"
[ -n "$vpk" ] && [ -x "$vpk" ] || fail "vpk is not on PATH and VPK does not name it. Nothing was built."

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
version="$(sed -n 's/^version = "\([^"]*\)".*$/\1/p' apps/agent/Cargo.toml)"

bash scripts/build-mac.sh

target="${CARGO_TARGET_DIR:-target}"
case "$target" in
  /*) ;;
  *) target="$root/$target" ;;
esac
app="${target:?}/package-mac/626 Labs Terminal.app"
# Only this script's own output folder: an earlier release of the same version
# makes vpk refuse.
out="${target:?}/package-mac/releases"
rm -rf "${target:?}/package-mac/releases"

# The packId is frozen once a release ships. --skip-updates: vpk does not ask
# the network for a newer vpk.
DOTNET_CLI_TELEMETRY_OPTOUT=1 "$vpk" --skip-updates pack \
  --packId 626Labs.Agent \
  --packVersion "$version" \
  --packDir "$app" \
  --mainExe terminal \
  --channel osx \
  --packTitle '626 Labs Terminal' \
  --packAuthors '626Labs LLC' \
  --outputDir "$out"

ls -l "$out"
