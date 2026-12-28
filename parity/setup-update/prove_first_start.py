"""The desktop's first start behind an update, with 25 campaigns that the Rust app left in its caches.

Every start has a new private profile below --work, a job of Windows that ends it above 8 GB, and no recorder beside it.

  released   (a stamped program) its window comes, then the campaigns go; closing in the middle ends it at once and well, the next
             start clears the rest, and no second program clears meanwhile
  developer  (a program without a feed) its window comes and nothing goes
  before     what a user met when the recorder cleared: another program clears, the desktop says that the folder is in use and closes

usage, with a screen:
  python tools/blood.py ticket card -- python parity/setup-update/prove_first_start.py
      --app battleplan.exe --probe parity_setup_update.exe --campaign FORM_CACHE/32_HEX --work FOLDER released|developer|before
"""
import argparse
import ctypes as c
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import time
import uuid
from ctypes import wintypes

COUNT = 25
kernel, user = c.WinDLL("kernel32", use_last_error=True), c.WinDLL("user32", use_last_error=True)


class Basic(c.Structure):
    _fields_ = [("process_time", c.c_int64), ("job_time", c.c_int64), ("flags", wintypes.DWORD), ("least", c.c_size_t), ("most", c.c_size_t),
                ("active", wintypes.DWORD), ("affinity", c.c_size_t), ("priority", wintypes.DWORD), ("scheduling", wintypes.DWORD)]


class Limits(c.Structure):
    _fields_ = [("basic", Basic), ("io", c.c_uint64 * 6), ("process", c.c_size_t), ("job", c.c_size_t), ("peak_process", c.c_size_t), ("peak_job", c.c_size_t)]


def bound():
    """This program and all that it starts: 8 GB together, and nothing of it outlives it."""
    kernel.CreateJobObjectW.restype = kernel.GetCurrentProcess.restype = wintypes.HANDLE
    job = wintypes.HANDLE(kernel.CreateJobObjectW(None, None))
    limits = Limits(process=8 << 30, job=8 << 30)
    limits.basic.flags = 0x100 | 0x200 | 0x2000
    if not (kernel.SetInformationJobObject(job, 9, c.byref(limits), c.sizeof(limits))
            and kernel.AssignProcessToJobObject(job, wintypes.HANDLE(kernel.GetCurrentProcess()))):
        raise c.WinError(c.get_last_error())
    return job


def windows_of(pid):
    found = []

    @c.WINFUNCTYPE(c.c_bool, c.c_void_p, c.c_void_p)
    def each(window, _):
        owner = wintypes.DWORD()
        user.GetWindowThreadProcessId(c.c_void_p(window), c.byref(owner))
        if owner.value == pid and user.IsWindowVisible(c.c_void_p(window)):
            name = c.create_unicode_buffer(256)
            user.GetClassNameW(c.c_void_p(window), name, 256)
            found.append((window, name.value))
        return True
    user.EnumWindows(each, 0)
    return found


class Profile:
    def __init__(self, args):
        self.args = args
        self.root = args.work.resolve() / ("BPProof-" + uuid.uuid4().hex)
        self.root.mkdir(parents=True)
        self.env = dict(os.environ, USERPROFILE=str(self.root), TMP=str(self.root), TEMP=str(self.root), SDL_AUDIO_DRIVER="dummy")
        for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE", "BATTLEPLAN_AGENT_DIR"):
            (self.root / name).mkdir()
            self.env[name] = str(self.root / name)
        self.config, self.local = self.root / "APPDATA", self.root / "LOCALAPPDATA"
        self.forms = self.local / "BattlePlan/viewer/form-cache"
        for number in range(COUNT):
            shutil.copytree(args.campaign, self.forms / f"{number:032x}")
        size = sum(file.stat().st_size for file in self.forms.rglob("*") if file.is_file())
        print(f"{COUNT} campaigns, {size} bytes in {self.root}", flush=True)

    def left(self):
        return len(list(self.forms.glob("*")))

    def clear(self):
        return sp.Popen([self.args.probe, "clear-old", self.config, self.local], env=self.env, stdout=sp.PIPE, text=True)

    def refused(self):
        """A second program that wants to clear meanwhile."""
        said = self.clear().communicate(timeout=30)[0]
        assert "instance.lock" in said, f"A second program cleared beside the desktop: {said}"

    def start(self):
        begun = time.perf_counter()
        app = sp.Popen([self.args.app, "--size", "900x600"], cwd=self.args.app.parent, env=self.env, stdout=sp.DEVNULL, stderr=sp.PIPE,
                       text=True, encoding="utf-8", errors="replace")
        seen = []
        while app.poll() is None and not seen and time.perf_counter() - begun < 60:
            seen = windows_of(app.pid)
            time.sleep(.005)
        print(f"{[name for _, name in seen]} after {time.perf_counter() - begun:.2f} s, {self.left()} campaigns left", flush=True)
        return app, seen

    def close(self, app, seen):
        begun = time.perf_counter()
        for window, _ in seen:
            user.PostMessageW(c.c_void_p(window), 0x10, 0, 0)
        said = app.communicate(timeout=60)[1]
        print(f"exit {app.returncode} {time.perf_counter() - begun:.2f} s after closing, {self.left()} campaigns left. {said.strip()[:300]}", flush=True)
        return app.returncode, said


def is_window(seen):
    return any(name == "SDL_app" for _, name in seen)


def released(own):
    app, seen = own.start()
    assert is_window(seen), "The desktop did not come up"
    until = time.monotonic() + 30
    while own.left() == COUNT and time.monotonic() < until:
        time.sleep(.005)
    assert own.left() < COUNT, "The desktop cleared nothing within 30 s of its window"
    own.refused()
    code, _ = own.close(app, seen)
    left = own.left()
    assert code == 0 and 0 < left < COUNT, f"Closing did not end the clearing in the middle: exit {code}, {left} left"
    app, seen = own.start()
    assert is_window(seen), "The next start did not come up"
    until = time.monotonic() + 120
    while own.forms.exists() and time.monotonic() < until:
        time.sleep(.05)
    is_clear = not own.forms.exists()
    code, _ = own.close(app, seen)
    assert is_clear and code == 0, "The next start did not clear the rest"


def developer(own):
    app, seen = own.start()
    assert is_window(seen), "The desktop did not come up"
    own.refused()
    code, _ = own.close(app, seen)
    assert code == 0 and own.left() == COUNT, "A program without a feed cleared something"


def before(own):
    worker = own.clear()
    while not (own.config / "BattlePlan/instance.lock").exists() and worker.poll() is None:
        time.sleep(.005)
    app, seen = own.start()
    code, said = own.close(app, seen)
    worker.communicate(timeout=60)
    assert code != 0 and not is_window(seen) and "data folder" in said, "The desktop was not refused"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("app", "probe", "campaign", "work"):
        parser.add_argument("--" + name, required=True, type=Path)
    parser.add_argument("way", choices=("released", "developer", "before"))
    args = parser.parse_args()
    args.app, args.probe, args.campaign = args.app.resolve(), args.probe.resolve(), args.campaign.resolve()
    if (args.app.parent / "battleplan-recorder.exe").exists():
        sys.exit("Put the desktop alone into a folder: with the recorder beside it, it would start that one")
    job = bound()
    own = Profile(args)
    {"released": released, "developer": developer, "before": before}[args.way](own)
    shutil.rmtree(own.root)
    print("PASS", args.way, flush=True)
    del job


if __name__ == "__main__":
    main()
