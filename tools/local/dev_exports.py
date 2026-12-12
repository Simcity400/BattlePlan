"""The dev dylibs' exported symbols, against the 65,535 a Windows DLL can export (ADR 1416).

    python tools/local/dev_exports.py [FOLDER]      each dev dylib's count and crates; exit 1 above the threshold

A dev-app build that links fails with "too many exported symbols" once one dylib passes the limit; the tools read the
built dylibs after every dev-app build and stop above THRESHOLD of it, while there is still room to move a crate."""

import struct
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LIMIT = 65_535
THRESHOLD = 0.8


def export_count(path):
    """The number of entries in a PE file's export address table, or 0 when it exports nothing."""
    with open(path, "rb") as file:
        def at(offset, size):
            file.seek(offset)
            data = file.read(size)
            if len(data) != size:
                raise ValueError(f"{path}: cut short at byte {offset}")
            return data

        if at(0, 2) != b"MZ":
            raise ValueError(f"{path}: not a PE file")
        pe = struct.unpack("<I", at(0x3C, 4))[0]
        if at(pe, 4) != b"PE\0\0":
            raise ValueError(f"{path}: not a PE file")
        sections, optional_size = struct.unpack("<H12xH", at(pe + 6, 16))
        optional = pe + 24
        magic = struct.unpack("<H", at(optional, 2))[0]
        directories = {0x10B: 96, 0x20B: 112}.get(magic)
        if directories is None:
            raise ValueError(f"{path}: unknown optional header {magic:#x}")
        rva, size = struct.unpack("<II", at(optional + directories, 8))
        if not rva or not size:
            return 0
        table = optional + optional_size
        for index in range(sections):
            virtual_size, address, raw_size, raw = struct.unpack("<IIII", at(table + index * 40 + 8, 16))
            if address <= rva < address + max(virtual_size, raw_size):
                return struct.unpack("<I", at(raw + rva - address + 20, 4))[0]
        raise ValueError(f"{path}: the export directory lies in no section")


def dylibs(root=ROOT):
    """Each dev dylib's file stem and crates (the packages its link feature turns on), the lowest dylib first."""
    below, crates = {}, {}
    for manifest_path in sorted((root / "crates").glob("dev-dylib-*/Cargo.toml")):
        name = manifest_path.parent.name
        link = tomllib.loads(manifest_path.read_text(encoding="utf-8")).get("features", {}).get("link", [])
        below[name] = [entry.split("/")[0] for entry in link if entry.startswith("dev-dylib-")]
        crates[name] = [entry[4:] for entry in link if entry.startswith("dep:")]
    ordered = []
    while len(ordered) < len(below):
        ready = [name for name in below if name not in ordered and all(lower in ordered for lower in below[name])]
        if not ready:
            raise ValueError(f"the dev dylibs link in a cycle: {sorted(set(below) - set(ordered))}")
        ordered += ready
    return [(name.replace("-", "_"), crates[name]) for name in ordered]


def report(folder, root=ROOT, threshold=THRESHOLD):
    """One line per dev dylib with its export count and crates, and whether every built one is within the threshold."""
    lines, within = [], True
    for stem, crates in dylibs(root):
        path = Path(folder) / f"{stem}.dll"
        if not path.is_file():
            lines.append(f"{stem}: not built")
            continue
        count = export_count(path)
        over = count > threshold * LIMIT
        within = within and not over
        lines.append(f"{stem}: {count:,} exports, {100 * count / LIMIT:.1f}% of {LIMIT:,}{', above ' + format(threshold, '.0%') if over else ''}"
                     f" ({', '.join(crates)})")
    return lines, within


def check(folder, root=ROOT, threshold=THRESHOLD, out=sys.stdout):
    """Prints the report and returns True when every built dev dylib is within the threshold. Only a Windows DLL has the
    limit, so elsewhere it reads nothing."""
    if sys.platform != "win32":
        return True
    lines, within = report(folder, root, threshold)
    print("dev dylib exports:\n  " + "\n  ".join(lines), file=out)
    if not within:
        print(f"A dev dylib exports more than {threshold:.0%} of the {LIMIT:,} a DLL can: move a crate to a dylib with room "
              "or split the dylib (ADR 1416) before its link fails.", file=out)
    return within


if __name__ == "__main__":
    sys.exit(0 if check(Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "target" / "dev-app") else 1)
