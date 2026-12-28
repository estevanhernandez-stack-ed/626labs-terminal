#!/usr/bin/env bash
# The signed macOS release: build, sign, pack, notarize, staple and check.
# For the release job and its dry run only (GitHub Actions, the "release"
# environment). It refuses to run anywhere else: no person's Mac gets the
# certificates.
#
#   bash scripts/release-mac.sh <output folder>
#
# The output folder may hold the prior release (vpk makes the delta from it).
# This script uploads nothing: the job does that, or does not.
#
# From the environment. The job passes the secrets and the variable of the
# "release" environment; docs/mac-release.md says how to make each one.
#   APPLE_APP_CERT_P12_BASE64        Developer ID Application, certificate and key
#   APPLE_INSTALLER_CERT_P12_BASE64  Developer ID Installer, certificate and key
#   APPLE_CERT_PASSWORD              the password of both .p12 files
#   APPLE_NOTARY_KEY_P8_BASE64       App Store Connect API key, for the notary service
#   APPLE_NOTARY_KEY_ID              that key's id
#   APPLE_NOTARY_ISSUER_ID           that key's issuer id
#   APPLE_TEAM_ID                    not a secret: the team that both certificates must name
#
# No value of a secret is printed, and the shell never traces its commands.
# The certificates live in a keychain of this run, in the runner's temporary
# folder. It is removed at the end, also after a failure, and the job removes
# it once more.
set -euo pipefail

fail() {
  echo "release-mac: $*" >&2
  exit 1
}

[ "${GITHUB_ACTIONS:-}" = true ] || fail "this runs in the release job only. Nothing was done."
[ -n "${RUNNER_TEMP:-}" ] && [ -d "$RUNNER_TEMP" ] || fail "RUNNER_TEMP names no folder."
[ "$#" -eq 1 ] && [ -n "$1" ] || fail "the one argument is the output folder."

missing=()
for name in APPLE_APP_CERT_P12_BASE64 APPLE_INSTALLER_CERT_P12_BASE64 APPLE_CERT_PASSWORD \
  APPLE_NOTARY_KEY_P8_BASE64 APPLE_NOTARY_KEY_ID APPLE_NOTARY_ISSUER_ID APPLE_TEAM_ID; do
  [ -n "${!name:-}" ] || missing+=("$name")
