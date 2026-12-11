"""The desktop app's edit loop: build it, run a copy with live styles, and rebuild and relaunch it when its source
changes. A save to the design files only restyles the running app; a save under crates/ rebuilds through
`tools/cargo.py --local`, which holds a local slot only while building, and relaunches the app where it was (its
--dev-session file) once the build succeeds. A failed build leaves the running app alone."""

import ctypes as c
import importlib.util
import os
import queue
import shutil
import struct
import subprocess
import sys
import threading
import time
from ctypes import wintypes as w
from pathlib import Path

import machine

ROOT = Path(__file__).resolve().parents[2]
EXE = "battleplan-dev.exe" if os.name == "nt" else "battleplan-dev"
DEV_DYLIBS = (
    "dev_dylib_base",
    "dev_dylib_engine",
    "dev_dylib_viewer",
    "dev_dylib_catalogue",
    "dev_dylib_runtime",
)
DESIGN = ("design/tokens.json", "design/family-styles.json")
BUILD_FILES = ("Cargo.toml", "Cargo.lock", ".cargo/config.toml")
EDITOR_LEFTOVERS = ("~", ".swp", ".swx", ".tmp", ".bak", ".orig", ".rej", ".part", ".snap.new", ".pending-snap")
QUIET = 0.05
STOP_SECONDS = 10


def cargo_args(offline=False):
    return [
        "build",
        *(["--offline"] if offline else []),
        "--profile",
        "dev-app",
        "-p",
        "app-dev",
        "--features",
        "link",
        "--bin",
        "battleplan-dev",
    ]


def build_command(offline=False):
    return [
        sys.executable,
        str(ROOT / "tools" / "cargo.py"),
        "--local",
        *cargo_args(offline=offline),
    ]


def load_cargo_scheduler():
    """Load tools/cargo.py in-process (delegating to any machine-wide installed scheduler) while keeping the local slot lock."""
    tools_dir = str(ROOT / "tools")
    if tools_dir not in sys.path:
        sys.path.insert(0, tools_dir)
    import build_state
    import cargo as cargo_tool

    slot_root = build_state.git_directory("--git-common-dir") / "cargo-slots"
    installed = cargo_tool.load_installed(slot_root) if hasattr(cargo_tool, "load_installed") else None
    return installed or cargo_tool, slot_root


def decide(changed):
    """'rebuild' when a changed file is compiled into the app, 'restyle' when only a design file the running app reads
    itself changed, None for neither. `changed` holds repository paths with forward slashes."""
    verdict = None
    for path in changed:
        name = path.rsplit("/", 1)[-1]
        if name.startswith((".#", "~$")) or name.endswith(EDITOR_LEFTOVERS) or name == "4913":
            continue
        if path in BUILD_FILES or (path.startswith("crates/") and "/target/" not in path):
            return "rebuild"
        if path in DESIGN:
            verdict = "restyle"
    return verdict


def sources(root=ROOT):
    """Every file a rebuild or restyle follows, keyed by repository path, with its modification time and size."""
    found = {}

    def note(path):
        try:
            stat = os.stat(path)
        except OSError:
            return
        found[Path(path).relative_to(root).as_posix()] = (stat.st_mtime_ns, stat.st_size)

    for folder, dirs, files in os.walk(root / "crates"):
        dirs[:] = [name for name in dirs if name != "target" and not name.startswith(".")]
        for name in files:
            note(os.path.join(folder, name))
    for path in (*BUILD_FILES, *DESIGN):
        note(root / path)
    return found


def changed(before, after):
    return sorted(path for path in before.keys() | after.keys() if before.get(path) != after.get(path))


def saved_at(after, paths):
    """When the newest of `paths` was saved, in seconds since the epoch, or now when none is left."""
    return max((after[path][0] / 1e9 for path in paths if path in after), default=time.time())


def saved_at_paths(root, paths):
    """When the newest of `paths` under `root` was saved, by statting only those paths."""
    newest = None
    for rel in paths:
        try:
            mtime = os.stat(root / rel).st_mtime_ns / 1e9
        except OSError:
            continue
        newest = mtime if newest is None or mtime > newest else newest
    return time.time() if newest is None else newest


