"""Build the shipped programs on Linux with the pinned cross compiler."""
import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path.append(str(ROOT / "tools"))

import blood
import glibc
import join
import libs
import linux
import stamp
from kit import build_program


def prepare_libraries():
    manifests = sorted(path for path in (ROOT / "libs").glob("*.toml") if path.stem != "wgpu-native")
    libs.fetch_missing(manifests, [])
    for manifest in manifests:
        print(manifest.stem, libs.install(manifest, []), flush=True)


def import_library(dll, folder):
    """Link the app to exactly the graphics entry points the DLL exports."""
    listing = subprocess.check_output(["llvm-readobj", "--coff-exports", dll], text=True)
    names = re.findall(r"^  Name: (\w+)$", listing, re.MULTILINE)
    if not names:
        raise SystemExit(f"No exported functions in {dll.name}")
    definition = folder / "wgpu_native.def"
    definition.write_text("LIBRARY wgpu_native.dll\nEXPORTS\n" + "\n".join(names) + "\n", encoding="ascii")
    subprocess.run(["llvm-dlltool", "-m", "i386:x86-64", "-d", definition, "-l", folder / "wgpu_native.lib"], check=True)


def build(target, out, kit, xwin):
    made = stamp.facts(os.environ)
    if not made.releases or not os.environ.get("BATTLEPLAN_VERSION"):
        raise SystemExit("A release needs its version and GitHub releases address.")
    if (target == "windows") != bool(xwin):
        raise SystemExit("Only the Windows build needs --xwin.")
    out.mkdir(parents=True)
    prepare_libraries()
    join.join(ROOT / "pkg")
    graphics = ROOT / "pkg/wgpu/lib"
    graphics.mkdir(parents=True, exist_ok=True)

    def compile_one(entry, filename, *, workspace=ROOT, library=False, resource=None):
        path = out / filename
        command = [sys.executable, kit / "build.py", entry, "--target", target, "--workspace", workspace]
        if xwin:
            command.extend(["--xwin", xwin])
        if library:
            command.append("--library")
        print(f"Building {filename} with Blood", flush=True)
        if code := build_program(command, path, env=dict(os.environ, BLOOD_NO_RELR="1")):
            raise SystemExit(code)
        if resource:
            stamp.finish(path, resource, made)
        collectors = {"collector.dll": "collector", "libbattleplan_collector.so": "linux-collector"}
        allowed = blood.KEEPS_WIDE.get(collectors.get(filename), ())
        if blood.wide_instructions(path, allowed):
            raise SystemExit(f"{filename} failed the CPU compatibility check")
        if glibc.check_file(path, require_elf=target == "linux"):
            raise SystemExit(f"{filename} failed the runtime compatibility check")
        return path

    with stamp.written(made):
        if target == "windows":
            dll = compile_one("pkg/bgpu-c", "wgpu_native.dll", workspace=ROOT / "vendor/bgpu", library=True)
            import_library(dll, graphics)
            shutil.copy2(ROOT / "pkg/window/native/sdl/SDL3.dll", out)
            compile_one("apps/collector", "collector.dll", library=True, resource="collector")
            compile_one("battleplan_recorder.main", "battleplan-recorder.exe", resource="recorder")
            compile_one("battleplan_cli.main", "battleplan-cli.exe", resource="cli")
            compile_one("battleplan.main", "battleplan.exe", resource="battleplan")
        else:
            so = compile_one("pkg/bgpu-c", "libwgpu_native.so", workspace=ROOT / "vendor/bgpu", library=True)
            shutil.copy2(so, graphics)
            linux.generate(ROOT, *linux.numbers(ROOT / "pkg/engine"))
            join.join(linux.OUT / "pkg")
            compile_one("apps/collector_linux", "libbattleplan_collector.so", workspace=linux.OUT, library=True)
            compile_one("apps/recorder_linux", "battleplan-linux-recorder", workspace=linux.OUT)
            compile_one("battleplan.main", "battleplan")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=("windows", "linux"))
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--kit", type=Path, required=True)
    parser.add_argument("--xwin", type=Path)
    build(**vars(parser.parse_args()))
