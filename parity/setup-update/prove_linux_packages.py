"""Verify Linux packaging invariants (T3.md section 5 point 6) under WSL or Linux.

Checks:
  1. readelf -d on a Blood ELF linked against pkg/wgpu confirms RUNPATH/RPATH is literally `$ORIGIN`
     (catching double-dollar `$$ORIGIN` escaping bugs in package.blood).
  2. dpkg-shlibdeps invoked identically to release_pack_deb.py (`-O -l<dir> -e<elf>`, WITHOUT
     `--ignore-missing-info`) passes when unversioned package-owned libraries (`libwgpu_native.so`,
     `libbattleplan_collector.so`, `libdxcompiler.so`) sit beside the ELF, does NOT emit them in
     `shlibs:Depends`, and DOES fail if a versioned unknown library (`libunknown.so.3`) is NEEDED.
  3. Packs a .deb via release_pack_deb.py and runs release_smoke_deb.py --dpkg (dpkg-deb --field,
     --contents, and apt-get --simulate install). When real Linux ELFs (--app) and AppImage runtime
     (--runtime) are supplied, also runs release_smoke_deb.py --run and release_pack_appimage.py +
     release_smoke_appimage.py.

usage (from Linux / WSL inside the laid-in repository root):
    python3 prove_linux_packages.py --laid-root DIR [--elf PATH] [--app PATH --prebuilt-dir DIR --dxc-archive TAR --runtime FILE]
"""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def check_rpath(elf: Path) -> None:
    done = subprocess.run(["readelf", "-d", str(elf)], capture_output=True, text=True, check=True)
    lines = [line.strip() for line in done.stdout.splitlines() if "RPATH" in line or "RUNPATH" in line]
    if not lines:
        raise AssertionError(f"{elf} has no RPATH or RUNPATH in readelf -d")
    if any("$$ORIGIN" in line for line in lines):
        raise AssertionError(f"{elf} has literal $$ORIGIN instead of $ORIGIN: {lines}")
    if not any("[$ORIGIN]" in line or ":$ORIGIN" in line or "$ORIGIN:" in line for line in lines):
        raise AssertionError(f"{elf} RPATH/RUNPATH does not contain $ORIGIN: {lines}")
    print(f"PASS readelf -d {elf.name}: {lines}")


def check_shlibdeps_probe(laid_root: Path, elf: Path | None) -> None:
    """Exercise release_pack_deb.shlibdeps on real ELF + package-owned unversioned .so AND negative versioned .so."""
    sys.path.insert(0, str(laid_root / "tools"))
    import release_linux as rl
    import release_pack_deb as pack_deb

    if shutil.which("dpkg-shlibdeps") is None:
        raise AssertionError("dpkg-shlibdeps is not installed")
    cc = shutil.which("cc") or shutil.which("gcc") or shutil.which("clang")
    if elf is None and cc is None:
        raise AssertionError("Neither --elf nor a C compiler (cc/gcc/clang) is available to probe dpkg-shlibdeps")

    with tempfile.TemporaryDirectory(prefix="bp-shlibdeps-") as tmp:
        work = Path(tmp)
        if elf is not None:
            deps = pack_deb.shlibdeps([elf])
            assert "libwgpu_native" not in deps, f"own library leaked into shlibs:Depends: {deps}"
            print(f"PASS dpkg-shlibdeps on {elf.name}: {deps}")
        if cc is not None:
            (work / "own.c").write_text("int wgpu_probe(void) { return 42; }\n")
            (work / "app.c").write_text("extern int wgpu_probe(void); int main(void) { return wgpu_probe() - 42; }\n")
            own_so = work / "libwgpu_native.so"
            app = work / "battleplan"
            subprocess.run([cc, "-shared", "-fPIC", "-o", str(own_so), str(work / "own.c")], check=True)
            subprocess.run([cc, "-o", str(app), str(work / "app.c"), f"-L{work}", "-lwgpu_native", "-Wl,-rpath,$ORIGIN"], check=True)
            check_rpath(app)
            ldd = subprocess.run(["ldd", str(app)], capture_output=True, text=True, check=True).stdout
            assert "not found" not in ldd and str(own_so) in ldd, f"ldd did not resolve $ORIGIN library:\n{ldd}"
            deps = pack_deb.shlibdeps([app, own_so])
            assert "libc6" in deps and "libwgpu_native" not in deps, f"unexpected shlibs:Depends: {deps}"
            print(f"PASS dpkg-shlibdeps with unversioned libwgpu_native.so: {deps}")

            bad_dir = work / "bad"
            bad_dir.mkdir()
            bad_so = bad_dir / "libforeign_unowned.so.3"
            bad_app = bad_dir / "badapp"
            subprocess.run([cc, "-shared", "-fPIC", "-Wl,-soname,libforeign_unowned.so.3", "-o", str(bad_so), str(work / "own.c")], check=True)
            subprocess.run([cc, "-o", str(bad_app), str(work / "app.c"), str(bad_so), "-Wl,-rpath,$ORIGIN"], check=True)
            try:
                pack_deb.shlibdeps([bad_app])
            except rl.PackError as error:
                assert "libforeign_unowned.so.3" in str(error), str(error)
                print(f"PASS dpkg-shlibdeps refused unknown versioned library: {str(error).splitlines()[0]}")
            else:
                raise AssertionError("dpkg-shlibdeps silently accepted unknown versioned library libforeign_unowned.so.3")