class Watcher:
    """Watches repository folders and returns changed repository-relative paths without rescanning the tree on Windows."""

    def __init__(self, folders, root=ROOT):
        self.root = Path(root)
        self.handles = []
        self.events = queue.Queue()
        self.closed = False
        self.overflow = False
        if os.name != "nt":
            return
        self.k = c.WinDLL("kernel32", use_last_error=True)
        self.k.CreateFileW.argtypes = [w.LPCWSTR, w.DWORD, w.DWORD, c.c_void_p, w.DWORD, w.DWORD, w.HANDLE]
        self.k.CreateFileW.restype = w.HANDLE
        self.k.ReadDirectoryChangesW.argtypes = [
            w.HANDLE, c.c_void_p, w.DWORD, w.BOOL, w.DWORD, c.POINTER(w.DWORD), c.c_void_p, c.c_void_p,
        ]
        self.k.ReadDirectoryChangesW.restype = w.BOOL
        self.k.CancelIoEx.argtypes = [w.HANDLE, c.c_void_p]
        self.k.CancelIoEx.restype = w.BOOL
        self.k.CloseHandle.argtypes = [w.HANDLE]
        self.k.CloseHandle.restype = w.BOOL
        flags = 0x1 | 0x2 | 0x8 | 0x10
        for folder, subtree in folders:
            folder = Path(folder)
            handle = self.k.CreateFileW(str(folder), 0x0001, 0x1 | 0x2 | 0x4, None, 3, 0x02000000, None)
            if handle in (None, w.HANDLE(-1).value):
                self.close()
                raise OSError(f"cannot watch {folder}: {c.WinError(c.get_last_error())}")
            self.handles.append(handle)
            prefix = "" if folder.resolve() == self.root.resolve() else folder.relative_to(self.root).as_posix() + "/"
            threading.Thread(target=self._watch, args=(handle, prefix, subtree, flags), daemon=True).start()

    def _watch(self, handle, prefix, subtree, flags):
        buf = c.create_string_buffer(65536)
        returned = w.DWORD(0)
        while not self.closed:
            ok = self.k.ReadDirectoryChangesW(handle, buf, len(buf), subtree, flags, c.byref(returned), None, None)
            if not ok or self.closed:
                return
            size = returned.value
            if size == 0:
                self.overflow = True
                self.events.put(None)
                continue
            raw = buf.raw[:size]
            offset = 0
            while offset < size:
                next_offset, _action, name_len = struct.unpack_from("<III", raw, offset)
                name = raw[offset + 12 : offset + 12 + name_len].decode("utf-16-le", "replace").replace("\\", "/")
                rel = prefix + name
                if decide([rel]) is not None:
                    self.events.put(rel)
                if next_offset == 0:
                    break
                offset += next_offset

    def take(self, seconds, quiet):
        """Wait up to `seconds` for a relevant change, drain the `quiet` burst, and return sorted changed paths (or None on overflow/non-Windows)."""
        if not self.handles:
            time.sleep(seconds)
            return None
        try:
            first = self.events.get(timeout=seconds)
        except queue.Empty:
            return []
        found = set()
        if first is None:
            self.overflow = True
        else:
            found.add(first)
        deadline = time.monotonic() + quiet
        while True:
            left = deadline - time.monotonic()
            if left <= 0:
                break
            try:
                item = self.events.get(timeout=left)
            except queue.Empty:
                break
            if item is None:
                self.overflow = True
            else:
                found.add(item)
            deadline = time.monotonic() + quiet
        if self.overflow:
            self.overflow = False
            return None
        return sorted(found)

    def drain(self):
        """Non-blocking drain of relevant paths changed since the last check (None on overflow/non-Windows)."""
        if not self.handles:
            return None
        found = set()
        while True:
            try:
                item = self.events.get_nowait()
            except queue.Empty:
                break
            if item is None:
                self.overflow = True
            else:
                found.add(item)
        if self.overflow:
            self.overflow = False
            return None
        return sorted(found)

    def close(self):
        self.closed = True
        for handle in self.handles:
            self.k.CancelIoEx(handle, None)
            self.k.CloseHandle(handle)
        self.handles = []


def clock():
    now = time.time()
    return time.strftime("%H:%M:%S", time.localtime(now)) + f".{int(now % 1 * 1000):03d}"


