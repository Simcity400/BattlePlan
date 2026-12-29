"""Prove shipped.clear_old_files on real Windows (T3.md section 5 point 5).

Tests real Windows cases that unit tests on Linux cannot exercise:
  1. Open file held without FILE_SHARE_DELETE, loose .tmp files directly in the app folder
     left alone, pure Rust form-cache removed, whole-folder veto when a folder holds a foreign
     file or .battleplan (and logged in left).
  2. Data folder itself is a Windows directory junction -> nothing cleared, logged in left.
  3. Child `viewer` folder is a Windows junction -> root library-index.json cleared, nothing
     behind junction cleared, skipped link logged in left.
  4. Ancestor folder ABOVE data folder is a Windows junction -> nothing cleared, logged in left.
  5. Another process holds `config/BattlePlan/instance.lock` -> nothing deleted anywhere,
     logged in left.
  6. Another process holds `viewer/form-cache/<32hex>/.active` -> that folder stays whole and
     is logged in left, while an unlocked sibling form-cache folder is removed.
  7. Rust game caches and adjacent junctions, twice.
  8. Exchange a parent for a junction after the first file goes.
  9. With --reference-cache, interrupt 25 campaigns and resume at the next start.

usage:
    python parity/setup-update/prove_clear_old.py --probe PATH_TO_PARITY_SETUP_UPDATE_EXE
"""
import argparse
import ctypes
from ctypes import wintypes
import os
import shutil
from pathlib import Path
import subprocess
import sys
import tempfile
import time

HEX32 = "0123456789abcdef0123456789abcdef"
HEX32_B = "fedcba9876543210fedcba9876543210"
FORM = f"form-cache/{HEX32}"
FORM_B = f"form-cache/{HEX32_B}"


def make_junction(link: Path, target: Path) -> None:
    link.parent.mkdir(parents=True, exist_ok=True)
    res = subprocess.run(
        ["cmd", "/c", "mklink", "/J", str(link), str(target)],
        capture_output=True,
        text=True,
        check=True,
    )
    assert link.exists(), f"mklink /J failed: {res.stdout} {res.stderr}"


def remove_junction(link: Path) -> None:
    if link.lstat().st_reparse_tag != 0xA0000003:
        raise RuntimeError(f"Expected the fixture junction at {link}")
    link.rmdir()


def open_undeletable(path: Path) -> int:
    """Open `path` on Windows without FILE_SHARE_DELETE, blocking DeleteFileW."""
    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    k32.CreateFileW.argtypes = (wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p, wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE)
    k32.CreateFileW.restype = wintypes.HANDLE
    GENERIC_READ = 0x80000000
    FILE_SHARE_READ_WRITE = 0x1 | 0x2
    OPEN_EXISTING = 3
    INVALID_HANDLE_VALUE = ctypes.c_void_p(-1).value
    handle = k32.CreateFileW(str(path), GENERIC_READ, FILE_SHARE_READ_WRITE, None, OPEN_EXISTING, 0x80, None)
    assert handle != INVALID_HANDLE_VALUE, f"CreateFileW failed for {path}: err={ctypes.get_last_error()}"
    return handle


def close_handle(handle: int) -> None:
    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    k32.CloseHandle.argtypes = (wintypes.HANDLE,)
    k32.CloseHandle.restype = wintypes.BOOL
    k32.CloseHandle(handle)


def run_clear(probe: Path, cfg: Path, loc: Path) -> list[str]:
    res = subprocess.run([str(probe), "clear-old", str(cfg), str(loc)], capture_output=True, text=True, timeout=30)
    assert res.returncode == 0, f"clear-old failed (exit {res.returncode}): {res.stderr}"
    return [line[len("LEFT:"):] for line in res.stdout.splitlines() if line.startswith("LEFT:")]