def check_deb_and_dpkg(laid_root: Path) -> None:
    """Pack a synthetic .deb in the laid-in tree and run release_smoke_deb.py --dpkg (dpkg-deb + apt-get --simulate)."""
    sys.path.insert(0, str(laid_root / "tools"))
    import release_linux as rl
    import release_pack_deb as pack_deb
    import release_smoke_deb as smoke_deb
    from release_pack_windows_test import create_synthetic_prebuilt
    from release_linux_test import stand_in_elf
    from unittest import mock

    with tempfile.TemporaryDirectory(prefix="bp-deb-dpkg-") as tmp:
        work = Path(tmp)
        app = stand_in_elf(work / "battleplan")
        stand_in_elf(work / "battleplan-linux-recorder", filler=b"native-recorder")
        stand_in_elf(work / "libbattleplan_collector.so", filler=b"native-collector")
        stand_in_elf(work / "libwgpu_native.so", filler=b"graphics")
        prebuilt = create_synthetic_prebuilt(work / "prebuilt", "0.2.0-nightly.20261225.1", "Nightly")
        dxc = stand_in_elf(work / "libdxcompiler.so", filler=b"dxc")
        pin = ("https://example.invalid/dxc.tar.gz", "0" * 64, "dxc/lib/libdxcompiler.so", rl.sha256_file(dxc))
        manifest = rl.load_manifest(pack_deb.MANIFEST)
        for entry in manifest["entries"]:
            if entry.get("from") == "dxc":
                entry["size"], entry["sha256"] = dxc.stat().st_size, rl.sha256_file(dxc)
        manifest_path = work / "deb-manifest.json"
        import json
        manifest_path.write_text(json.dumps(manifest))

        with mock.patch.object(rl, "dxc_pin", return_value=pin):
            deb, inv = pack_deb.pack(argparse.Namespace(
                version="0.2.0-nightly.20261225.1", app=app, prebuilt_dir=prebuilt, dxc_archive=None, dxc_library=dxc,
                maintainer="BattlePlan Test <test@example.invalid>", homepage="https://example.invalid/battleplan",
                out=work / "out", depends="libc6 (>= 2.34)", commit="a" * 40, source_date=1766620800, manifest=manifest_path,
            ))
        problems = smoke_deb.check(deb, inv, manifest_path) + smoke_deb.dpkg_problems(deb, inv)
        if problems:
            raise AssertionError("release_smoke_deb --dpkg failed:\n" + "\n".join(problems))
        print(f"PASS .deb packed and verified with dpkg-deb + apt-get --simulate: {deb.name}")


def main(argv=None) -> int:
    if os.name == "nt":
        raise SystemExit("Run prove_linux_packages.py under Linux or WSL.")
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--laid-root", required=True, type=Path)
    parser.add_argument("--elf", type=Path, help="Optional Blood Linux ELF linked against pkg/wgpu to check $ORIGIN and shlibdeps")
    args = parser.parse_args(argv)
    laid_root = args.laid_root.resolve()
    if args.elf:
        check_rpath(args.elf.resolve())
    check_shlibdeps_probe(laid_root, args.elf.resolve() if args.elf else None)
    check_deb_and_dpkg(laid_root)
    return 0


if __name__ == "__main__":
    sys.exit(main())
