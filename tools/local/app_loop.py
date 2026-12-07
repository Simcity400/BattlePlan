"""The desktop app's edit loop: build it, run a copy with live styles, and rebuild and relaunch it when its source
changes. A save to the design files only restyles the running app; a save under crates/ rebuilds through
`tools/cargo.py --local`, which holds a local slot only while building, and relaunches the app where it was (its
--dev-session file) once the build succeeds. A failed build leaves the running app alone."""

import ctypes as c
import importlib.util
import os
import shutil
import subprocess
import sys
import threading
import time
from ctypes import wintypes as w
from pathlib import Path

import machine

ROOT = Path(__file__).resolve().parents[2]
EXE = "battleplan.exe" if os.name == "nt" else "battleplan"
DESIGN = ("design/tokens.json", "design/family-styles.json")
BUILD_FILES = ("Cargo.toml", "Cargo.lock", ".cargo/config.toml")
EDITOR_LEFTOVERS = ("~", ".swp", ".swx", ".tmp", ".bak", ".orig", ".rej", ".part", ".snap.new", ".pending-snap")
QUIET = 0.3
STOP_SECONDS = 10


def build_command():
    return [sys.executable, str(ROOT / "tools" / "cargo.py"), "--local", "build", "--release", "-p", "app-shell", "--bin", "battleplan"]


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


class Watcher:
    """Waits for a change under the folders it was given: a change notification on Windows, a poll elsewhere."""

    def __init__(self, folders):
        self.handles = []
        if os.name != "nt":
            return
        self.k = c.WinDLL("kernel32", use_last_error=True)
        self.k.FindFirstChangeNotificationW.argtypes = [w.LPCWSTR, w.BOOL, w.DWORD]
        self.k.FindFirstChangeNotificationW.restype = w.HANDLE
        self.k.FindNextChangeNotification.argtypes = self.k.FindCloseChangeNotification.argtypes = [w.HANDLE]
        self.k.WaitForMultipleObjects.argtypes = [w.DWORD, c.POINTER(w.HANDLE), w.BOOL, w.DWORD]
        for folder, subtree in folders:
            handle = self.k.FindFirstChangeNotificationW(str(folder), subtree, 0x1 | 0x2 | 0x8 | 0x10)
            if handle in (None, w.HANDLE(-1).value):
                self.close()
                raise OSError(f"cannot watch {folder}: {c.WinError(c.get_last_error())}")
            self.handles.append(handle)

    def wait(self, seconds):
        """True when something changed within `seconds` (always after the wait where there are no notifications)."""
        if not self.handles:
            time.sleep(seconds)
            return True
        found = self.k.WaitForMultipleObjects(len(self.handles), (w.HANDLE * len(self.handles))(*self.handles), False, int(seconds * 1000))
        if found < len(self.handles):
            self.k.FindNextChangeNotification(self.handles[found])
            return True
        return False

    def close(self):
        for handle in self.handles:
            self.k.FindCloseChangeNotification(handle)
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

    def running(self):
        return self.process is not None and self.process.poll() is None

    def current(self, exe):
        stat = exe.stat()
        return self.running() and self.copied == (stat.st_mtime_ns, stat.st_size)

    def launch(self, exe, arguments):
        turn = "b" if self.turn == "a" else "a"
        folder = self.folder / turn
        folder.mkdir(parents=True, exist_ok=True)
        stat = exe.stat()
        shutil.copy2(exe, folder / EXE)
        if not all((folder / name).is_file() for name in ("dxcompiler.dll", "dxil.dll")) and sys.platform == "win32":
            stage_compiler(folder)
        started = time.monotonic()
        self.stop()
        command = [str(folder / EXE), *arguments]
        options = {"cwd": folder, "stdout": subprocess.PIPE, "stderr": subprocess.STDOUT, "stdin": subprocess.DEVNULL}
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


def build():
    started = time.monotonic()
    code = subprocess.call(build_command(), cwd=ROOT)
    return code == 0, time.monotonic() - started


def run(folder, arguments, first):
    """Builds and runs the app from `folder` until its window is closed or the loop is interrupted. `arguments` go to every
    launch and `first` only to the first."""
    exe = ROOT / "target" / "release" / EXE
    watcher = Watcher([(ROOT / "crates", True), (ROOT / "design", False), (ROOT, False), (ROOT / ".cargo", False)])
    app = App(folder)
    before = sources()
    say(f"building the app; then it runs with live styles from {ROOT / 'design'}")
    pending = True
    try:
        while not app.closed:
            if pending:
                pending = False
                ok, seconds = build()
                while True:
                    after = sources()
                    late, before = changed(before, after), after
                    if decide(late) != "rebuild":
                        break
                    say(f"{', '.join(late)} changed during the build: building again")
                    ok, more = build()
                    seconds += more
                if not ok:
                    say(f"build failed after {seconds:.1f} s; the app keeps running")
                elif app.current(exe):
                    say(f"built in {seconds:.1f} s; the app is unchanged and keeps running")
                else:
                    say(f"built in {seconds:.1f} s")
                    app.launch(exe, [*arguments, *(first if app.turn is None else [])])
            if not watcher.wait(1.0):
                continue
            while watcher.wait(QUIET):
                pass
            after = sources()
            diff, before = changed(before, after), after
            verdict = decide(diff)
            if verdict == "restyle":
                say(f"{', '.join(diff)} saved: the running app restyles itself")
            elif verdict == "rebuild":
                app.saved = saved_at(after, diff)
                say(f"{', '.join(diff[:4])}{' …' if len(diff) > 4 else ''} saved: rebuilding")
                pending = True
    except KeyboardInterrupt:
        say("stopped")
    finally:
        app.stop()
        watcher.close()
    return 0
