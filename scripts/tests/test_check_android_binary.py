"""#277, #293: scripts/check-android-binary.py fails the release when the
Android binary it is about to ship would not start in Termux.

A binary Android runs is a PIE that the system loader maps, and that names only
the libraries every Android since API 24 carries: libc.so, libm.so and libdl.so.
The loader depends on the arch: an aarch64 binary is mapped by
/system/bin/linker64, a 32-bit ARM one (armeabi-v7a, Termux arch `arm`) by
/system/bin/linker, so the check takes the arch and requires that pair. A static
musl binary starts but cannot resolve names (no /etc/resolv.conf, measured on
Android 16), a glibc one has no loader there, and one that picked up
libc++_shared.so dies at exec because nothing ships that library. The ELFs here
are built by hand, little endian ELF64 or ELF32, with one PT_LOAD mapping the
whole file at vaddr 0, so a virtual address in .dynamic equals its file offset.

Run: python3 -m unittest discover -s scripts/tests -v
Needs nothing but the checkout; no cargo, no network.
"""
import struct
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
CHECK = REPO / "scripts" / "check-android-binary.py"

EHDR_SIZE, EHDR32_SIZE = 64, 52
PHDR_SIZE, PHDR32_SIZE = 56, 32
PT_LOAD, PT_DYNAMIC, PT_INTERP = 1, 2, 3
DT_NULL, DT_NEEDED, DT_STRTAB = 0, 1, 5
ET_DYN = 3
EM_386, EM_ARM, EM_X86_64, EM_AARCH64 = 0x03, 0x28, 0x3E, 0xB7
BIONIC = "/system/bin/linker64"
BIONIC32 = "/system/bin/linker"
GLIBC_AARCH64 = "/lib/ld-linux-aarch64.so.1"
SYSTEM_LIBS = ["libdl.so", "libm.so", "libc.so"]


def elf(machine=EM_AARCH64, interp=BIONIC, needed=SYSTEM_LIBS):
    """An ELF64 for `machine` with a PT_LOAD, a PT_INTERP naming `interp`
    (none when None) and a PT_DYNAMIC listing `needed` (none when None)."""
    return build_elf(machine, interp, needed, wide=True)


def elf32(machine=EM_ARM, interp=BIONIC32, needed=SYSTEM_LIBS):
    """The same layout as `elf`, as a little endian ELF32."""
    return build_elf(machine, interp, needed, wide=False)


def build_elf(machine, interp, needed, wide):
    ehdr_size = EHDR_SIZE if wide else EHDR32_SIZE
    phdr_size = PHDR_SIZE if wide else PHDR32_SIZE
    phnum = 1 + (interp is not None) + (needed is not None)
    body_at = ehdr_size + phnum * phdr_size
    body = b""
    headers = []
    if interp is not None:
        path = interp.encode() + b"\0"
        headers.append((PT_INTERP, body_at + len(body), len(path)))
        body += path
    if needed is not None:
        strtab = b"\0" + b"".join(name.encode() + b"\0" for name in needed)
        strtab_at = body_at + len(body)
        body += strtab
        entries = []
        offset = 1
        for name in needed:
            entries.append((DT_NEEDED, offset))
            offset += len(name) + 1
        entries += [(DT_STRTAB, strtab_at), (DT_NULL, 0)]
        dyn = "<qQ" if wide else "<iI"
        table = b"".join(struct.pack(dyn, tag, value) for tag, value in entries)
        headers.append((PT_DYNAMIC, body_at + len(body), len(table)))
        body += table
    size = body_at + len(body)
    if wide:
        phdrs = struct.pack("<IIQQQQQQ", PT_LOAD, 5, 0, 0, 0, size, size, 0x1000)
        for kind, offset, length in headers:
            phdrs += struct.pack("<IIQQQQQQ", kind, 4, offset, offset, offset, length, length, 8)
        ident = b"\x7fELF" + bytes([2, 1, 1, 0]) + bytes(8)
        ehdr = ident + struct.pack(
            "<HHIQQQIHHHHHH",
            ET_DYN, machine, 1, 0, EHDR_SIZE, 0, 0,
            EHDR_SIZE, PHDR_SIZE, phnum, 64, 0, 0,
        )
        return ehdr + phdrs + body
    # ELF32 program header order differs: type, offset, vaddr, paddr, filesz,
    # memsz, flags, align.
    phdrs = struct.pack("<IIIIIIII", PT_LOAD, 0, 0, 0, size, size, 5, 0x1000)
    for kind, offset, length in headers:
        phdrs += struct.pack("<IIIIIIII", kind, offset, offset, offset, length, length, 4, 4)
    ident = b"\x7fELF" + bytes([1, 1, 1, 0]) + bytes(8)
    ehdr = ident + struct.pack(
        "<HHIIIIIHHHHHH",
        ET_DYN, machine, 1, 0, EHDR32_SIZE, 0, 0x5000000,
        EHDR32_SIZE, PHDR32_SIZE, phnum, 40, 0, 0,
    )
    return ehdr + phdrs + body


