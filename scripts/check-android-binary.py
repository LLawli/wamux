#!/usr/bin/env python3
"""#277: fail unless an ELF binary is one Android's loader can start.

Usage: scripts/check-android-binary.py <binary> <aarch64|arm>

Why: the Termux artifacts ship the aarch64-linux-android and the
armv7-linux-androideabi binaries (#293), and the arch says which pair of ELF
machine and loader to demand. A static musl binary starts there but cannot
resolve names (no /etc/resolv.conf), a glibc one has no loader on Android, and
one that picked up libc++_shared.so dies at exec because nothing ships that
library. Android carries libc.so, libm.so and libdl.so (in /system/lib64, or
/system/lib on 32-bit) and nothing else a Rust binary needs, so those are the
only DT_NEEDED entries allowed. Stdlib only, like check-static-binary.py.
"""
import sys
from dataclasses import dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent / "lib"))
from elf_dynamic import NotElf, interpreter, machine, needed_libraries, read_segments  # noqa: E402


@dataclass(frozen=True)
class Abi:
    name: str
    machine: int
    loader: str


# The loader is the 32-bit one on arm: linker64 would be a 64-bit process.
ABIS = {
    "aarch64": Abi("aarch64", 0xB7, "/system/bin/linker64"),  # EM_AARCH64
    "arm": Abi("arm", 0x28, "/system/bin/linker"),  # EM_ARM
}
USAGE = "usage: check-android-binary.py <binary> <aarch64|arm>"
SYSTEM_LIBRARIES = {"libc.so", "libm.so", "libdl.so"}


def findings_for(data: bytes, abi: Abi) -> list[str]:
    """Every reason `data` would not start on Android for `abi`, empty when it would."""
    segments = read_segments(data)
    found = [] if machine(data) == abi.machine else [f"not {abi.name}"]
    found += interpreter_findings(interpreter(data, segments), abi.loader)
    return found + [
        f"needs {name}"
        for name in needed_libraries(data, segments)
        if name not in SYSTEM_LIBRARIES
    ]


def interpreter_findings(found: str | None, loader: str) -> list[str]:
    if found is None:
        return [f"no interpreter (Android needs {loader})"]
    if found != loader:
        return [f"interpreter is {found}, Android needs {loader}"]
    return []


def main(argv: list[str]) -> int:
    if len(argv) != 2 or argv[1] not in ABIS:
        print(USAGE, file=sys.stderr)
        if len(argv) == 2:
            print(f"unknown arch '{argv[1]}'", file=sys.stderr)
        return 2
    path = Path(argv[0])
    try:
        found = findings_for(path.read_bytes(), ABIS[argv[1]])
    except (OSError, NotElf) as error:
        print(f"{path}: {error}", file=sys.stderr)
        return 1
    for reason in found:
        print(f"{path}: {reason}", file=sys.stderr)
    if found:
        return 1
    print(f"android ok: {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
