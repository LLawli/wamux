# shellcheck shell=bash
# Source this to build for an Android target with the Android NDK (#277, #293).
#
# One place for the NDK wiring, so the release and the CI job build the same
# way: cc-rs (SQLite, mimalloc) and cargo's linker both need the NDK's clang,
# and rustc cannot find it on its own. API 24 is the oldest Android the binary
# targets (bionic has everything the daemon calls from there on).
#
# The NDK is found through the variable the environment already sets: GitHub's
# ubuntu images export ANDROID_NDK_LATEST_HOME, Android Studio and most
# toolchains use ANDROID_NDK_HOME or ANDROID_NDK_ROOT.
#
# Exports: ANDROID_NDK_BIN (the NDK's llvm bin directory), CC_/AR_ for the
# target, the cargo linker, and ANDROID_LLVM_STRIP (the host `strip` does not
# understand ARM ELF).

ANDROID_API_LEVEL=24

find_android_ndk() {
  local candidate
  for candidate in "${ANDROID_NDK_HOME:-}" "${ANDROID_NDK_LATEST_HOME:-}" "${ANDROID_NDK_ROOT:-}"; do
    if [[ -n "$candidate" && -d "$candidate/toolchains/llvm/prebuilt" ]]; then
      echo "$candidate"
      return 0
    fi
  done
  echo "ERROR: no Android NDK found: set ANDROID_NDK_HOME (or ANDROID_NDK_LATEST_HOME, ANDROID_NDK_ROOT) to a directory with toolchains/llvm/prebuilt" >&2
  return 1
}

# The NDK's clang prefix for a rust target. They differ for 32-bit ARM: the rust
# triple says `armv7`, the NDK's clang says `armv7a`.
ndk_clang_prefix() {
  case "$1" in
    aarch64-linux-android) echo "aarch64-linux-android" ;;
    armv7-linux-androideabi) echo "armv7a-linux-androideabi" ;;
    *)
      echo "ERROR: unsupported Android target '$1' (aarch64-linux-android or armv7-linux-androideabi)" >&2
      return 1
      ;;
  esac
}

# use_android_ndk <rust target>
use_android_ndk() {
  local target="${1:?usage: use_android_ndk <aarch64-linux-android|armv7-linux-androideabi>}"
  local ndk bin prefix clang env_name
  prefix=$(ndk_clang_prefix "$target") || return 1
  ndk=$(find_android_ndk) || return 1
  bin=$(echo "$ndk"/toolchains/llvm/prebuilt/*/bin)
  clang="$bin/${prefix}${ANDROID_API_LEVEL}-clang"
  if [[ ! -x "$clang" ]]; then
    echo "ERROR: $bin has no ${prefix}${ANDROID_API_LEVEL}-clang: the NDK at $ndk is too old or damaged" >&2
    return 1
  fi
  # cc-rs and cargo name their variables after the triple with `-` as `_`.
  env_name="${target//-/_}"
  export ANDROID_NDK_BIN="$bin"
  export "CC_${env_name}=$clang"
  export "AR_${env_name}=$bin/llvm-ar"
  export "CARGO_TARGET_${env_name^^}_LINKER=$clang"
  export ANDROID_LLVM_STRIP="$bin/llvm-strip"
}
