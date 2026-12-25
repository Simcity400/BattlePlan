"""Builds the Rust side of the timing harness inside a checkout of the app at the reference commit, on Boat, and leaves the
checkout as it was. The harness itself is the file that the Blood side has: blood/pkg/pace/native/pace.c. Run it on Windows: the
program gets the app's own manifest there, without which it runs on another heap than every released battleplan.exe.

    python build.py CHECKOUT FOLDER_FOR_THE_PROGRAM
"""
import ctypes
from pathlib import Path
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
NATIVE = HERE.parents[3] / "pkg" / "pace" / "native"
RT_MANIFEST, OF_A_PROGRAM, NEUTRAL = 24, 1, 0


def put_manifest(program, manifest):
    """As app-shell/windows_res.rs does for battleplan.exe."""
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.BeginUpdateResourceW.restype = ctypes.c_void_p
    kernel.UpdateResourceW.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_ushort, ctypes.c_char_p, ctypes.c_uint]
    kernel.EndUpdateResourceW.argtypes = [ctypes.c_void_p, ctypes.c_int]
    held = kernel.BeginUpdateResourceW(str(program), False)
    if not (held and kernel.UpdateResourceW(held, RT_MANIFEST, OF_A_PROGRAM, NEUTRAL, manifest, len(manifest)) and kernel.EndUpdateResourceW(held, False)):
        raise ctypes.WinError(ctypes.get_last_error())


checkout, out = (Path(word).resolve() for word in sys.argv[1:3])
crate, lock = checkout / "crates" / "z8-oracle", checkout / "Cargo.lock"
if subprocess.run(["git", "status", "--porcelain", "--", "crates", "Cargo.lock"], cwd=checkout, capture_output=True, text=True, check=True).stdout.strip():
    sys.exit(f"{checkout} has changes of its own in crates")
held = lock.read_bytes()
try:
    shutil.copytree(HERE, crate, ignore=shutil.ignore_patterns("build.py"))
    shutil.copytree(NATIVE, crate / "native")
    out.mkdir(parents=True, exist_ok=True)
    subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "z8-oracle", "--bin", "z8-oracle", "--out", str(out)], cwd=checkout, check=True)
    put_manifest(out / "z8-oracle.exe", (checkout / "crates/engine-heap/segment-heap.manifest").read_bytes())
finally:
    shutil.rmtree(crate, ignore_errors=True)
    lock.write_bytes(held)
