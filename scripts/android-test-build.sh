#!/usr/bin/env bash
# #300: build the wamux test executables for an Android target, on the runner
# that has the NDK, and pack them for a runner that can run them.
#
# Usage: scripts/android-test-build.sh <rust target> <outdir>
#
# Why: the NDK ships no linux-arm64 host toolchain, so the build stays on x86,
# while the tests run on an arm64 runner (scripts/run-android-tests.py). The
# tarball keeps repo-relative paths: the tests compile in absolute paths
# (CARGO_MANIFEST_DIR, CARGO_BIN_EXE_wamux), so unpacking it in the same
# checkout path on the other runner puts every file where the tests look.
#
# Writes <outdir>/android-tests-<target>.tar.gz with the test executables, the
# wamux binary they spawn, and android-tests.tsv (suite TAB path, one row per
# executable; suite is the test target name, `lib`, or `bin:<name>`).
set -euo pipefail

if [[ $# -ne 2 ]]; then
  echo "usage: scripts/android-test-build.sh <rust target> <outdir>" >&2
  exit 2
fi
target="$1"
outdir="$(realpath -m "$2")"  # before the cd below, so a relative path means the caller's

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
# shellcheck source=scripts/android-env.sh
source scripts/android-env.sh
use_android_ndk "$target"

# Cargo's JSON on stdout, its own diagnostics stay on stderr. Kept in a file so
# a cargo failure stops the script instead of being hidden by a pipe.
messages="$(mktemp)"
trap 'rm -f "$messages"' EXIT
if ! cargo test --locked -p wamux --target "$target" --features termux,stress \
  --no-run --message-format=json >"$messages"; then
  echo "ERROR: cargo test --no-run failed for $target" >&2
  exit 1
fi

# The executable path comes from cargo: this cargo puts it under
# target/<t>/debug/build/wamux/<hash>/out/, not deps/, so it cannot be guessed.
mkdir -p "$outdir"
manifest="$outdir/android-tests.tsv"
jq -r --arg root "$root/" '
  select(.reason == "compiler-artifact" and .profile.test == true and .executable != null)
  | (if .target.kind[0] == "lib" then "lib"
     elif .target.kind[0] == "bin" then "bin:" + .target.name
     else .target.name end) + "\t" + (.executable | ltrimstr($root))
' "$messages" >"$manifest"

if [[ ! -s "$manifest" ]]; then
  echo "ERROR: cargo reported no test executable for $target" >&2
  exit 1
fi

# The manifest goes in at the archive's root, next to target/, so unpacking in
# the checkout leaves android-tests.tsv where the run step reads it.
archive="$outdir/android-tests-$target.tar.gz"
mapfile -t paths < <(cut -f2 "$manifest")
tar czf "$archive" "${paths[@]}" "target/$target/debug/wamux" -C "$outdir" android-tests.tsv
echo "$(wc -l <"$manifest") test executables packed in $archive"
