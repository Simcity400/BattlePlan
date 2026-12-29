"""Programs that end with the tool that started them, and with it everything they start themselves (Python 3.11+).

A tool that is stopped in the middle must not leave its programs behind: they would hold its folder, and whoever cleaned up
after it would have to guess whose they are. On Windows all of them lie in one job of this tool. The system ends the job when
the tool goes, however it goes, and nobody else's program is ever in it. None of them may take more than MEMORY there, and one
that begins more than PROCESSES beside each other is ended with all of them.
Elsewhere they form groups that `end` stops.
"""
import concurrent.futures
import contextlib
import os
from pathlib import Path
import signal
import subprocess
import sys
import threading
import time

sys.path[:0] = [str(Path(__file__).resolve().parents[1] / "local")]

NORMAL = 0x20
# On 26 December 2026 an app under test grew to 38 GB and took the computer down with everything on it. The Rust app never needed 3 GB for a page.
MEMORY = 8 << 30
# On 28 December 2026 an app and a command line of different ages began each other without end. The parts of the sweep need 12 at the most.
PROCESSES = 64
ENDS_WITHIN = 30
TURN = 180
YOUNG = 45
GIB = 1 << 30
SPARE, SHARE = 6 * GIB, 4 * GIB
# What each closed job of this process took at the most, for whoever plans how many fit beside each other.
PEAKS = []
# What notes the functions that the programs run (touched.py), or None.
WATCH = None


def promised():
    """The bytes that the system can still promise to programs."""
    if os.name == "nt":
        import machine

        return machine.memory_status(machine.kernel32(), strict=False).available_file
    return next(int(line.split()[1]) << 10 for line in Path("/proc/meminfo").read_text().splitlines() if line.startswith("MemAvailable"))


def idle():
    """The time that the processors had nothing to do and all their time so far, in one unit. (0, 0) where that is not known."""
    if os.name == "nt":
        import machine

        return machine.system_times(machine.kernel32(), strict=False)[:2]
    fields = [int(part) for part in Path("/proc/stat").read_text().split("\n", 1)[0].split()[1:9]]
    return fields[3] + fields[4], sum(fields)


def room(young):
    """Whether one more app fits. Those begun a moment ago haven't taken their memory yet, so each still counts whole."""
    return promised() >= SPARE + SHARE * (1 + young)


def beside(names, run, ticket, count, turn=TURN, fits=room):
    """Runs parts, up to `count` beside each other while memory lasts and always one, and gives what `run` says of each as it ends.
    After `turn` seconds no other begins, and when the last has ended the ticket is given back for a moment, so that whoever wants
    to time something is let in."""
    waiting = list(names)
    with concurrent.futures.ThreadPoolExecutor(count) as pool:
        while waiting:
            with ticket():
                until, running = time.monotonic() + turn, {}
                while running or waiting and time.monotonic() < until:
                    now = time.monotonic()
                    while waiting and now < until and len(running) < count and (not running or fits(sum(now - began < YOUNG for began in running.values()))):
                        running[pool.submit(run, waiting.pop(0))] = now
                    done = concurrent.futures.wait(running, timeout=0.2, return_when=concurrent.futures.FIRST_COMPLETED).done if running else ()
                    for each in done:
                        del running[each]
                        yield each.result()


