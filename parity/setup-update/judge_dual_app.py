"""Judge Point 40: Rust BattlePlan and Blood BattlePlan on one copied data folder.

Two modes:
  1. --probe-lock --rust-app PATH --rust-cli PATH --blood-lock-probe PATH
     Runs TODAY without a finished Blood desktop app: proves mutual exclusion of `instance.lock`
     between Rust's `std::fs::File::try_lock()` (crates/app-details/src/io.rs:322) and Blood's
     `std.sys.Fs.lock(file, .ExclusiveNonBlocking)` (app/agent/instance/instance.blood:46) in
     BOTH orders on an isolated copied data folder.

  2. --rust-app PATH --blood-app PATH [--seed-data DIR] [--recording FILE]
     Ready-to-run full dual-app judge for when app-joined finishes:
       - Copies `--seed-data` (or starts fresh) into an isolated scratch profile with LOCALAPPDATA,
         APPDATA, and BATTLEPLAN_CACHE overridden (never touches %LOCALAPPDATA%\\BattlePlan).
       - Order A (Rust first, Blood second): starts Rust holding the data folder, confirms Blood
         refuses with IN_USE / non-zero exit while Rust runs, then closes Rust, starts Blood,
         reads & saves documents, closes Blood, and compares saved JSON documents (settings.json,
         pages.json, campaign-notes.json, folders.json).
       - Order B (Blood first, Rust second): starts Blood holding the data folder, confirms Rust
         refuses with IN_USE / non-zero exit while Blood runs, then closes Blood, starts Rust,
         and confirms Rust opens the Blood-written documents cleanly without corruption or loss.

usage:
    python parity/setup-update/judge_dual_app.py --probe-lock --rust-app RUST_EXE --blood-probe PROBE_EXE
    python parity/setup-update/judge_dual_app.py --rust-app RUST_EXE --blood-app BLOOD_EXE [--seed-data DIR]
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
RUST_DEFAULTS_PATH = ROOT / "e2e" / "defaults.json"
IN_USE = "Another BattlePlan is already using this data folder"
BLOOD_IN_USE = "This data folder is locked. Wait for the other program or script to finish"
STORED_DOCUMENTS = ("settings.json", "pages.json", "campaign-notes.json")
DOCUMENTS = ("settings.json", "pages.json", "campaign-notes.json", "folders.json")
DEFAULT_RECORDING = ("captures/seed.battleplan", b"BATTLEPLAN-DUAL-APP-SENTINEL-RECORDING\n")
DEFAULT_CHOSEN_RECORDING = ("chosen.battleplan", b"BATTLEPLAN-USER-CHOSEN-FOLDER-RECORDING\n")
UNREADABLE_LOG_MARKERS = (
    "unreadable",
    "couldn't restore",
    "couldn\u2019t restore",
    "couldn't read",
    "couldn\u2019t read",
    "cannot read",
    "defaults are in use",
    "counted as unset",
    "so it was ignored",
)


class StrictObject:
    """Ordered JSON object preserving exact key sequence and rejecting bool/int coercion."""

    __slots__ = ("pairs",)

    def __init__(self, pairs: list[tuple[str, object]]):
        self.pairs = tuple(pairs)

    def keys(self) -> tuple[str, ...]:
        return tuple(k for k, _ in self.pairs)

    def get(self, key: str, default: object = None) -> object:
        for k, v in self.pairs:
            if k == key:
                return v
        return default


def load_strict_json(text: str) -> object:
    return json.loads(text, object_pairs_hook=StrictObject)


def to_strict_json(value: object) -> object:
    if isinstance(value, StrictObject):
        return value
    return load_strict_json(json.dumps(value))


def strict_json_equal(a: object, b: object) -> bool:
    if type(a) is not type(b):
        return False
    if isinstance(a, StrictObject):
        if len(a.pairs) != len(b.pairs):
            return False
        return all(ak == bk and strict_json_equal(av, bv) for (ak, av), (bk, bv) in zip(a.pairs, b.pairs))
    if isinstance(a, list):
        if len(a) != len(b):
            return False
        return all(strict_json_equal(x, y) for x, y in zip(a, b))
    return a == b


def stored_wrapper_problem(name: str, obj: object) -> str | None:
    if name not in STORED_DOCUMENTS:
        return None
    if not isinstance(obj, StrictObject):
        return f"{name} is not a JSON object"
    if obj.keys() != ("version", "document"):
        return f"{name} top-level keys {list(obj.keys())!r} != ['version', 'document'] (Rust Stored<T> order)"
    version = obj.get("version")
    if type(version) is not int or version < 1:
        return f"{name} version {version!r} is not a positive integer"
    return None


def load_rust_defaults() -> dict[str, object]:
    if not RUST_DEFAULTS_PATH.is_file():
        raise FileNotFoundError(
            f"Rust-generated defaults fixture not found at {RUST_DEFAULTS_PATH}; refusing to synthesize documents by hand"
        )
    data = json.loads(RUST_DEFAULTS_PATH.read_text(encoding="utf-8"))
    for section in ("settings", "layouts", "notes"):
        if section not in data:
            raise ValueError(f"{RUST_DEFAULTS_PATH} missing required Rust fixture section {section!r}")
    return data


def default_documents(chosen_recordings_dir: Path) -> dict[str, object]:
    """Build seed documents directly from the Rust app's own checked-in defaults fixture (e2e/defaults.json)."""
    defaults = load_rust_defaults()
    return {
        "settings.json": {"version": 2, "document": defaults["settings"]},
        "pages.json": {"version": 3, "document": defaults["layouts"]},
        "campaign-notes.json": {"version": 1, "document": defaults["notes"]},
        "folders.json": {
            "version": 1,
            "recordings": str(chosen_recordings_dir),
            "user": None,
        },
    }


