"""A command line of another version beside the app: does a developer tool that it gives to the app come to an end?

    python parity/points-14-pair.py BATTLEPLAN_EXE [OLD_BATTLEPLAN_CLI_EXE]

Without an old command line a copy of the app stands in for it: under that name it gives every tool back to the command line beside it, as an old one gives it back to the app. All programs stay inside a job of
Windows that lets five live at once with 8 GiB between them and ends with this script."""
import ctypes, json, shutil, subprocess, sys, tempfile, time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / "tools" / "local"), str(ROOT / "tools" / "blood")]
import inputs
import machine

AT_ONCE, IN_ALL, SECONDS = 5, 4, 60


def only_so_many(job):
    limits = machine.ExtendedJobLimits()
    limits.basic.flags = 0x2000 | 0x8 | 0x200  # KILL_ON_JOB_CLOSE, ACTIVE_PROCESS, JOB_MEMORY
    limits.basic.active_limit = AT_ONCE
    limits.job_memory = 8 << 30
    machine.checked(job.k.SetInformationJobObject(job.handle, 9, ctypes.byref(limits), ctypes.sizeof(limits)))
    active = machine.ExtendedJobLimits()
    machine.checked(job.k.QueryInformationJobObject(job.handle, 9, ctypes.byref(active), ctypes.sizeof(active), None))
    if (active.basic.flags & limits.basic.flags != limits.basic.flags
            or active.basic.active_limit != AT_ONCE or active.job_memory != limits.job_memory):
        raise RuntimeError("Windows did not apply the process and memory limits")


def main(app, old=None):
    app = Path(app).resolve()
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        for library in app.parent.glob("*.dll"):
            shutil.copy2(library, folder)
        shutil.copy2(app, folder / "battleplan.exe")
        shutil.copy2(old or app, folder / "battleplan-cli.exe")
        job = machine.OwnedJob()
        try:
            only_so_many(job)
            environment = inputs.private(folder / "private")
            child = job.start([str(folder / "battleplan-cli.exe"), "dev", "finalize", str(folder / "none")], env=environment, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            most, until = 0, time.monotonic() + SECONDS
            while child.poll() is None and time.monotonic() < until and most < AT_ONCE:
                most = max(most, job.active())
                time.sleep(0.02)
            ended = child.poll() is not None
            started = machine.job_accounting(job.k, job.handle).processes
            job.terminate()
            job.wait_empty(10)
            said = child.communicate()[0].decode("utf-8", "replace").strip()
        finally:
            job.close()
    lines = said.splitlines()
    error = json.loads(lines[-1]).get("error") if lines and lines[-1].startswith("{") else None
    fine = ended and child.returncode != 0 and started <= IN_ALL and error is not None and "belongs to another version" in error["message"]
    print("PASS" if fine else "FAIL", f"{started} programs, ended: {ended}, exit {child.returncode},", error["message"] if error else said[-300:])
    return 0 if fine else 1


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
