"""Read the dynamic-linking facts of a little-endian ELF32 or ELF64 binary: its
program headers, its PT_INTERP and its DT_NEEDED names.

Shared by scripts/check-static-binary.py and scripts/check-android-binary.py so
the release gates parse an ELF one way. Stdlib only: the release runner needs no
`file` or `readelf`.
"""
import struct
from dataclasses import dataclass

ELF_MAGIC = b"\x7fELF"
ELFCLASS32, ELFCLASS64, ELFDATA2LSB = 1, 2, 1
PT_LOAD, PT_DYNAMIC, PT_INTERP = 1, 2, 3
DT_NULL, DT_NEEDED, DT_STRTAB = 0, 1, 5

Segment = tuple[int, int, int, int]  # type, file offset, vaddr, file size


@dataclass(frozen=True)
class Layout:
    """The field offsets and record shapes that differ between ELF32 and ELF64."""

    ehdr_size: int
    phoff_at: int  # e_phoff
    phentsize_at: int  # e_phentsize, followed by e_phnum
    phoff: struct.Struct
    phdr: struct.Struct
    dyn: struct.Struct
    # indexes of type, offset, vaddr, filesz inside a program header row
    fields: tuple[int, int, int, int]


LAYOUTS = {
    # type, flags, offset, vaddr, paddr, filesz, memsz, align
    ELFCLASS64: Layout(64, 32, 54, struct.Struct("<Q"), struct.Struct("<IIQQQQQQ"),
                       struct.Struct("<qQ"), (0, 2, 3, 5)),
    # type, offset, vaddr, paddr, filesz, memsz, flags, align
    ELFCLASS32: Layout(52, 28, 42, struct.Struct("<I"), struct.Struct("<IIIIIIII"),
                       struct.Struct("<iI"), (0, 1, 2, 4)),
}


class NotElf(Exception):
    """The file is not an ELF this parser can read; the message says why."""


def layout_of(data: bytes) -> Layout:
    """The layout of a little-endian ELF32 or ELF64, or `NotElf` if it is neither."""
    if data[:4] != ELF_MAGIC:
        raise NotElf("not an ELF file")
    layout = LAYOUTS.get(data[4]) if len(data) > 5 else None
    if layout is None or data[5] != ELFDATA2LSB or len(data) < layout.ehdr_size:
        raise NotElf("not an ELF file of class 32 or 64, little endian")
    return layout


def read_segments(data: bytes) -> list[Segment]:
    """Program headers of a little-endian ELF32 or ELF64, or `NotElf` if it is not one."""
    layout = layout_of(data)
    phoff, = layout.phoff.unpack_from(data, layout.phoff_at)
    phentsize, phnum = struct.unpack_from("<HH", data, layout.phentsize_at)
    if phentsize != layout.phdr.size or phoff + phnum * phentsize > len(data):
        raise NotElf("not an ELF file with a readable program header table")
    pick = layout.fields
    rows = (layout.phdr.unpack_from(data, phoff + i * phentsize) for i in range(phnum))
    return [tuple(row[i] for i in pick) for row in rows]  # type: ignore[misc]


def vaddr_to_offset(segments: list[Segment], vaddr: int) -> int:
    """File offset of `vaddr`, through the PT_LOAD segment that maps it."""
    for kind, offset, base, filesz in segments:
        if kind == PT_LOAD and base <= vaddr < base + filesz:
            return offset + vaddr - base
    raise NotElf(f"dynamic section points at unmapped address {vaddr:#x}")


def dynamic_entries(data: bytes, segment: Segment, dyn: struct.Struct) -> list[tuple[int, int]]:
    """(tag, value) pairs of a PT_DYNAMIC segment, up to DT_NULL."""
    _, offset, _, filesz = segment
    entries: list[tuple[int, int]] = []
    for at in range(offset, min(offset + filesz, len(data)) - dyn.size + 1, dyn.size):
        tag, value = dyn.unpack_from(data, at)
        if tag == DT_NULL:
            break
        entries.append((tag, value))
    return entries


def c_string(data: bytes, at: int) -> str:
    end = data.find(b"\0", at)
    return data[at : end if end >= 0 else len(data)].decode("utf-8", "replace")


def needed_libraries(data: bytes, segments: list[Segment]) -> list[str]:
    """Names of the DT_NEEDED entries of every PT_DYNAMIC segment."""
    names: list[str] = []
    for segment in (s for s in segments if s[0] == PT_DYNAMIC):
        entries = dynamic_entries(data, segment, layout_of(data).dyn)
        wanted = [value for tag, value in entries if tag == DT_NEEDED]
        strtab = next((value for tag, value in entries if tag == DT_STRTAB), None)
        if wanted and strtab is None:
            raise NotElf("dynamic section has DT_NEEDED but no DT_STRTAB")
        base = vaddr_to_offset(segments, strtab) if wanted else 0
        names += [c_string(data, base + index) for index in wanted]
    return names


def interpreter(data: bytes, segments: list[Segment]) -> str | None:
    """The PT_INTERP path, or None when the binary names no loader."""
    for kind, offset, _, _ in segments:
        if kind == PT_INTERP:
            return c_string(data, offset)
    return None


def machine(data: bytes) -> int:
    """e_machine of an ELF already accepted by `read_segments` (same offset in both classes)."""
    value, = struct.unpack_from("<H", data, 18)
    return value
