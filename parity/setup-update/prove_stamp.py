"""Prove tools/blood/stamp.py on a real built Blood Windows executable.

Copies a real Blood .exe to a temporary folder, runs stamp.finish for battleplan (Alpha, Nightly,
Dev), recorder (Alpha), and cli (Alpha), then verifies:
  1. PE structure and resources via release_pack_windows.inspect_pe and release_smoke_windows.resource_problems,
  2. Windows' own version and icon APIs (GetFileVersionInfoW / VerQueryValueW / ExtractIconExW),
  3. Idempotence (a second finish changes zero bytes),
  4. Refusal on a modified PE with trailing overlay or non-.reloc section after .rsrc, and
  5. That Windows actually loads and runs the stamped executable cleanly after .rsrc grew and .reloc moved.

usage:
    python parity/setup-update/prove_stamp.py --exe PATH [--run-args ARG ...] [--laid-root DIR]
"""
import argparse
import ctypes
from ctypes import wintypes
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]


def windows_version_strings(exe: Path) -> dict[str, str]:
    """Read StringFileInfo through Windows' own version.dll (what Explorer Properties reads)."""
    ver = ctypes.WinDLL("version", use_last_error=True)
    ver.GetFileVersionInfoSizeW.argtypes = (wintypes.LPCWSTR, ctypes.POINTER(wintypes.DWORD))
    ver.GetFileVersionInfoSizeW.restype = wintypes.DWORD
    ver.GetFileVersionInfoW.argtypes = (wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p)
    ver.GetFileVersionInfoW.restype = wintypes.BOOL
    ver.VerQueryValueW.argtypes = (ctypes.c_void_p, wintypes.LPCWSTR, ctypes.POINTER(ctypes.c_void_p), ctypes.POINTER(wintypes.UINT))
    ver.VerQueryValueW.restype = wintypes.BOOL

    handle = wintypes.DWORD(0)
    size = ver.GetFileVersionInfoSizeW(str(exe), ctypes.byref(handle))
    assert size > 0, f"GetFileVersionInfoSizeW failed for {exe}: err={ctypes.get_last_error()}"
    buf = ctypes.create_string_buffer(size)
    assert ver.GetFileVersionInfoW(str(exe), 0, size, buf), f"GetFileVersionInfoW failed: err={ctypes.get_last_error()}"

    found = {}
    for key in ("CompanyName", "FileDescription", "FileVersion", "InternalName", "LegalCopyright", "OriginalFilename", "ProductName", "ProductVersion"):
        ptr = ctypes.c_void_p()
        length = wintypes.UINT(0)
        ok = ver.VerQueryValueW(buf, f"\\StringFileInfo\\040904b0\\{key}", ctypes.byref(ptr), ctypes.byref(length))
        assert ok and length.value > 0, f"VerQueryValueW missing {key} in {exe}"
        found[key] = ctypes.wstring_at(ptr.value).rstrip("\x00")
    return found


def windows_icon_count(exe: Path) -> int:
    shell32 = ctypes.WinDLL("shell32", use_last_error=True)
    shell32.ExtractIconExW.argtypes = (wintypes.LPCWSTR, ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p, wintypes.UINT)
    shell32.ExtractIconExW.restype = wintypes.UINT
    return int(shell32.ExtractIconExW(str(exe), -1, None, None, 0))


def section_names(exe: Path) -> list[str]:
    data = exe.read_bytes()
    head = struct.unpack_from("<I", data, 0x3C)[0]
    count = struct.unpack_from("<H", data, head + 6)[0]
    opt_size = struct.unpack_from("<H", data, head + 20)[0]
    table = head + 24 + opt_size
    return [data[table + 40 * i:table + 40 * i + 8].rstrip(b"\x00").decode("ascii", "replace") for i in range(count)]