def _copy_recordings_dir(src: Path, dst: Path) -> None:
    """Copy a recording folder into scratch without following symlinks or touching the original."""
    dst.mkdir(parents=True, exist_ok=True)
    if not src.is_dir():
        return
    for root, dirs, files in os.walk(src, followlinks=False):
        rel_root = Path(root).relative_to(src)
        dirs[:] = [d for d in dirs if not (Path(root) / d).is_symlink()]
        for fname in files:
            src_file = Path(root) / fname
            if src_file.is_symlink() or not src_file.is_file():
                continue
            target = dst / rel_root / fname
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src_file, target)


def copy_profile_with_redirected_recordings(
    seed_data: Path,
    config_dir: Path,
    copied_recordings_root: Path,
) -> None:
    """Copy a profile into scratch and redirect any recording folders in folders.json/settings.json to scratch copies."""
    shutil.copytree(
        seed_data,
        config_dir,
        symlinks=False,
        ignore=shutil.ignore_patterns("instance.lock", "*.lock"),
    )
    seed_resolved = seed_data.resolve()
    remapped: dict[str, str] = {}
    counter = 0

    def redirect_folder(raw: str) -> str:
        nonlocal counter
        src = Path(raw)
        if not src.is_absolute():
            return raw
        key = os.path.normcase(os.path.abspath(raw))
        if key in remapped:
            return remapped[key]
        src_resolved = src.resolve()
        try:
            rel = src_resolved.relative_to(seed_resolved)
            new_path = str(config_dir / rel)
        except ValueError:
            counter += 1
            dest = copied_recordings_root / f"folder-{counter}"
            _copy_recordings_dir(src_resolved, dest)
            new_path = str(dest)
        remapped[key] = new_path
        return new_path

    folders_path = config_dir / "folders.json"
    if folders_path.is_file():
        folders_data = json.loads(folders_path.read_text(encoding="utf-8"))
        changed = False
        if isinstance(folders_data, dict):
            rec = folders_data.get("recordings")
            if isinstance(rec, str) and rec:
                new_rec = redirect_folder(rec)
                if new_rec != rec:
                    folders_data["recordings"] = new_rec
                    changed = True
            earlier = folders_data.get("earlierRecordings")
            if isinstance(earlier, list):
                new_earlier = []
                for item in earlier:
                    if isinstance(item, str) and item:
                        new_item = redirect_folder(item)
                        if new_item != item:
                            changed = True
                        new_earlier.append(new_item)
                    else:
                        new_earlier.append(item)
                folders_data["earlierRecordings"] = new_earlier
        if changed:
            folders_path.write_text(json.dumps(folders_data, indent=2), encoding="utf-8")

    settings_path = config_dir / "settings.json"
    if settings_path.is_file():
        settings_data = json.loads(settings_path.read_text(encoding="utf-8"))
        doc = settings_data.get("document") if isinstance(settings_data, dict) else None
        s_folders = doc.get("folders") if isinstance(doc, dict) else None
        if isinstance(s_folders, dict):
            rec = s_folders.get("recordings")
            if isinstance(rec, str) and rec:
                new_rec = redirect_folder(rec)
                if new_rec != rec:
                    s_folders["recordings"] = new_rec
                    settings_path.write_text(json.dumps(settings_data, indent=2), encoding="utf-8")