class Limits:
    """Hard job limits also cover the app's children. Report Windows' actual limit notification."""

    def __init__(self, job, gib):
        import ctypes as c
        from ctypes import wintypes as w
        import machine

        self.job, self.gib, self.hit = job, gib, None
        kernel = job.k
        kernel.CreateIoCompletionPort.argtypes = [w.HANDLE, w.HANDLE, c.c_size_t, w.DWORD]
        kernel.CreateIoCompletionPort.restype = w.HANDLE
        kernel.GetQueuedCompletionStatus.argtypes = [w.HANDLE, c.POINTER(w.DWORD), c.POINTER(c.c_size_t), c.POINTER(c.c_void_p), w.DWORD]
        kernel.PostQueuedCompletionStatus.argtypes = [w.HANDLE, w.DWORD, c.c_size_t, c.c_void_p]
        self.port = machine.checked(kernel.CreateIoCompletionPort(-1, None, 0, 1))
        association = (w.HANDLE * 2)(1, self.port)
        try:
            machine.checked(kernel.SetInformationJobObject(job.handle, 7, association, c.sizeof(association)))
        except Exception:
            kernel.CloseHandle(self.port)
            raise
        self.watcher = threading.Thread(target=self.watch, daemon=True)
        self.watcher.start()

    def watch(self):
        import ctypes as c

        code, key, pid = c.c_ulong(), c.c_size_t(), c.c_void_p()
        while self.job.k.GetQueuedCompletionStatus(self.port, c.byref(code), c.byref(key), c.byref(pid), 0xFFFFFFFF):
            if not key.value:
                return
            if code.value in (3, 10):  # JOB_OBJECT_MSG_ACTIVE_PROCESS_LIMIT, JOB_OBJECT_MSG_JOB_MEMORY_LIMIT
                self.hit = f"{PROCESSES} processes" if code.value == 3 else f"{self.gib} GiB memory"
                self.job.terminate()
                return

    def close(self):
        self.job.k.PostQueuedCompletionStatus(self.port, 0, 0, None)
        self.watcher.join()
        self.job.k.CloseHandle(self.port)
        if self.hit:
            raise MemoryError(f"Windows job hit its limit of {self.hit}")


def process_memory_limit(memory_gib=None):
    return MEMORY if memory_gib is None else memory_gib << 30


class Programs:
    def __init__(self, memory_gib=None):
        self.started, self.job, self.took = [], None, None
        self.limit = None
        if os.name == "nt":
            import machine

            self.job = machine.OwnedJob()
            try:
                if memory_gib is not None and (type(memory_gib) is not int or memory_gib < 1):
                    raise ValueError("memoryGiB must be a positive integer")
                self.limit = Limits(self.job, memory_gib)
                self.job.configure(affinity=0, priority=NORMAL, kill_on_close=True, memory=process_memory_limit(memory_gib), job_memory=(memory_gib or 0) << 30, processes=PROCESSES)
            except Exception:
                self.__exit__()
                raise

    def start(self, command, **options):
        if self.job is not None:
            return WATCH.start(self.job, command, **options) if WATCH else self.job.start(command, **options)
        self.started.append(subprocess.Popen(command, start_new_session=True, **options))
        return self.started[-1]

    def run(self, command, seconds, **options):
        """What `subprocess.run` gives, with both streams. A program that has not ended by then is ended with all it started,
        and `subprocess.TimeoutExpired` says so."""
        program = self.start(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, **options)
        try:
            said, wrong = program.communicate(timeout=seconds)
        except BaseException:
            self.end()
            program.communicate()
            raise
        return subprocess.CompletedProcess(command, program.returncode, said, wrong)

    def worked(self):
        """The seconds of a processor that they have used so far, those that have ended included. Known on Windows only; elsewhere 0."""
        return self.took if self.took is not None else self.job.usage()[0] if self.job is not None else 0

    def peak(self):
        """The most memory that they had together so far, in bytes. Known on Windows only; elsewhere 0."""
        return self.job.usage()[1] if self.job is not None else 0

    def end(self):
        """Ends whatever of it still runs, and says whether nothing is left."""
        if self.job is not None:
            self.job.terminate()
            return self.job.wait_empty(ENDS_WITHIN)
        for program in self.started:
            with contextlib.suppress(ProcessLookupError):
                os.killpg(program.pid, signal.SIGKILL)
            program.wait()
        self.started.clear()
        return True

    def __enter__(self):
        return self

    def __exit__(self, *_):
        try:
            if not self.end():
                raise RuntimeError("Windows job still has live processes after termination")
        finally:
            if self.job is not None:
                self.took, peak = self.job.usage()
                PEAKS.append(peak)
                try:
                    if self.limit:
                        self.limit.close()
                finally:
                    self.job.close()