def say(text):
    print(f"{clock()} {text}", flush=True)


def stage_compiler(folder):
    """The pinned shader compiler beside the app copy, from the build's cache (installed there once if missing)."""
    spec = importlib.util.spec_from_file_location("ci", ROOT / "tools" / "ci.py")
    ci = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(ci)
    if sys.platform == "win32":
        code = ci.stage_windows_shader_compiler(folder, folder / "shader-compiler.log", root=ROOT)
        if code:
            raise RuntimeError(f"the shader compiler did not install: {folder / 'shader-compiler.log'}")


def rust_sysroot_libs():
    """Directory holding Rust's shared std library (std-*.dll on Windows, libstd-*.so on Linux)."""
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    host = subprocess.check_output(["rustc", "-vV"], text=True)
    triple = next(line.split(":", 1)[1].strip() for line in host.splitlines() if line.startswith("host:"))
    return sysroot / "lib" / "rustlib" / triple / "lib"


def sync_file(source, destination):
    """Copy `source` to `destination` only when its mtime or size changed."""
    src_stat = source.stat()
    try:
        dst_stat = destination.stat()
        if (dst_stat.st_mtime_ns, dst_stat.st_size) == (src_stat.st_mtime_ns, src_stat.st_size):
            return
    except OSError:
        pass
    shutil.copy2(source, destination)


def stage_dev_libs(exe, folder, sysroot_libs):
    """Copy the dev dylibs (which Cargo places beside the built binary) and Rust's shared std library beside the copied binary, skipping unchanged files."""
    if os.name == "nt":
        for stem in DEV_DYLIBS:
            lib = exe.parent / f"{stem}.dll"
            if lib.is_file():
                sync_file(lib, folder / lib.name)
        for std_dll in sysroot_libs.glob("std-*.dll"):
            sync_file(std_dll, folder / std_dll.name)
    else:
        for stem in DEV_DYLIBS:
            lib = exe.parent / f"lib{stem}.so"
            if lib.is_file():
                sync_file(lib, folder / lib.name)
        for std_so in sysroot_libs.glob("libstd-*.so"):
            sync_file(std_so, folder / std_so.name)


def stage(exe, folder, sysroot_libs):
    """A runnable copy of the built app in `folder`: the binary, the dev dylibs, Rust's std library and the shader compiler."""
    folder.mkdir(parents=True, exist_ok=True)
    shutil.copy2(exe, folder / EXE)
    stage_dev_libs(exe, folder, sysroot_libs)
    if not all((folder / name).is_file() for name in ("dxcompiler.dll", "dxil.dll")) and sys.platform == "win32":
        stage_compiler(folder)
    return folder / EXE


def environment(folder, base=None):
    """The environment a copy staged in `folder` runs with."""
    env = dict(os.environ if base is None else base)
    if sys.platform == "win32":
        env.setdefault("WGPU_BACKEND", "vulkan")
    else:
        existing = env.get("LD_LIBRARY_PATH", "")
        env["LD_LIBRARY_PATH"] = f"{folder}:{existing}" if existing else str(folder)
    return env