def check_run_clean(result: subprocess.CompletedProcess, snapshot_path: Path | None, label: str) -> None:
    """Fail if the app exited non-zero, emitted any unreadable/restore warning in logs, or raised document notices."""
    combined = (result.stdout + "\n" + result.stderr).strip()
    if result.returncode != 0:
        raise AssertionError(f"{label}: app exited {result.returncode}:\n{combined}")
    lower = combined.lower()
    for marker in UNREADABLE_LOG_MARKERS:
        if marker in lower:
            raise AssertionError(f"{label}: app log reported unreadable/ignored document ({marker!r}):\n{combined}")
    if snapshot_path is not None:
        if not snapshot_path.is_file():
            raise AssertionError(f"{label}: app did not write expected snapshot {snapshot_path}:\n{combined}")
        snap = json.loads(snapshot_path.read_text(encoding="utf-8"))
        notices = snap.get("app", {}).get("notices")
        if not isinstance(notices, list):
            raise AssertionError(f"{label}: the snapshot doesn't say which notices the app raised")
        if notices:
            raise AssertionError(f"{label}: app raised startup notices (unreadable/refused documents): {json.dumps(notices)}")


def isolated_env(root: Path) -> dict[str, str]:
    local = root / "local"
    roaming = root / "roaming"
    cache = root / "cache"
    for folder in (local, roaming, cache):
        folder.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ)
    env["LOCALAPPDATA"] = str(local)
    env["APPDATA"] = str(roaming)
    env["BATTLEPLAN_CACHE"] = str(cache)
    return env


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def seed_default_profile(config_dir: Path) -> None:
    config_dir.mkdir(parents=True, exist_ok=True)
    chosen_dir = config_dir.parent / "user-recordings"
    chosen_dir.mkdir(parents=True, exist_ok=True)
    chosen_name, chosen_payload = DEFAULT_CHOSEN_RECORDING
    (chosen_dir / chosen_name).write_bytes(chosen_payload)
    for name, content in default_documents(chosen_dir).items():
        (config_dir / name).write_text(json.dumps(content, indent=2), encoding="utf-8")
    rel, payload = DEFAULT_RECORDING
    rec_path = config_dir / rel
    rec_path.parent.mkdir(parents=True, exist_ok=True)
    rec_path.write_bytes(payload)


def recording_roots_from_folders(config_dir: Path, folders_obj: object | None) -> list[Path]:
    roots: list[Path] = []
    seen: set[str] = set()

    def add(candidate: Path) -> None:
        key = os.path.normcase(os.path.abspath(str(candidate)))
        if key not in seen:
            seen.add(key)
            roots.append(candidate)

    add(config_dir / "captures")
    if isinstance(folders_obj, StrictObject):
        rec = folders_obj.get("recordings")
        if isinstance(rec, str) and rec and Path(rec).is_absolute():
            add(Path(rec))
        earlier = folders_obj.get("earlierRecordings")
        if isinstance(earlier, list):
            for item in earlier:
                if isinstance(item, str) and item and Path(item).is_absolute():
                    add(Path(item))
    return roots


