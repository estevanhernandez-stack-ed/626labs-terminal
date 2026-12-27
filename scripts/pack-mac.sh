#!/usr/bin/env bash
# Packs the release bundle of macOS as a Velopack release, unsigned, for a
# test on this Mac's architecture. Nothing is signed, notarized, uploaded or
# installed: the .pkg it makes is not opened here.
#
#   bash scripts/pack-mac.sh
#
# The release job alone makes a signed one (scripts/release-mac.sh). It sets
# all four of SIGN_APP_IDENTITY, SIGN_INSTALL_IDENTITY, SIGN_KEYCHAIN and
# NOTARY_PROFILE, and PACK_MAC_OUT, the folder that already holds the prior
# release. One, two or three of the four is an error: no release is half
# signed. vpk then signs what it adds and the app that holds it
# (--signDisableDeep keeps the helper's own signature from build-mac.sh),
# signs the .pkg, sends both to the notary service and staples the answer.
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

# Signed with all four, unsigned with none.
set_count=0
for name in SIGN_APP_IDENTITY SIGN_INSTALL_IDENTITY SIGN_KEYCHAIN NOTARY_PROFILE; do
  [ -z "${!name:-}" ] || set_count=$((set_count + 1))
done
case "$set_count" in
  0) signing=() ;;
  4)
    [ -f "$SIGN_KEYCHAIN" ] || fail "SIGN_KEYCHAIN names no file. Nothing was built."
    signing=(--signAppIdentity "$SIGN_APP_IDENTITY"
      --signInstallIdentity "$SIGN_INSTALL_IDENTITY"
      --notaryProfile "$NOTARY_PROFILE"
      --keychain "$SIGN_KEYCHAIN"
      --signEntitlements packaging/mac/terminal.entitlements
      --signDisableDeep)
    ;;
  *) fail "$set_count of the 4 signing variables are set. Set all four or none. Nothing was built." ;;
esac

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
version="$(sed -n 's/^version = "\([^"]*\)".*$/\1/p' apps/agent/Cargo.toml)"

bash scripts/build-mac.sh

target="${CARGO_TARGET_DIR:-target}"
case "$target" in
  /*) ;;
  *) target="$root/$target" ;;
esac
app="${target:?}/package-mac/Terminal 626.app"
# Only this script's own output folder: an earlier release of the same version
# makes vpk refuse. The release job's folder holds the prior release, which
# vpk reads to make the delta, so that one stays.
if [ -n "${PACK_MAC_OUT:-}" ]; then
  out="$PACK_MAC_OUT"
  case "$out" in
    /*) ;;
    *) out="$root/$out" ;;
  esac
  mkdir -p "$out"
else
  out="${target:?}/package-mac/releases"
  rm -rf "${target:?}/package-mac/releases"
fi

# The packId is frozen once a release ships. --skip-updates: vpk does not ask
# the network for a newer vpk.
DOTNET_CLI_TELEMETRY_OPTOUT=1 "$vpk" --skip-updates pack \
  --packId 626Labs.Agent \
  --packVersion "$version" \
  --packDir "$app" \
  --mainExe terminal \
  --channel osx \
  --packTitle 'Terminal 626' \
  --packAuthors '626Labs LLC' \
  --outputDir "$out" \
  ${signing[@]+"${signing[@]}"}

ls -l "$out"