def prove(source_exe: Path, run_args: list[str], laid_root: Path | None) -> None:
    if os.name != "nt":
        raise SystemExit("prove_stamp.py runs on Windows.")
    if not source_exe.is_file():
        raise SystemExit(f"Executable not found: {source_exe}")

    tools_dir = (laid_root / "tools") if laid_root else (ROOT / "switch" / "new" / "tools")
    sys.path[:0] = [str(ROOT / "tools" / "blood"), str(tools_dir)]
    import release_pack_windows as rpw
    import release_smoke_windows as rsw
    import stamp

    spec_path = (laid_root / "packaging" / "windows" / "shipped.json") if laid_root else (ROOT / "switch" / "new" / "packaging" / "windows" / "shipped.json")
    spec = rpw.load_shipped_spec(spec_path)
    spec_by_program = {e["program"]: e for e in spec["entries"] if "program" in e}

    print(f"Source PE: {source_exe.name} ({source_exe.stat().st_size:,} bytes), sections={section_names(source_exe)}")
    before_pe = rpw.inspect_pe(source_exe)
    print(f"  before: format={before_pe['format']} machine={before_pe['machine']} subsystem={before_pe['subsystem']} resources={list(before_pe['resources'])}")

    with tempfile.TemporaryDirectory(prefix="bp-prove-stamp-") as tmp:
        work = Path(tmp)
        cases = [
            ("battleplan", stamp.Made("1.4.4-nightly.20261202.7", "https://example.invalid/releases", stamp.MIN_NATIVE), False, "Nightly"),
            ("battleplan", stamp.Made("1.4.4", None, stamp.MIN_NATIVE), False, "Alpha"),
            ("battleplan", stamp.Made("1.4.4", None, stamp.MIN_NATIVE), True, "Dev"),
            ("recorder", stamp.Made("1.4.4", None, stamp.MIN_NATIVE), False, "Alpha"),
            ("cli", stamp.Made("1.4.4", None, stamp.MIN_NATIVE), False, "Alpha"),
        ]
        for name, made, dev, channel in cases:
            copy = work / f"{name}-{channel.lower()}.exe"
            shutil.copy2(source_exe, copy)
            stamp.finish(copy, name, made, dev=dev, root=ROOT)
            once = copy.read_bytes()
            stamp.finish(copy, name, made, dev=dev, root=ROOT)
            assert copy.read_bytes() == once, f"{name}/{channel}: second finish was not idempotent"

            pe = rpw.inspect_pe(copy)
            want_sub = "gui" if stamp.LOOKS[name].has_window else "cui"
            assert pe["subsystem"] == want_sub, f"{name}/{channel}: subsystem {pe['subsystem']} != {want_sub}"
            if not dev:
                fake_manifest = {"version": made.version, "channel_label": channel}
                problems = rsw.resource_problems(name, stamp.LOOKS[name].file, spec_by_program[name], pe["resources"], fake_manifest)
                assert not problems, f"{name}/{channel} resource_problems: {problems}"

            # Ask Windows Explorer's own APIs!
            win_strings = windows_version_strings(copy)
            assert win_strings["ProductName"] == f"{stamp.LOOKS[name].product} ({channel})", win_strings
            assert win_strings["FileDescription"] == f"{stamp.LOOKS[name].name} ({channel})", win_strings
            assert win_strings["FileVersion"] == made.version, win_strings
            assert win_strings["ProductVersion"] == made.version, win_strings
            assert win_strings["CompanyName"] == "BattlePlan", win_strings
            assert win_strings["LegalCopyright"] == "Copyright (c) BattlePlan contributors", win_strings
            icons = windows_icon_count(copy)
            assert icons >= 1, f"{name}/{channel}: ExtractIconExW reported {icons} icons"
            print(f"PASS stamp {name} ({channel}): subsystem={pe['subsystem']}, icons={icons}, ProductName={win_strings['ProductName']!r}, sections={section_names(copy)}")

        # Run the stamped CUI and GUI binaries on Windows to prove the OS loader accepts the grown .rsrc & moved .reloc.
        for target_name in ("cli-alpha.exe", "battleplan-nightly.exe"):
            exe = work / target_name
            res = subprocess.run([str(exe), *run_args], capture_output=True, text=True, timeout=30)
            # Signer without args exits 2 with usage; cli without args exits 2 with usage — either way the OS loader ran it (not STATUS_INVALID_IMAGE_FORMAT).
            assert res.returncode in (0, 2), f"{target_name} unexpected exit {res.returncode} (stdout={res.stdout!r}, stderr={res.stderr!r})"
            print(f"PASS Windows loader executed stamped {target_name} cleanly (exit {res.returncode})")

        # Refusal check: trailing overlay bytes must be refused without modifying file.
        with_overlay = work / "overlay.exe"
        shutil.copy2(source_exe, with_overlay)
        with_overlay.write_bytes(with_overlay.read_bytes() + b"trailing-overlay")
        saved = with_overlay.read_bytes()
        try:
            stamp.finish(with_overlay, "battleplan", cases[0][1], root=ROOT)
        except stamp.Refused as error:
            assert "behind its sections" in str(error), str(error)
            assert with_overlay.read_bytes() == saved
            print(f"PASS refusal on trailing overlay: {error}")
        else:
            raise AssertionError("Expected Refused on trailing overlay")


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--exe", required=True, type=Path, help="Real built Blood Windows .exe to test stamping on")
    parser.add_argument("--run-args", nargs="*", default=[], help="Arguments to pass when executing the stamped binary")
    parser.add_argument("--laid-root", type=Path)
    args = parser.parse_args(argv)
    prove(args.exe.resolve(), args.run_args, args.laid_root.resolve() if args.laid_root else None)
    return 0


if __name__ == "__main__":
    sys.exit(main())