def snapshot_expected(config_dir: Path) -> tuple[dict[str, object], dict[str, str]]:
    """Capture the non-empty expected documents and recordings BEFORE either app runs."""
    expected_docs: dict[str, object] = {}
    for name in DOCUMENTS:
        path = config_dir / name
        if path.is_file():
            doc = load_strict_json(path.read_text(encoding="utf-8"))
            problem = stored_wrapper_problem(name, doc)
            if problem:
                raise ValueError(f"Refusing to run judge on invalid seed document: {problem}")
            expected_docs[name] = doc
    expected_files: dict[str, str] = {}
    roots = recording_roots_from_folders(config_dir, expected_docs.get("folders.json"))
    for folder in roots:
        if not folder.is_dir():
            continue
        for path in sorted(folder.rglob("*.battleplan")):
            if path.is_file():
                try:
                    key = path.relative_to(config_dir).as_posix()
                except ValueError:
                    key = str(path.resolve())
                expected_files[key] = sha256_file(path)
    if not expected_docs:
        raise ValueError(f"Refusing to run judge: no expected JSON documents ({', '.join(DOCUMENTS)}) found in {config_dir}")
    if not expected_files:
        raise ValueError(f"Refusing to run judge: no expected .battleplan recordings found under {[str(r) for r in roots]}")
    return expected_docs, expected_files


def verify_preserved(
    expected_docs: dict[str, object],
    expected_files: dict[str, str],
    config_dir: Path,
    label: str,
) -> None:
    """Verify every expected document (exact key order & JSON types) and recording exists and matches."""
    if not expected_docs:
        raise ValueError(f"{label}: refusing to verify an empty expected documents list")
    if not expected_files:
        raise ValueError(f"{label}: refusing to verify an empty expected files list")
    problems: list[str] = []
    for name, want_raw in expected_docs.items():
        want = to_strict_json(want_raw)
        path = config_dir / name
        if not path.is_file():
            problems.append(f"missing document {name}")
            continue
        try:
            got = load_strict_json(path.read_text(encoding="utf-8"))
        except (OSError, ValueError) as exc:
            problems.append(f"unreadable document {name}: {exc}")
            continue
        if not strict_json_equal(got, want):
            problems.append(f"changed document {name}")
    for key, want_hash in expected_files.items():
        candidate = Path(key)
        path = candidate if candidate.is_absolute() else (config_dir / key)
        if not path.is_file():
            problems.append(f"missing file {key}")
            continue
        got_hash = sha256_file(path)
        if got_hash != want_hash:
            problems.append(f"changed file {key} ({got_hash[:12]} != {want_hash[:12]})")
    if problems:
        raise AssertionError(f"{label}: " + "; ".join(problems))


def config_dir_of(data_arg: Path) -> Path:
    return data_arg / ("BattlePlan" if os.name == "nt" else "battleplan")


