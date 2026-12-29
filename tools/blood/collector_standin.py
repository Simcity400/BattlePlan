"""Windows peers for command tables. Controls talks to the actual recorder.

For the calls which would find a running game, the installed CLI instead
starts the Z4 test launcher in its private recorder directory. Each invocation
leaves its arguments beside the fixture for the table to inspect.
"""
import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import shutil
import sys
import threading
import uuid


class Controls:
    """A collector acknowledges a refresh token and publishes completion only on detach."""

    def __init__(self, folder):
        self.session = folder / "session"
        self.session.mkdir(parents=True)
        name = rf"Local\battleplan-asks-{uuid.uuid4()}"
        active = {"session_dir": str(self.session), "process_start_time": 1,
                  "recorder_pid": os.getpid(), "detach_event": name}
        (folder / "active.json").write_text(json.dumps(active), encoding="utf-8")
        kernel = self.kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.CreateEventW.argtypes = [ctypes.c_void_p, wintypes.BOOL, wintypes.BOOL, wintypes.LPCWSTR]
        kernel.CreateEventW.restype = wintypes.HANDLE
        kernel.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
        kernel.CloseHandle.argtypes = [wintypes.HANDLE]
        self.event = kernel.CreateEventW(None, False, False, name)
        if not self.event:
            raise ctypes.WinError(ctypes.get_last_error())
        self.error = None
        self.done = threading.Event()
        self.thread = threading.Thread(target=self.serve, daemon=True)
        self.thread.start()

    def serve(self):
        try:
            while not self.done.is_set():
                waited = self.kernel.WaitForSingleObject(self.event, 50)
                if waited == 0:
                    completed = {"partial": False, "issues": [], "detach_requested": True,
                                 "detached": True, "process_exited": False, "drain_complete": True}
                    temporary = self.session / "completed.tmp"
                    temporary.write_text(json.dumps(completed), encoding="utf-8")
                    temporary.rename(self.session / "completed.json")
                    return
                if waited != 258:  # WAIT_TIMEOUT
                    raise ctypes.WinError(ctypes.get_last_error())
                if not (self.session / "received").exists():
                    for request in (self.session / "refresh-requests").glob("*.request"):
                        token = request.read_text(encoding="ascii")
                        if not token or request.stem != token:
                            raise ValueError("refresh request has the wrong token")
                        (self.session / "received").write_text(token, encoding="ascii")
                        request.with_suffix(".ack").write_text(token, encoding="ascii")
        except Exception as error:
            self.error = error

    def close(self):
        self.done.set()
        self.thread.join()
        self.kernel.CloseHandle(self.event)
        if self.error:
            raise self.error


def live(folder, programs):
    """Use Z4's argument-forwarding executable, never its game role."""
    import blood

    launcher = Path(__file__).with_name("recorder_standin.c")
    target = folder / "battleplan-recorder.exe"
    compiled = programs.run([blood.llvm("clang"), "--target=x86_64-pc-windows-msvc", "-std=c17",
                             "-DUNICODE", "-D_CRT_SECURE_NO_WARNINGS", str(launcher),
                             "-luser32", "-Wl,/subsystem:windows", "-o", str(target)], 120, cwd=folder)
    compiled.check_returncode()
    return {"BATTLEPLAN_RECORDER_DIR": str(folder), "STANDIN_PYTHON": sys.executable,
            "STANDIN_ROLES": str(Path(__file__).resolve())}


def answer(executable, group, tool, *args):
    """Only the recorder side of the process boundary. The CLI and MCP server are real."""
    root = Path(executable).parent
    fixture = json.loads((root / "collector.json").read_bytes())
    if group != "dev":
        raise ValueError(group)
    with (root / "calls.jsonl").open("a", encoding="utf-8") as log:
        print(json.dumps([group, tool, *args]), file=log)

    def destination(option):
        path = Path(args[args.index(option) + 1]).resolve()
        if not path.is_relative_to(root.resolve()):
            raise ValueError("outside the test directory")
        return path

    if tool == "features":
        print("features: collector-stand-in")
    elif tool == "record":
        out = destination("--out")
        out.mkdir()
        shutil.copyfile(root / "source.battleplan", out / "sample.battleplan")
        print(f"Paradox user folder: {destination('--user-dir')}")
    elif tool == "clock":
        if args != ("--pid", str(fixture["pid"])):
            raise ValueError("wrong process")
        print(json.dumps({"ready": True, "withheld": fixture["withheld"]}))
        for _ in sys.stdin:
            print(json.dumps({"clock": fixture["clock"], "withheld": fixture["withheld"]}))
    elif tool == "ship-name-witness":
        path = destination("--report")
        if "--paused" not in args or int(args[args.index("--hour") + 1]) != fixture["clock"]["hour"]:
            raise ValueError("wrong paused hour")
        data = {"method": "guarded_retained_ship_display_cache", "before": fixture["clock"],
                "after": fixture["clock"], "ships": fixture["ships"], "branch": int(args[args.index("--branch") + 1])}
        path.write_text(json.dumps(data), encoding="utf-8")
        print(f"Ship-name witness: {len(data['ships'])} ships, 0 refused; 0 report refusals. Report: {path}")
    elif tool == "movement-oracle":
        path = destination("--report")
        path.write_text(json.dumps(fixture["movement"]), encoding="utf-8")
        print(f"Report: {path} (0.0 s)")
    elif tool == "oracle":
        if Path(args[0]).read_bytes() != (root / "source.battleplan").read_bytes():
            raise ValueError("wrong recording")
        if Path(args[1]).read_text(encoding="utf-8") != fixture["save"]:
            raise ValueError("wrong save")
        print(fixture["comparison"])
    else:
        raise ValueError(tool)
    print(json.dumps({"command": f"dev {tool}", "schemaVersion": 3, "unstable": True,
                      "ok": True, "result": {"exitCode": 0}}))


if __name__ == "__main__":
    answer(*sys.argv[1:])