class CheckAndroidBinary(unittest.TestCase):
    def check_bytes(self, data, *arch):
        """Runs the check on `data`; `arch` is the argument list after the
        binary, `aarch64` when none is given."""
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "wamux"
            path.write_bytes(data)
            return subprocess.run(
                [str(CHECK), str(path), *(arch or ("aarch64",))],
                capture_output=True,
                text=True,
                check=False,
            )

    def assert_rejected(self, result, *needles):
        """Exit 1 by verdict, not by crash: an uncaught exception also exits 1."""
        output = result.stdout + result.stderr
        self.assertEqual(result.returncode, 1, output)
        self.assertNotIn("Traceback", output)
        self.assertNotIn("android ok", output)
        for needle in needles:
            self.assertIn(needle, output)

    def test_bionic_aarch64_with_system_libraries_passes(self):
        result = self.check_bytes(elf())
        output = result.stdout + result.stderr
        self.assertEqual(result.returncode, 0, output)
        self.assertIn("android ok", output)

    def test_a_subset_of_the_system_libraries_passes(self):
        result = self.check_bytes(elf(needed=["libc.so"]))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_x86_64_machine_fails(self):
        self.assert_rejected(self.check_bytes(elf(machine=EM_X86_64)), "not aarch64")

    def test_static_binary_fails(self):
        self.assert_rejected(
            self.check_bytes(elf(interp=None, needed=None)),
            "no interpreter",
        )

    def test_glibc_interpreter_fails(self):
        self.assert_rejected(
            self.check_bytes(elf(interp=GLIBC_AARCH64)),
            GLIBC_AARCH64,
            BIONIC,
        )

    def test_a_library_android_does_not_ship_fails(self):
        self.assert_rejected(
            self.check_bytes(elf(needed=["libc.so", "libc++_shared.so"])),
            "needs libc++_shared.so",
        )

    def test_not_an_elf_fails(self):
        self.assert_rejected(self.check_bytes(b"#!/bin/sh\necho hi\n"), "not an ELF")

    def test_bionic_arm_with_system_libraries_passes(self):
        result = self.check_bytes(elf32(), "arm")
        output = result.stdout + result.stderr
        self.assertEqual(result.returncode, 0, output)
        self.assertIn("android ok", output)

    def test_arm_binary_checked_as_aarch64_fails(self):
        self.assert_rejected(self.check_bytes(elf32(), "aarch64"), "not aarch64")

    def test_aarch64_binary_checked_as_arm_fails(self):
        self.assert_rejected(self.check_bytes(elf(), "arm"), "not arm")

    def test_x86_elf32_checked_as_arm_fails(self):
        self.assert_rejected(self.check_bytes(elf32(machine=EM_386), "arm"), "not arm")

    # Each arch has its own loader: linker64 cannot map a 32-bit binary.
    def test_arm_with_the_64_bit_loader_fails(self):
        self.assert_rejected(
            self.check_bytes(elf32(interp=BIONIC), "arm"),
            BIONIC,
            BIONIC32,
        )

    def test_aarch64_with_the_32_bit_loader_fails(self):
        self.assert_rejected(
            self.check_bytes(elf(interp=BIONIC32), "aarch64"),
            f"Android needs {BIONIC}",
        )

    def test_arm_library_android_does_not_ship_fails(self):
        self.assert_rejected(
            self.check_bytes(elf32(needed=["libc.so", "libc++_shared.so"]), "arm"),
            "needs libc++_shared.so",
        )

    def test_static_arm_binary_fails(self):
        self.assert_rejected(
            self.check_bytes(elf32(interp=None, needed=None), "arm"),
            "no interpreter",
        )

    def test_a_missing_arch_is_a_usage_error(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "wamux"
            path.write_bytes(elf())
            result = subprocess.run(
                [str(CHECK), str(path)], capture_output=True, text=True, check=False
            )
        output = result.stdout + result.stderr
        self.assertEqual(result.returncode, 2, output)
        self.assertNotIn("android ok", output)
        self.assertIn("usage", output)

    def test_an_unknown_arch_is_a_usage_error(self):
        result = self.check_bytes(elf(), "x86_64")
        output = result.stdout + result.stderr
        self.assertEqual(result.returncode, 2, output)
        self.assertNotIn("Traceback", output)
        self.assertNotIn("android ok", output)
        self.assertIn("x86_64", output)


if __name__ == "__main__":
    unittest.main()