def prove(probe: Path) -> None:
    if os.name != "nt":
        raise SystemExit("prove_clear_old.py runs on Windows.")
    if not probe.is_file():
        raise SystemExit(f"Probe binary not found: {probe}")

    with tempfile.TemporaryDirectory(prefix="bp-clear-old-") as tmp:
        root = Path(tmp)

        # Case 1: open file held + loose .tmp files left alone + pure Rust form-cache removed + whole-folder veto logged.
        cfg1, loc1 = root / "c1" / "cfg", root / "c1" / "loc"
        cache1 = loc1 / "BattlePlan"
        locked_file = cache1 / "library-index.json"
        loose_tmp = cache1 / ".tmp.12.0"
        loose_idx_tmp = cache1 / "library-index.tmp.7"
        removable_rows = cache1 / "viewer" / FORM / f"{HEX32}.rows"
        removable_bin = cache1 / "viewer" / FORM / f"feed-{HEX32}.bin"
        removable_hdr = cache1 / "viewer" / FORM / "header-0-0123456789abcdef.bin"
        veto_valid = cache1 / "viewer" / FORM_B / f"{HEX32_B}.rows"
        veto_foreign = cache1 / "viewer" / FORM_B / "user_backup.bin"
        kept = cache1 / "captures" / "campaign.battleplan"
        for path in (locked_file, loose_tmp, loose_idx_tmp, removable_rows, removable_bin, removable_hdr, veto_valid, veto_foreign, kept):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"data")

        handle = open_undeletable(locked_file)
        try:
            left = run_clear(probe, cfg1, loc1)
            assert any("library-index.json" in item for item in left), f"locked file not reported in left: {left}"
            assert any(HEX32_B in item for item in left), f"vetoed folder not reported in left: {left}"
            assert locked_file.is_file(), "locked file disappeared"
            assert loose_tmp.is_file() and loose_idx_tmp.is_file(), "loose files in app folder were wrongly removed!"
            assert not removable_rows.exists() and not removable_bin.exists() and not removable_hdr.exists(), "pure Rust form-cache was not removed"
            assert veto_valid.is_file() and veto_foreign.is_file(), "vetoed form-cache folder did NOT stay whole!"
            assert kept.is_file(), "kept recording was removed"
            print(f"PASS Case 1 (open file + loose .tmp kept + pure removed + whole-folder veto logged): left={left}")
        finally:
            close_handle(handle)

        # Case 2: the cache data folder itself is a Windows junction -> NOTHING cleared, logged in left.
        cfg2, loc2, target2 = root / "c2" / "cfg", root / "c2" / "loc", root / "c2" / "outside"
        t2_index = target2 / "library-index.json"
        t2_form = target2 / "viewer" / FORM / f"{HEX32}.rows"
        for path in (t2_index, t2_form):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"outside")
        junc2 = loc2 / "BattlePlan"
        make_junction(junc2, target2)
        try:
            left = run_clear(probe, cfg2, loc2)
            assert left, f"skipped root junction was NOT logged in left: {left}"
            assert t2_index.is_file() and t2_form.is_file(), "clear_old_files deleted files behind a root data-folder junction!"
            print(f"PASS Case 2 (data folder is a junction): nothing cleared, logged left={left}")
        finally:
            remove_junction(junc2)

        # Case 3: child `viewer` folder is a junction -> root index cleared, NOTHING behind child junction cleared, skipped link logged.
        cfg3, loc3, target3 = root / "c3" / "cfg", root / "c3" / "loc", root / "c3" / "outside-viewer"
        cache3 = loc3 / "BattlePlan"
        idx3 = cache3 / "library-index.json"
        idx3.parent.mkdir(parents=True, exist_ok=True)
        idx3.write_bytes(b"root-index")
        t3_form = target3 / FORM / f"{HEX32}.rows"
        t3_form.parent.mkdir(parents=True, exist_ok=True)
        t3_form.write_bytes(b"outside-viewer-form")
        junc3 = cache3 / "viewer"
        make_junction(junc3, target3)
        try:
            left = run_clear(probe, cfg3, loc3)
            assert any("viewer" in item for item in left), f"skipped viewer junction was NOT logged in left: {left}"
            assert not idx3.exists(), "root library-index.json should still be cleared"
            assert t3_form.is_file(), "clear_old_files deleted files behind child viewer junction!"
            print(f"PASS Case 3 (child viewer is a junction): root index cleared, nothing cleared behind junction, logged left={left}")
        finally:
            remove_junction(junc3)

        # Case 4: an ancestor folder ABOVE the data folder (`loc4`) is a Windows junction -> NOTHING cleared, logged in left.
        cfg4, junc4, target4 = root / "c4" / "cfg", root / "c4" / "loc", root / "c4" / "outside-parent"
        t4_index = target4 / "BattlePlan" / "library-index.json"
        t4_form = target4 / "BattlePlan" / "viewer" / FORM / f"{HEX32}.rows"
        for path in (t4_index, t4_form):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"outside-above")
        make_junction(junc4, target4)
        try:
            left = run_clear(probe, cfg4, junc4)
            assert left, f"skipped ancestor junction was NOT logged in left: {left}"
            assert t4_index.is_file() and t4_form.is_file(), "clear_old_files deleted files behind a junction ABOVE the data folder!"
            print(f"PASS Case 4 (ancestor folder above data folder is a junction): nothing cleared, logged left={left}")
        finally:
            remove_junction(junc4)

        # Case 5: another process holds config/BattlePlan/instance.lock -> NOTHING deleted anywhere, logged in left.
        cfg5, loc5 = root / "c5" / "cfg", root / "c5" / "loc"
        cfg5_app = cfg5 / "BattlePlan"
        cache5 = loc5 / "BattlePlan"
        idx5 = cache5 / "library-index.json"
        form5 = cache5 / "viewer" / FORM / f"{HEX32}.rows"
        for path in (idx5, form5):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"data5")
        holder5 = subprocess.Popen(
            [str(probe), "hold", str(cfg5_app), "15"],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        try:
            assert holder5.stdout.readline().strip() == "LOCKED"
            left = run_clear(probe, cfg5, loc5)
            assert any("instance.lock" in item for item in left), f"locked instance.lock not reported in left: {left}"
            assert idx5.is_file() and form5.is_file(), "clear_old_files deleted files while instance.lock was held!"
            print(f"PASS Case 5 (instance.lock held by another process): nothing deleted, logged left={left}")
        finally:
            holder5.terminate()
            holder5.wait(timeout=10)

        # Case 6: another process holds viewer/form-cache/<HEX32>/.active -> that folder stays whole and is logged; unlocked sibling clears.
        cfg6, loc6 = root / "c6" / "cfg", root / "c6" / "loc"
        cache6 = loc6 / "BattlePlan"
        active6 = cache6 / "viewer" / FORM / ".active"
        rows6_locked = cache6 / "viewer" / FORM / f"{HEX32}.rows"
        rows6_free = cache6 / "viewer" / FORM_B / f"{HEX32_B}.rows"
        for path in (active6, rows6_locked, rows6_free):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"data6")
        holder6 = subprocess.Popen(
            [str(probe), "hold-file", str(active6), "15"],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        try:
            assert holder6.stdout.readline().strip() == "LOCKED"
            left = run_clear(probe, cfg6, loc6)
            assert any(HEX32 in item for item in left), f"locked .active folder not reported in left: {left}"
            assert active6.is_file() and rows6_locked.is_file(), "clear_old_files deleted from a folder with held .active lock!"
            assert not rows6_free.exists(), "unlocked sibling form-cache folder was not removed"
            print(f"PASS Case 6 (.active lock held by another process): locked folder kept whole & logged, unlocked sibling removed; left={left}")
        finally:
            holder6.terminate()
            holder6.wait(timeout=10)

        # Rust's saved.rs, shader-pipeline/cache.rs, content/executable.rs and gpu_startup.rs.
        cfg, loc = root / "game" / "cfg", root / "game" / "loc"
        home = loc / "BattlePlan"
        stacks = home / "viewer/map-cache/stacks"
        stack = stacks / HEX32[:16]
        frame = b"BPCACHE\x02" + bytes(80)
        old = {
            home / "scene-pipeline-cache.bin": b"BPPCA001" + bytes(33),
            home / "shader-cache/v2" / (HEX32 * 2 + ".bin"): frame,
            home / "viewer/map-cache/executable/installed-tables.bin": frame,
            stacks / ".locks/1ab": b"",
            stack / "installed-none/derived/0.bin": frame,
            stack / f"installed-{HEX32[:16]}/derived/0.bin": frame,
            stack / f"installed-{HEX32[:16]}-none/derived/a.bin": frame,
            stack / f"installed-{HEX32[:16]}-{HEX32[:16]}/derived/b.bin": frame,
        }
        keep = {
            home / "viewer/content-hashes-v3.bin": frame,
            home / "viewer/content-hashes.lock": b"",
            home / "pipelines.bin": b"BPPCA001" + bytes(33),
            home / "captures/a.battleplan": b"campaign",
            stacks / ".locks/abc": b"mine",
            stack / "installed-mine/derived/0.bin": frame,
            stack / "installed-0123456789abcdef-not-a-tag/derived/b.bin": frame,
            home / "recorder/map-cache/executable/installed-tables.bin": b"mine",
            home / "agent/cache/scene-pipeline-cache.bin": b"mine",
        }
        for file, data in (old | keep).items():
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_bytes(data)
        outside = root / "outside"
        outside.mkdir()
        (outside / "library-index.json").write_bytes(b"mine")
        links = []
        try:
            for parent in (home / "viewer", home / "agent", home / "recorder", home / "viewer/map-cache", stack):
                make_junction(parent / "other", outside)
                links.append(parent / "other")
            for attempt in range(2):
                skipped = set(map(Path, run_clear(probe, cfg, loc)))
                assert not any(file.exists() for file in old), [p for p in old if p.exists()]
                assert set(links) <= skipped, set(links) - skipped
                assert all(p.read_bytes() == data for p, data in keep.items())
                assert (outside / "library-index.json").read_bytes() == b"mine"
            print("PASS Case 7: game caches gone, unrelated files preserved, all five adjacent links reported on both starts")
        finally:
            for link in links:
                remove_junction(link)


        # Exchange an already checked parent for a junction during deletion.
        # Even matching old names and valid cache headers outside must survive.
        cfg, loc = root / "exchange/cfg", root / "exchange/loc"
        original = loc / "BattlePlan/viewer" / FORM
        saved = original.with_name("aside")
        outside = root / "exchange/other"
        original.mkdir(parents=True)
        outside.mkdir()
        names = [f"{index:032x}.rows" for index in range(256)]
        for name in names:
            (original / name).write_bytes(b"old")
            (outside / name).write_bytes(b"unrelated")
        junction = original.with_name("ready")
        make_junction(junction, outside)
        try:
            with subprocess.Popen([probe, "clear-old", cfg, loc], stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE, text=True) as child:
                while child.poll() is None:
                    if not (original / names[0]).exists() or not (original / names[-1]).exists():
                        try:
                            original.rename(saved)
                        except PermissionError:
                            continue
                        junction.rename(original)
                        junction = original
                        break
                out, err = child.communicate(timeout=30)
                assert child.returncode == 0, err
                assert saved.is_dir() and any(saved.iterdir()), "The exchange missed the deletion"
                assert "LEFT:" in out, "The exchange was not reported"
            assert all((outside / name).read_bytes() == b"unrelated" for name in names)
            print("PASS Case 8: replaced a parent during deletion, all 256 outside files survived")
        finally:
            remove_junction(junction)


def compare_cache(probe, source):
    """Use an untouched Rust reference as input. Never pass its path to the program."""
    with tempfile.TemporaryDirectory(prefix="bp-clear-rust-") as tmp:
        cfg, loc = Path(tmp) / "cfg", Path(tmp) / "loc"
        home = loc / "BattlePlan"
        before = {}
        for path in source.rglob("*"):
            if path.lstat().st_file_attributes & 0x400:
                raise ValueError(f"Reference cache has a reparse point at {path}")
            if path.is_file():
                copy = home / path.relative_to(source)
                copy.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(path, copy)
                before[copy] = path.stat().st_size
        viewer = home / "viewer"
        expected = {path for path in before if path.is_relative_to(viewer / "map-cache") or
                    path.is_relative_to(viewer / "form-cache")}
        assert expected, "Supply a Rust reference folder containing viewer/map-cache and viewer/form-cache"
        for _ in range(2):
            left = run_clear(probe, cfg, loc)
            remaining = {p for p in home.rglob("*") if p.is_file()}
            assert remaining == set(before) - expected, (remaining & expected, left)
            for path in remaining:
                assert path.read_bytes() == (source / path.relative_to(home)).read_bytes()
        print(f"PASS Reference: {len(expected)} files, {sum(before[p] for p in expected)} bytes cleared. "
              f"{len(remaining)} unrelated files preserved across both starts.")


def resume_campaigns(probe, source):
    """Interrupt the real deletion loop after the first completed campaign.

    A second process must see the desktop's lock throughout deletion. Never
    give the program a path into the reference tree.
    """
    original = next((source / "viewer/form-cache").iterdir())
    with tempfile.TemporaryDirectory(prefix="BPProof-") as tmp:
        cfg, loc = Path(tmp) / "APPDATA", Path(tmp) / "LOCALAPPDATA"
        forms = loc / "BattlePlan/viewer/form-cache"
        for number in range(25):
            shutil.copytree(original, forms / f"{number:032x}")
        size = sum(file.stat().st_size for file in forms.rglob("*") if file.is_file())
        saved = loc / "BattlePlan/captures/example.battleplan"
        saved.parent.mkdir()
        saved.write_bytes(b"kept")
        with subprocess.Popen([probe, "clear-old", cfg, loc], stdout=subprocess.PIPE, text=True) as worker:
            try:
                deadline = time.monotonic() + 30
                while worker.poll() is None and len(list(forms.glob("*"))) == 25 and time.monotonic() < deadline:
                    time.sleep(.005)
                assert worker.poll() is None, "Missed the interruption"
                # Ask as a second launch does. The programs lock a range that Python's msvcrt.locking doesn't reach.
                answer = subprocess.check_output([probe, "try", cfg / "BattlePlan"], text=True, timeout=10).strip()
                assert answer == "WOULDBLOCK", f"A second launch could start cleanup during the first: {answer}"
                rival = run_clear(probe, cfg, loc)
                assert any("instance.lock" in item for item in rival), f"Two programs cleared at once: {rival}"
                assert worker.poll() is None, "The first cleanup ended before the second launch was refused"
            finally:
                if worker.poll() is None:
                    worker.terminate()
                worker.wait(timeout=10)
        remaining = len(list(forms.glob("*")))
        assert 0 < remaining < 25, remaining
        left = run_clear(probe, cfg, loc)
        assert not left and not forms.exists() and saved.read_bytes() == b"kept", left
        print(f"PASS Case 9: {size} bytes, exclusive during cleanup, {remaining}/25 campaigns left after termination, 0 after restart")


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--probe", required=True, type=Path)
    parser.add_argument("--reference-cache", type=Path, help="Copy of a Rust viewer reference with just form-cache and map-cache")
    args = parser.parse_args(argv)
    prove(args.probe.resolve())
    if args.reference_cache:
        compare_cache(args.probe.resolve(), args.reference_cache.resolve())
        resume_campaigns(args.probe.resolve(), args.reference_cache.resolve())
    return 0


if __name__ == "__main__":
    sys.exit(main())