class App:
    """The running copy of the app. Two copies take turns, so a new build is copied while the old one still runs and the
    app is down only between stopping one and starting the next."""

    def __init__(self, folder):
        self.folder = folder
        self.turn = None
        self.job = self.process = None
        self.copied = None
        self.saved = None
        self.closed = False
        self.sysroot_libs = rust_sysroot_libs()

    def running(self):
        return self.process is not None and self.process.poll() is None

    def current(self, exe):
        stat = exe.stat()
        return self.running() and self.copied == (stat.st_mtime_ns, stat.st_size)

    def launch(self, exe, arguments):
        turn = "b" if self.turn == "a" else "a"
        folder = self.folder / turn
        stat = exe.stat()
        staged = stage(exe, folder, self.sysroot_libs)
        started = time.monotonic()
        self.stop()
        command = [str(staged), *arguments]
        options = {"cwd": folder, "stdout": subprocess.PIPE, "stderr": subprocess.STDOUT, "stdin": subprocess.DEVNULL, "env": environment(folder)}
        if os.name == "nt":
            self.job = machine.OwnedJob()
            self.job.configure(affinity=0, priority=0x20, kill_on_close=True)
            self.process = self.job.start(command, **options)
        else:
            self.process = subprocess.Popen(command, start_new_session=True, **options)
        self.turn, self.copied = turn, (stat.st_mtime_ns, stat.st_size)
        say(f"app started from {folder / EXE} ({(time.monotonic() - started) * 1000:.0f} ms to stop the old one and start it)")
        threading.Thread(target=self.pump, args=(self.process,), daemon=True).start()

    def pump(self, process):
        for raw in process.stdout:
            line = raw.decode("utf-8", "replace").rstrip()
            after = f" [{time.time() - self.saved:.1f} s after the save]" if self.saved and ("window shown" in line or "restored" in line) else ""
            say(f"app | {line}{after}")
        code = process.wait()
        if not getattr(process, "stopped", False):
            say(f"app exited with {code}" + ("; the dev run ends with it" if code == 0 else "; a successful rebuild starts it again"))
            self.closed = code == 0

    def stop(self):
        if not self.running():
            return
        self.process.stopped = True
        if self.job:
            self.job.terminate()
            self.job.wait_empty(STOP_SECONDS)
            self.job.close()
            self.job = None
        else:
            self.process.terminate()
        self.process.wait(STOP_SECONDS)


def build(scheduler=None, offline=False):
    started = time.monotonic()
    if scheduler is not None:
        cargo_tool, slot_root = scheduler
        prev_cwd = os.getcwd()
        os.chdir(ROOT)
        try:
            args = cargo_args(offline=offline)
            with cargo_tool.admission(slot_root, lambda: False, heavy=cargo_tool.is_heavy_build(args)) as slot:
                code = cargo_tool.run_local(args, slot)
        finally:
            os.chdir(prev_cwd)
    else:
        code = subprocess.call(build_command(offline=offline), cwd=ROOT)
    return code == 0, time.monotonic() - started


def built():
    """The dev app as the last build left it."""
    return ROOT / "target" / "dev-app" / EXE


def run(folder, arguments, first):
    """Builds and runs the app from `folder` until its window is closed or the loop is interrupted. `arguments` go to every
    launch and `first` only to the first."""
    exe = built()
    watcher = Watcher([(ROOT / "crates", True), (ROOT / "design", False), (ROOT, False), (ROOT / ".cargo", False)])
    scheduler = load_cargo_scheduler()
    app = App(folder)
    before = None if watcher.handles else sources()
    say(f"building the app; then it runs with live styles from {ROOT / 'design'}")
    pending = True
    offline = False
    try:
        while not app.closed:
            if pending:
                pending = False
                ok, seconds = build(scheduler=scheduler, offline=offline)
                while True:
                    late = watcher.drain()
                    if late is None:
                        after = sources()
                        late = changed(before or after, after)
                        before = after
                    if decide(late) != "rebuild":
                        break
                    say(f"{', '.join(late)} changed during the build: building again")
                    late_offline = not any(path in BUILD_FILES for path in late)
                    ok, more = build(scheduler=scheduler, offline=late_offline)
                    seconds += more
                if not ok:
                    say(f"build failed after {seconds:.1f} s; the app keeps running")
                elif app.current(exe):
                    say(f"built in {seconds:.1f} s; the app is unchanged and keeps running")
                else:
                    say(f"built in {seconds:.1f} s")
                    app.launch(exe, [*arguments, *(first if app.turn is None else [])])
            diff = watcher.take(1.0, QUIET)
            if diff is None:
                after = sources()
                diff = changed(before or after, after)
                before = after
                saved = saved_at(after, diff)
            else:
                if not diff:
                    continue
                saved = saved_at_paths(ROOT, diff)
            verdict = decide(diff)
            if verdict == "restyle":
                say(f"{', '.join(diff)} saved: the running app restyles itself")
            elif verdict == "rebuild":
                app.saved = saved
                offline = not any(path in BUILD_FILES for path in diff)
                say(f"{', '.join(diff[:4])}{' …' if len(diff) > 4 else ''} saved: rebuilding")
                pending = True
    except KeyboardInterrupt:
        say("stopped")
    finally:
        app.stop()
        watcher.close()
    return 0
