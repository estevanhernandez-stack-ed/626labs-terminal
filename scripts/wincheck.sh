#!/usr/bin/env bash
# The Windows type check from a Mac: clippy for x86_64-pc-windows-msvc, the
# whole workspace, tests included, with warnings as errors. Run it from any
# folder of the repo.
#
# Nothing is linked and no Windows test runs. The C compiler, the archiver and
# the resource compiler are stand-ins that only make the output files a build
# script expects. Windows CI is still the proof.
#
# The script writes the stand-ins itself and keeps them, with the Windows
# build, under <target>/wincheck/. So the macOS build's lock and output stay
# as they are. It installs nothing.
set -euo pipefail

target=x86_64-pc-windows-msvc
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
export PATH="$HOME/.cargo/bin:$PATH"

installed="$(rustup target list --installed)"
if ! grep -qx "$target" <<<"$installed"; then
  echo "wincheck: the Rust target is not installed. Run: rustup target add $target" >&2
  exit 1
fi

# A build script runs in another folder, so every path here is absolute.
base="${CARGO_TARGET_DIR:-target}"
case "$base" in /*) ;; *) base="$root/$base" ;; esac
stubs="$base/wincheck/stubs"
mkdir -p "$stubs"

cat > "$stubs/stub" <<'STUB'
#!/bin/sh
# Type check only: nothing is linked. Make the output file a build script expects.
prev=""
for a in "$@"; do
  case "$prev" in -o|/fo|-fo) : > "$a" ;; esac
  case "$a" in -out:*) : > "${a#-out:}" ;; *.lib|*.a) [ -e "$a" ] || : > "$a" ;; /fo?*) : > "${a#/fo}" ;; esac
  prev="$a"
done
exit 0
STUB

cat > "$stubs/llvm-rc" <<'STUB'
#!/bin/sh
# Type check only: nothing is linked. Make the output file a build script expects.
case "$*" in *"/?"*) echo "OVERVIEW: Resource Converter"; exit 0 ;; esac
prev=""
for a in "$@"; do
  case "$prev" in -o|/fo|-fo) : > "$a" ;; esac
  case "$a" in -out:*) : > "${a#-out:}" ;; *.lib|*.a) [ -e "$a" ] || : > "$a" ;; /fo?*) : > "${a#/fo}" ;; esac
  prev="$a"
done
exit 0
STUB

cp "$stubs/stub" "$stubs/llvm-lib"
chmod +x "$stubs/stub" "$stubs/llvm-lib" "$stubs/llvm-rc"

# llvm-rc and llvm-lib are found by name, so the stand-ins go first on PATH.
export PATH="$stubs:$PATH"
export CARGO_TARGET_DIR="$base/wincheck/target"
export CC_x86_64_pc_windows_msvc="$stubs/stub"
export CXX_x86_64_pc_windows_msvc="$stubs/stub"
export AR_x86_64_pc_windows_msvc="$stubs/llvm-lib"
cargo clippy --workspace --all-targets --target "$target" -- -D warnings
echo "wincheck: the Windows target type-checks with no warning."