done
[ "${#missing[@]}" -eq 0 ] || fail "not set in the release environment: ${missing[*]}. Nothing was done."
[[ "$APPLE_TEAM_ID" =~ ^[A-Z0-9]{10}$ ]] || fail "APPLE_TEAM_ID is not 10 letters and digits."

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
out="$1"
case "$out" in
  /*) ;;
  *) out="$root/$out" ;;
esac

version="$(sed -n 's/^version = "\([^"]*\)".*$/\1/p' apps/agent/Cargo.toml)"
if [ "${GITHUB_REF_TYPE:-}" = tag ]; then
  [ "${GITHUB_REF_NAME#v}" = "$version" ] ||
    fail "the tag is $GITHUB_REF_NAME, and the Agent is version $version."
fi

umask 077
work="$(mktemp -d "$RUNNER_TEMP/release-mac.XXXXXX")"
# The job's last step removes a keychain of this name too.
keychain="$RUNNER_TEMP/release-mac.keychain-db"
profile="release-mac-notary"
searched=()
listed=0
cleanup() {
  if [ "$listed" = 1 ]; then
    security list-keychains -d user -s ${searched[@]+"${searched[@]}"} >/dev/null 2>&1 || true
  fi
  security delete-keychain "$keychain" >/dev/null 2>&1 || true
  rm -rf "${work:?}"
}
trap cleanup EXIT

# ---- The keychain of this run.
security delete-keychain "$keychain" >/dev/null 2>&1 || true
keychain_password="$(openssl rand -hex 24)"
security create-keychain -p "$keychain_password" "$keychain"
security set-keychain-settings -lut 7200 "$keychain"
security unlock-keychain -p "$keychain_password" "$keychain"

printf '%s' "$APPLE_APP_CERT_P12_BASE64" | base64 --decode >"$work/app.p12"
printf '%s' "$APPLE_INSTALLER_CERT_P12_BASE64" | base64 --decode >"$work/installer.p12"
for part in app installer; do
  security import "$work/$part.p12" -k "$keychain" -f pkcs12 -P "$APPLE_CERT_PASSWORD" \
    -T /usr/bin/codesign -T /usr/bin/productbuild -T /usr/bin/productsign -T /usr/bin/pkgbuild >/dev/null ||
    fail "the $part certificate did not import. Check the .p12 and its password."
  rm -f "$work/$part.p12"
done
# The tools may use the keys with no question on the screen.
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$keychain_password" "$keychain" >/dev/null

# The tools look for an identity in the keychains of the search list.
while IFS= read -r line; do
  line="${line#"${line%%[![:space:]]*}"}"
  line="${line#\"}"
  line="${line%\"}"
  [ -z "$line" ] || searched+=("$line")
done < <(security list-keychains -d user)
security list-keychains -d user -s "$keychain" ${searched[@]+"${searched[@]}"}
listed=1

# ---- The two identities: one of each, both of the team.
one_identity() {
  # $1 the kind, the rest the command that lists.
  local kind="$1" found
  shift
  found="$("$@" | sed -n "s/^ *[0-9]*) [0-9A-F]* \"\\($kind: .*\\)\"\$/\\1/p" | sort -u)"
  [ -n "$found" ] || fail "the keychain holds no valid \"$kind\" identity. The .p12 needs the certificate, its key and Apple's intermediate certificate."
  [ "$(wc -l <<<"$found" | tr -d ' ')" = 1 ] || fail "the keychain holds more than one \"$kind\" identity."
  [[ "$found" == *"($APPLE_TEAM_ID)" ]] || fail "the \"$kind\" identity is not of team $APPLE_TEAM_ID."
  printf '%s' "$found"
}
app_identity="$(one_identity "Developer ID Application" security find-identity -v -p codesigning "$keychain")"
install_identity="$(one_identity "Developer ID Installer" security find-identity -v "$keychain")"
echo "release-mac: signs as: $app_identity"
echo "release-mac: the installer signs as: $install_identity"

# ---- The notary service's key, as a profile in the same keychain.
printf '%s' "$APPLE_NOTARY_KEY_P8_BASE64" | base64 --decode >"$work/notary.p8"
xcrun notarytool store-credentials "$profile" --key "$work/notary.p8" \
  --key-id "$APPLE_NOTARY_KEY_ID" --issuer "$APPLE_NOTARY_ISSUER_ID" \
  --keychain "$keychain" >/dev/null ||
  fail "the notary service refused the key. Check the key, its id and the issuer id."
rm -f "$work/notary.p8"

# ---- Build, sign, pack, notarize, staple.
SIGN_APP_IDENTITY="$app_identity" SIGN_INSTALL_IDENTITY="$install_identity" \
  SIGN_KEYCHAIN="$keychain" NOTARY_PROFILE="$profile" PACK_MAC_OUT="$out" \
  bash scripts/pack-mac.sh

# ---- The checks. Each one stops the release.
only() {
  # The one file in the output folder that matches.
  local found
  found="$(find "$out" -maxdepth 1 -type f -name "$1" | LC_ALL=C sort)"
  [ -n "$found" ] || fail "no $1 in the output folder."
  [ "$(wc -l <<<"$found" | tr -d ' ')" = 1 ] || fail "more than one $1 in the output folder."
  printf '%s' "$found"
}
pkg="$(only '*.pkg')"
portable="$(only '*-Portable.zip')"
only "*-$version-osx-full.nupkg" >/dev/null
only 'releases.osx.json' >/dev/null

ditto -x -k "$portable" "$work/portable"
packed="$(find "$work/portable" -maxdepth 1 -name '*.app' | LC_ALL=C sort)"
[ -n "$packed" ] && [ "$(wc -l <<<"$packed" | tr -d ' ')" = 1 ] || fail "the portable package does not hold one app."
helper="$packed/Contents/Helpers/626 Labs Agent.app"
updater="$packed/Contents/MacOS/UpdateMac"
[ -d "$helper" ] || fail "no Agent in the packed app."
[ -x "$updater" ] || fail "no update helper in the packed app."

codesign --verify --deep --strict --verbose=2 "$packed"
signed_by_us() {
  local signature
  signature="$(codesign -d -vv "$1" 2>&1)"
  [ "$(sed -n 's/^Authority=//p' <<<"$signature" | head -1)" = "$app_identity" ] ||
    fail "$1 is not signed by $app_identity."
  grep -Eq 'flags=0x[0-9a-f]+\([a-z,-]*runtime' <<<"$signature" || fail "$1 is not under the hardened runtime."
  grep -q '^Timestamp=' <<<"$signature" || fail "$1 has no time stamp from Apple."
  grep -q "^TeamIdentifier=$APPLE_TEAM_ID\$" <<<"$signature" || fail "$1 is not of team $APPLE_TEAM_ID."
}
for code in "$packed" "$helper" "$updater" "$packed/Contents/MacOS/terminal" "$helper/Contents/MacOS/agent"; do
  signed_by_us "$code"
done
# The pipe of both programs holds its peer to this team. A release never has
# the Unix socket (docs/mac-parity.md).
# Each program also prints the two rules that the pipe holds its peers to.
# Both programs must print the same, each signed program must meet its own
# rule, and neither may meet the other's.
rules=
for code in "$packed/Contents/MacOS/terminal" "$helper/Contents/MacOS/agent"; do
  said="$("$code" --pipe-trust </dev/null 2>/dev/null)" || fail "$code did not answer --pipe-trust."
  [ "${said%%$'\n'*}" = "pipe trust: xpc, team $APPLE_TEAM_ID" ] ||
    fail "$code says '${said%%$'\n'*}': its pipe does not hold the peer to team $APPLE_TEAM_ID."
  [ -z "$rules" ] || [ "$said" = "$rules" ] || fail "the Terminal and the Agent do not print the same pipe rules."
  rules="$said"
done
agent_rule="$(sed -n 's/^agent //p' <<<"$rules")"
terminal_rule="$(sed -n 's/^terminal //p' <<<"$rules")"
[ -n "$agent_rule" ] && [ -n "$terminal_rule" ] || fail "the programs print no pipe rules."
meets() {
  codesign --verify --strict -R="$2" "$1" 2>/dev/null
}
meets "$helper/Contents/MacOS/agent" "$agent_rule" || fail "the signed Agent does not meet the rule that the Terminal holds it to: $agent_rule"
meets "$packed/Contents/MacOS/terminal" "$terminal_rule" || fail "the signed Terminal does not meet the rule that the Agent holds it to: $terminal_rule"
! meets "$packed/Contents/MacOS/terminal" "$agent_rule" || fail "the Terminal meets the Agent's rule."
! meets "$helper/Contents/MacOS/agent" "$terminal_rule" || fail "the Agent meets the Terminal's rule."
! meets "$updater" "$agent_rule" || fail "the update helper meets the Agent's rule."
! meets "$updater" "$terminal_rule" || fail "the update helper meets the Terminal's rule."
echo "release-mac: pipe trust: xpc, team $APPLE_TEAM_ID; the signed programs meet their rules."
# vpk signs the outer app again. The files in packaging/mac have no key, so no
# signature may hold an entitlement.
for code in "$packed" "$helper"; do
  if codesign -d --entitlements - --xml "$code" 2>/dev/null | grep -q '<key>'; then
    fail "the signature of $code holds an entitlement."
  fi
done

# Gatekeeper, as on a person's Mac after a download.
echo "release-mac: $(spctl --status 2>&1 || true)"
accepted() {
  # $1 the kind of check, $2 the file.
  local said
  said="$(spctl -a -vv -t "$1" "$2" 2>&1)" || fail "Gatekeeper refuses $2: $said"
  echo "release-mac: $said"
  grep -q 'source=Notarized Developer ID' <<<"$said" || fail "$2 is not notarized: $said"
}
accepted exec "$packed"
accepted install "$pkg"
xcrun stapler validate "$packed" || fail "the app has no stapled ticket."
xcrun stapler validate "$pkg" || fail "the .pkg has no stapled ticket."
pkgutil --check-signature "$pkg" | grep -qF "$install_identity" ||
  fail "the .pkg is not signed by $install_identity."

echo "release-mac: signed, notarized, stapled and checked: $out"
ls -l "$out"