def probe_lock(rust_app: Path, blood_probe: Path) -> None:
    """Prove Rust `File::try_lock` and Blood `std.sys.Fs.lock(.ExclusiveNonBlocking)` exclude each other both ways."""
    with tempfile.TemporaryDirectory(prefix="bp-dual-probe-") as tmp:
        root = Path(tmp)
        env = isolated_env(root)
        data = root / "data"
        config = config_dir_of(data)
        config.mkdir(parents=True)
        quick_script = root / "quick.json"
        quick_script.write_text(json.dumps([{"wait": 50}]), encoding="utf-8")

        # Direction 1: Blood holds config/instance.lock -> Rust battleplan.exe --headless --data DIR must refuse with IN_USE.
        holder = subprocess.Popen(
            [str(blood_probe), "hold", str(config), "15"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            env=env,
        )
        try:
            ready = holder.stdout.readline().strip()
            assert ready == "LOCKED", f"Blood lock probe did not lock instance.lock: {ready!r} / {holder.stderr.read()!r}"
            rust_res = subprocess.run(
                [str(rust_app), "--headless", "--data", str(data), "--script", str(quick_script)],
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                env=env,
                timeout=30,
            )
            combined = (rust_res.stdout + "\n" + rust_res.stderr).strip()
            assert rust_res.returncode != 0, f"Rust unexpectedly succeeded while Blood held instance.lock:\n{combined}"
            assert IN_USE in combined, (
                f"Rust failed for an unexpected reason instead of IN_USE (exit {rust_res.returncode}):\n{combined}"
            )
            print(f"PASS Direction 1 (Blood holds -> Rust refused with IN_USE, exit {rust_res.returncode}): {combined.splitlines()[-1]}")
        finally:
            holder.terminate()
            try:
                holder.wait(timeout=10)
            except subprocess.TimeoutExpired:
                holder.kill()

        # Direction 2: Rust holds config/instance.lock -> Blood try-lock must see WOULDBLOCK.
        wait_script = root / "hold.json"
        wait_script.write_text(json.dumps([{"say": "READY"}, "wait-input"]), encoding="utf-8")
        rust_holder = subprocess.Popen(
            [str(rust_app), "--headless", "--data", str(data), "--script", str(wait_script)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
            env=env,
        )
        try:
            deadline = time.monotonic() + 30.0
            locked = False
            while time.monotonic() < deadline:
                if rust_holder.poll() is not None:
                    out, err = rust_holder.communicate()
                    raise AssertionError(f"Rust holder exited early ({rust_holder.returncode}): {out}\n{err}")
                probe = subprocess.run(
                    [str(blood_probe), "try", str(config)],
                    capture_output=True,
                    text=True,
                    env=env,
                    timeout=10,
                )
                if probe.stdout.strip() == "WOULDBLOCK":
                    locked = True
                    print("PASS Direction 2 (Rust holds -> Blood got WOULDBLOCK)")
                    break
                time.sleep(0.1)
            assert locked, "Blood lock probe never observed WOULDBLOCK while Rust held the data folder"
        finally:
            if rust_holder.stdin:
                try:
                    rust_holder.stdin.write("\n")
                    rust_holder.stdin.close()
                except OSError:
                    pass
            try:
                rust_holder.wait(timeout=10)
            except subprocess.TimeoutExpired:
                rust_holder.terminate()
                try:
                    rust_holder.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    rust_holder.kill()

        # After Rust exits, Blood must acquire instance.lock cleanly again.
        after = subprocess.run([str(blood_probe), "try", str(config)], capture_output=True, text=True, env=env, timeout=10)
        assert after.returncode == 0 and after.stdout.strip() == "ACQUIRED", f"Lock stayed held after Rust exited: {after.stdout!r} {after.stderr!r}"
        print("PASS Lock released cleanly after Rust exited")


def run_dual_apps(rust_app: Path, blood_app: Path, seed_data: Path | None) -> None:
    """Full dual-app judge (Point 40): both apps in both orders on one copied data folder, documents compared."""
    with tempfile.TemporaryDirectory(prefix="bp-dual-app-") as tmp:
        root = Path(tmp)
        env = isolated_env(root)
        wait_script = root / "hold.json"
        wait_script.write_text(json.dumps([{"say": "READY"}, "wait-input"]), encoding="utf-8")
        quick_script = root / "quick.json"
        quick_script.write_text(json.dumps([{"wait": 50}]), encoding="utf-8")

        for order_name, first_label, first_exe, second_label, second_exe in (
            ("rust-then-blood", "Rust", rust_app, "Blood", blood_app),
            ("blood-then-rust", "Blood", blood_app, "Rust", rust_app),
        ):
            data = root / order_name
            config = config_dir_of(data)
            if seed_data is not None:
                copy_profile_with_redirected_recordings(seed_data, config, data / "copied-recordings")
            else:
                seed_default_profile(config)
            expected_docs, expected_files = snapshot_expected(config)

            # 1. Start first app holding the data folder; confirm second app refuses while first holds it.
            holder = subprocess.Popen(
                [str(first_exe), "--headless", "--data", str(data), "--script", str(wait_script)],
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                encoding="utf-8",
                errors="replace",
                env=env,
            )
            try:
                lock_file = config_dir_of(data) / "instance.lock"
                deadline = time.monotonic() + 15.0
                while time.monotonic() < deadline and not lock_file.exists():
                    assert holder.poll() is None, f"{first_label} exited before creating instance.lock"
                    time.sleep(0.05)
                time.sleep(0.3)
                rival = subprocess.run(
                    [str(second_exe), "--headless", "--data", str(data), "--script", str(quick_script)],
                    capture_output=True,
                    text=True,
                    encoding="utf-8",
                    errors="replace",
                    env=env,
                    timeout=30,
                )
                combined = (rival.stdout + "\n" + rival.stderr).strip()
                expected = IN_USE if second_label == "Rust" else BLOOD_IN_USE
                assert rival.returncode != 0 and expected in combined, (
                    f"{order_name}: {second_label} was NOT refused with IN_USE while {first_label} ran "
                    f"(exit {rival.returncode}):\n{combined}"
                )
                print(f"PASS {order_name}: {second_label} refused while {first_label} held data folder")
            finally:
                holder.terminate()
                try:
                    holder.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    holder.kill()

            # 2. Run first app cleanly (taking a snapshot to catch any unreadable-document notices) and verify nothing expected was lost/altered,
            #    then run second app and verify again.
            snap1 = config / ".dual-app-check-1.json"
            script1 = root / f"{order_name}-1.json"
            script1.write_text(json.dumps([{"wait": 50}, {"snapshot": str(snap1)}]), encoding="utf-8")
            r1 = subprocess.run(
                [str(first_exe), "--headless", "--data", str(data), "--script", str(script1)],
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                env=env,
                timeout=60,
            )
            check_run_clean(r1, snap1, f"{order_name} after {first_label}")
            if snap1.is_file():
                snap1.unlink()
            verify_preserved(expected_docs, expected_files, config, f"{order_name} after {first_label}")

            snap2 = config / ".dual-app-check-2.json"
            script2 = root / f"{order_name}-2.json"
            script2.write_text(json.dumps([{"wait": 50}, {"snapshot": str(snap2)}]), encoding="utf-8")
            r2 = subprocess.run(
                [str(second_exe), "--headless", "--data", str(data), "--script", str(script2)],
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                env=env,
                timeout=60,
            )
            check_run_clean(r2, snap2, f"{order_name} after {second_label}")
            if snap2.is_file():
                snap2.unlink()
            verify_preserved(expected_docs, expected_files, config, f"{order_name} after {second_label}")
            print(
                f"PASS {order_name}: sequential open preserved "
                f"{len(expected_docs)} documents ({sorted(expected_docs)}) and "
                f"{len(expected_files)} recordings ({sorted(expected_files)})"
            )


# What each program changes in turn: a colour scheme, a campaign's name and a page of its own.
ROUNDS = (("Light", "a" * 32, "Named in the first round"), ("Dark", "b" * 32, "Named in the second round"))


def change_script(config: Path, seen: Path, end: Path, scheme: str, recording: str, name: str) -> list:
    """Tells what the program read, changes all three documents through its own events and waits until they are saved."""
    settings = json.loads((config / "settings.json").read_text(encoding="utf-8"))["document"]
    settings["appearance"]["scheme"] = scheme
    frames = {"frames": {"count": 2, "dt": 1 / 60}}
    events = [{"Settings": settings}, {"Note": {"Rename": [recording, name]}}, {"Go": "Analytics"}, {"Pages": "AddPage"}, {"Pages": "Back"}]
    return [frames, {"snapshot": str(seen)}, *(step for event in events for step in ({"app": event}, frames)), "settle", frames, "settle", {"snapshot": str(end)}]


def changed_by(programs: tuple[Path, Path], root: Path, env: dict[str, str], label: str) -> list[dict[str, bytes]]:
    """The seed and each subsequent round on the same folder, as bytes on disk."""
    data = root / f"changed-{label}"
    config = config_dir_of(data)
    seed_default_profile(config)
    folders = (config / "folders.json").read_bytes()
    states = [{name: (config / name).read_bytes() for name in STORED_DOCUMENTS}]
    before = "Dark"
    for number, (program, (scheme, recording, name)) in enumerate(zip(programs, ROUNDS), 1):
        where = f"{label}, round {number}"
        script, seen, end = (config / f".round-{number}-{what}.json" for what in ("script", "seen", "end"))
        script.write_text(json.dumps(change_script(config, seen, end, scheme, recording, name)), encoding="utf-8")
        result = subprocess.run([str(program), "--headless", "--data", str(data), "--script", str(script)], capture_output=True,
                                text=True, encoding="utf-8", errors="replace", env=env, timeout=120)
        check_run_clean(result, seen, where)
        check_run_clean(result, end, where)
        read = json.loads(seen.read_text(encoding="utf-8"))["app"]["settings"]["appearance"]["scheme"]
        assert read == before, f"{where}: the program read the scheme {read!r}, the file held {before!r}"
        before = scheme
        states.append({name: (config / name).read_bytes() for name in STORED_DOCUMENTS})
        assert (config / "folders.json").read_bytes() == folders, f"{where}: folders.json was changed"
    return states


def compare_changed(want: list[dict[str, bytes]], got: list[dict[str, bytes]], label: str) -> None:
    """The documents after each round are the bytes that Rust alone leaves, and every round changed every one of them."""
    assert len(want) == len(got) == 1 + len(ROUNDS), f"{label}: a round is missing"
    for number in range(1, len(want)):
        for name in STORED_DOCUMENTS:
            assert want[number][name] != want[number - 1][name], f"{label}: round {number} never changed {name}, so it proves nothing"
    problems = [f"{name} after round {number} differs from Rust's" for number, (ours, theirs) in enumerate(zip(got, want))
                for name in STORED_DOCUMENTS if ours[name] != theirs[name]]
    if problems:
        raise AssertionError(f"{label}: " + "; ".join(problems))


def exchange_changes(rust_app: Path, blood_app: Path, keep: Path | None = None) -> None:
    """What one program saves, the other reads and saves on, and the files are Rust's to the byte."""
    with tempfile.TemporaryDirectory(prefix="bp-dual-change-") as tmp:
        root = Path(tmp)
        env = isolated_env(root)
        want = changed_by((rust_app, rust_app), root, env, "rust-alone")
        wrong = []
        for label, programs in (("rust-then-blood", (rust_app, blood_app)), ("blood-then-rust", (blood_app, rust_app))):
            try:
                got = changed_by(programs, root, env, label)
                if keep:
                    for number, state in enumerate(zip(want, got)):
                        for side, files in zip(("rust", "got"), state):
                            for name, held in files.items():
                                target = keep / label / f"{number}-{side}-{name}"
                                target.parent.mkdir(parents=True, exist_ok=True)
                                target.write_bytes(held)
                compare_changed(want, got, label)
                print(f"PASS {label}: {', '.join(STORED_DOCUMENTS)} changed by both in turn, each time the bytes Rust writes")
            except AssertionError as error:
                wrong.append(str(error))
        if wrong:
            raise AssertionError("\n".join(wrong))


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--probe-lock", action="store_true", help="Run today's lock-exclusion probe without finished Blood app")
    parser.add_argument("--rust-app", required=True, type=Path)
    parser.add_argument("--blood-probe", type=Path, help="Blood lock probe executable (for --probe-lock)")
    parser.add_argument("--blood-app", type=Path, help="Finished Blood battleplan.exe (for full dual-app mode)")
    parser.add_argument("--seed-data", type=Path, help="Optional copied data folder to seed tests")
    parser.add_argument("--keep", type=Path, help="Where the documents that both programs wrote are laid down")
    args = parser.parse_args(argv)
    if args.probe_lock:
        if not args.blood_probe:
            parser.error("--probe-lock requires --blood-probe")
        probe_lock(args.rust_app.resolve(), args.blood_probe.resolve())
    else:
        if not args.blood_app:
            parser.error("full mode requires --blood-app")
        run_dual_apps(args.rust_app.resolve(), args.blood_app.resolve(), args.seed_data.resolve() if args.seed_data else None)
        exchange_changes(args.rust_app.resolve(), args.blood_app.resolve(), args.keep)
    return 0


if __name__ == "__main__":
    sys.exit(main())
