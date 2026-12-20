"""Incremental MSVC link for the local release desktop executable (ADR 1416)."""
import ctypes
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[2]


def rust_objects(archive):
    """Read the COFF archive rustc emits. Leave archives with native members to the linker."""
    with archive.open("rb") as stream:
        if stream.read(8) != b"!<arch>\n":
            raise ValueError("expected a COFF archive")
        names = b""
        while header := stream.read(60):
            if len(header) != 60 or header[58:] != b"\x60\n":
                raise ValueError("invalid archive member")
            name = header[:16].rstrip()
            size = int(header[48:58])
            if size < 0:
                raise ValueError("invalid archive member size")
            if name in (b"/", b"lib.rmeta/", b"lib.rmeta-link/"):
                stream.seek(size + size % 2, os.SEEK_CUR)
                continue
            data = stream.read(size)
            if len(data) != size:
                raise ValueError("truncated archive member")
            if size % 2:
                stream.read(1)
            if name == b"//":
                names = data
                continue
            if not name.startswith(b"/") or not name[1:].isdigit():
                raise ValueError("unknown member name")
            offset = int(name[1:])
            end = names.index(b"\0", offset)
            if not names[offset:end].endswith(b".rcgu.o"):
                raise ValueError("native member")
            yield data


def write_changed(path, data):
    """LINK invalidates a module on timestamp alone. Preserve untouched object files."""
    if not path.is_file() or path.read_bytes() != data:
        path.write_bytes(data)


def archive_stamp(archive):
    info = archive.stat()
    return [info.st_dev, info.st_ino, info.st_mtime_ns, info.st_size]


def expand(archive, folder, cached, entry, *, single_change, keep_idle):
    """Expand an isolated edit immediately. Wait for a repeat on a broad rebuild."""
    name = archive.stem
    if cached is None or "changed" not in cached:
        count = 0
    elif not entry["changed"]:
        count = cached["count"] if cached["changed"] or keep_idle else 0
        if not isinstance(count, int) or count < 0:
            raise ValueError("invalid object count")
    elif not single_change and not cached["count"] and not cached["changed"]:
        count = 0
    else:
        try:
            objects = list(rust_objects(archive))
        except ValueError:
            objects = []
        count = len(objects)
        for index, data in enumerate(objects):
            write_changed(folder / f"{name}-{index}.obj", data)
    entry["count"] = count
    if not count:
        return [archive]
    entry["edited_alone"] = cached.get("edited_alone", False) or (single_change and entry["changed"])
    return [f"{name}-{index}.obj" for index in range(count)]


def prepare(arguments, folder):
    index = folder / "inputs.json"
    pending = folder / "inputs.pending"
    previous = {}
    if index.exists():
        index.replace(pending)
        previous = json.loads(pending.read_bytes())
        if not isinstance(previous, dict):
            raise ValueError("invalid link input cache")
    current = {}
    workspace = {crate.name.replace("-", "_") for crate in (ROOT / "crates").iterdir()}
    paths = [Path(arg) for arg in arguments]
    for path in paths:
        if path.suffix != ".rlib" or path.stem.removeprefix("lib").partition("-")[0] not in workspace:
            continue
        if path.stem in current:
            raise ValueError("duplicate Rust library name")
        stamp = archive_stamp(path)
        cached = previous.get(path.stem)
        current[path.stem] = {"stamp": stamp, "changed": cached is not None and cached["stamp"] != stamp}
    changed = {name for name, entry in current.items() if entry["changed"]}
    expanded = {name for name in current if name in previous and previous[name]["count"]}
    keep_isolated = not changed and all(previous[name].get("edited_alone") for name in expanded)
    keep_idle = keep_isolated or len(expanded - changed) == 1
    objects = set()
    result = []
    for arg, path in zip(arguments, paths):
        lower = arg.lower()
        if lower in {"/debug", "/opt:ref,icf", "/brepro"} or lower.startswith("/natvis:"):
            continue
        if lower.startswith("/out:"):
            result.append(f"/OUT:{folder / 'battleplan.exe'}")
            continue
        if lower.startswith("/libpath:") and not Path(arg[9:]).is_absolute():
            raise ValueError("relative library path")
        if not arg.startswith("/") and not path.is_absolute() and not (path.name == arg and lower.endswith(".lib")):
            raise ValueError("relative link input")
        if path.name == "symbols.o" or path.name.endswith(".rcgu.o"):
            obj = folder / (path.stem + ".obj")
            if obj.name.lower() in objects:
                raise ValueError("duplicate Rust object name")
            objects.add(obj.name.lower())
            write_changed(obj, path.read_bytes())
            result.append(obj.name)
        elif path.suffix == ".rlib" and path.stem in current:
            inputs = expand(path, folder, previous.get(path.stem), current[path.stem],
                            single_change=len(changed) == 1, keep_idle=keep_idle)
            result.extend(map(str, inputs))
        else:
            result.append(arg)
    pending.write_text(json.dumps(current), encoding="utf-8")
    pending.replace(index)
    return [*result, "/OPT:NOREF,NOICF", "/INCREMENTAL"]


def incremental(link, response):
    lines = response.read_text(encoding="utf-16").splitlines()
    if any(len(line) < 2 or line[0] != '"' or line[-1] != '"' or '"' in line[1:-1] for line in lines):
        raise ValueError("unrecognised rustc response file")
    arguments = [line[1:-1] for line in lines]
    outputs = [Path(arg[5:]) for arg in arguments if arg.lower().startswith("/out:")]
    if len(outputs) != 1 or not outputs[0].is_absolute() or outputs[0].name != "battleplan.exe" or "/DEBUG:NONE" not in arguments:
        raise ValueError("expected a local release desktop link")
    output = outputs[0]
    folder = output.parent / "incremental-link"
    folder.mkdir(exist_ok=True)
    args = prepare(arguments, folder)
    rsp = folder / "link.rsp"
    rsp.write_text("".join(f'"{arg}"\n' for arg in args), encoding="utf-16")
    result = subprocess.run([link, "@" + str(rsp)], cwd=folder, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if result.returncode:
        (folder / "inputs.json").replace(folder / "inputs.pending")
        raise ValueError(result.stdout.decode(errors="replace")[-1200:])
    for line in result.stdout.splitlines():
        if b"LNK" in line:
            sys.stderr.buffer.write(line + b"\n")
    if not ctypes.windll.kernel32.CopyFileW(str(folder / "battleplan.exe"), str(output), False):
        raise ctypes.WinError()


def main(args):
    link = shutil.which("link.exe")
    if link and len(args) == 1 and args[0].startswith("@"):
        try:
            incremental(link, Path(args[0][1:]))
            return 0
        except (OSError, ValueError, KeyError, TypeError) as error:
            print(f"Incremental link unavailable ({error}). Retrying with lld-link.", file=sys.stderr)
    return subprocess.call(["lld-link.exe", *args])


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
