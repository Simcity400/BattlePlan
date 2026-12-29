"""Identify the running CLI, its recording processes and the collector mapped in the game."""
import ctypes as c
from ctypes import wintypes as w
import hashlib
import json
from pathlib import Path
import shutil

import machine

CLI = "battleplan-cli.exe"
RECORDER = "battleplan-recorder.exe"
APP = "battleplan.exe"
DLL = "collector.dll"
MANIFEST = "programs.json"
RUNTIME = ("SDL3.dll", "wgpu_native.dll")


def digest(path):
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def version(path):
    api = c.WinDLL("version")
    size = api.GetFileVersionInfoSizeW(str(path), None)
    if not size:
        return "unversioned"
    data = c.create_string_buffer(size)
    machine.checked(api.GetFileVersionInfoW(str(path), 0, size, data))
    fixed = c.POINTER(w.DWORD)()
    length = w.UINT()
    machine.checked(api.VerQueryValueW(data, "\\", c.byref(fixed), c.byref(length)))
    return ".".join(str(value) for word in (fixed[2], fixed[3]) for value in (word >> 16, word & 65535))


def build_options(parser):
    programs = parser.add_mutually_exclusive_group(required=True)
    programs.add_argument("--ship-programs", help="Blood recorder and CLI directory")
    programs.add_argument("--rust-programs", action="store_true", help="deliberately run Rust programs with our DLL")


def ship_programs(asked):
    if bool(asked.ship_programs) == bool(asked.rust_programs):
        raise SystemExit("ship requires --ship-programs DIR or explicit --rust-programs")
    today = Path(asked.programs)
    if asked.rust_programs:
        return today
    ship = Path(asked.ship_programs)
    for name in (CLI, RECORDER):
        if digest(ship / name) == digest(today / name):
            raise SystemExit(f"--ship-programs contains Rust's {name}, use --rust-programs for this experiment")
    image = (ship / RECORDER).read_bytes()
    if b"--recorder-helper" not in image:
        raise SystemExit(f"{ship / RECORDER} lacks Blood's --recorder-helper entry point")
    for name in RUNTIME:
        if name.encode() in image and not (ship / name).is_file():
            raise SystemExit(f"missing {ship / name} required by {RECORDER}")
    return ship


def stage(programs, folder, rust):
    for name in (CLI, RECORDER, APP) if rust else (CLI, RECORDER):
        shutil.copy(programs / name, folder / name)
    for name in RUNTIME:
        if (programs / name).is_file():
            shutil.copy(programs / name, folder / name)


def manifest(root):
    path = root / MANIFEST
    if not path.is_file():
        raise RuntimeError("missing program identities: build with --ship-programs DIR or --rust-programs")
    return json.loads(path.read_text(encoding="utf-8"))


def command(root, flavour):
    # Drive the Blood recorder directly so the harness owns the process that
    # records. The installed CLI also starts it for the recorder's developer tools.
    if flavour == "today":
        return CLI
    return manifest(root)["entry"]


def save(folder, rust, flavours, *, standin=False):
    """Bind the build's declared provenance to content. Session copies keep the same hash."""
    entries = {}
    for flavour in flavours:
        for name in (CLI, RECORDER, APP, DLL):
            path = folder / f"bin_{flavour}" / name
            if not path.is_file():
                continue
            owner = "Rust" if flavour == "today" or name == APP or (rust and name != DLL) else "Blood"
            if standin:
                owner = "stand-in"
            sha = digest(path)
            if sha in entries and entries[sha] != owner:
                raise SystemExit(f"{path} is identical to a {entries[sha]} binary")
            entries[sha] = owner
    entry = CLI if rust or standin else RECORDER
    (folder / MANIFEST).write_text(json.dumps({"entry": entry, "images": entries}, indent=2), encoding="utf-8")


def process_path(k, pid):
    handle = machine.checked(k.OpenProcess(0x1000, False, pid))
    try:
        length = w.DWORD(32768)
        name = c.create_unicode_buffer(length.value)
        machine.checked(k.QueryFullProcessImageNameW(handle, 0, name, c.byref(length)))
        return Path(name.value)
    finally:
        k.CloseHandle(handle)


class Images:
    """The Rust CLI runs battleplan.exe. Blood's CLI can be its own recorder and helper."""

    def __init__(self, run, flavour):
        self.run = run
        self.k = machine.kernel32()
        build = manifest(run.made)
        self.images = build["images"]
        self.program = "Rust" if flavour == "today" or build["entry"] == CLI else "Blood"
        self.collector = "Rust" if flavour == "today" else "Blood"
        if set(self.images.values()) == {"stand-in"}:
            self.program = self.collector = "stand-in"
        elif flavour == "today" and run.programs(flavour) != run.made / "bin_today":
            # trace_day supplies instrumented Rust programs before the child starts.
            for name in (CLI, RECORDER, APP, DLL):
                self.images[digest(run.programs(flavour) / name)] = "Rust"

    def identify(self, role, pid, path, expected):
        sha = digest(path)
        owner = self.images.get(sha, "unknown")
        self.run.say(f"IDENTITY {self.run.folder.name} {role} pid={pid} {owner} version={version(path)} sha256={sha} image={path}")
        if owner == "unknown" or (expected and owner != expected):
            raise RuntimeError(f"{role} expected {expected or 'a known image'}, got {owner} at {path}")
        return owner

    def starting(self, pid):
        # Inspect the suspended process even when an attachment is refused immediately.
        path = process_path(self.k, pid)
        self.identify("CLI" if self.program == "Rust" else "CLI/recorder", pid, path, self.program)

    def attached(self, recording, taking_over):
        run = self.run
        if recording:
            expected = "stand-in" if self.program == "stand-in" else "Rust"
            self.identify("clock CLI", run.clock.pid, process_path(self.k, run.clock.pid), expected)
        live = machine.job_pids(self.k, run.recorder_job.handle)
        if run.recorder.pid not in live:
            raise RuntimeError("the recorder CLI left before its identity could be checked")
        found_app = False
        for pid in live:
            if pid == run.recorder.pid:
                continue
            path = process_path(self.k, pid)
            if path.name.lower() in (CLI, APP, RECORDER):
                self.identify("recorder/helper", pid, path, self.program)
                found_app |= path.name.lower() == APP
        collectors = run.game.collectors()
        owner = None
        for path in collectors:
            expected = self.collector if recording and not taking_over else None
            owner = self.identify("collector", run.game.process, path, expected)
        if recording and len(collectors) != 1:
            raise RuntimeError(f"expected one loaded collector, found {collectors}")
        if recording and self.program == "Rust" and not found_app:
            raise RuntimeError("the Rust CLI's battleplan.exe recorder is missing")
        return owner
