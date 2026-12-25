"""Programs that end with the tool that started them, and with it everything they start themselves (Python 3.11+).

A tool that is stopped in the middle must not leave its programs behind: they would hold its folder, and whoever cleaned up
after it would have to guess whose they are. On Windows all of them lie in one job of this tool. The system ends the job when
the tool goes, however it goes, and nobody else's program is ever in it. Elsewhere they form groups that `end` stops.
"""
import contextlib
import os
from pathlib import Path
import signal
import subprocess
import sys

sys.path[:0] = [str(Path(__file__).resolve().parents[1] / "local")]

NORMAL = 0x20
ENDS_WITHIN = 30


class Programs:
    def __init__(self):
        self.started, self.job = [], None
        if os.name == "nt":
            import machine

            self.job = machine.OwnedJob()
            self.job.configure(affinity=0, priority=NORMAL, kill_on_close=True)

    def start(self, command, **options):
        if self.job is not None:
            return self.job.start(command, **options)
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
        return self.job.usage()[0] if self.job is not None else 0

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
        self.end()
        if self.job is not None:
            self.job.close()
