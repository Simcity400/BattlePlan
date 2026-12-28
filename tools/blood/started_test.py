"""Whoever stops a tool stops what it started, and nothing else (python tools/blood/started_test.py)."""
import os
from pathlib import Path
import subprocess
import sys
import time
import unittest

from started import MEMORY, PROCESSES, Programs, process_memory_limit

SLEEPS = "import time; time.sleep(60)"
STARTS = f"import subprocess, sys; one = subprocess.Popen([sys.executable, '-c', '{SLEEPS}']); print(one.pid, flush=True); one.wait()"
TOOL = f"import sys; sys.path.insert(0, {str(Path(__file__).parent)!r}); from started import MEMORY, Programs, process_memory_limit; import subprocess; " \
       f"held = Programs(); one = held.start([sys.executable, '-c', {STARTS!r}], stdout=subprocess.PIPE); print(one.stdout.readline().decode(), flush=True); one.wait()"


def runs(pid):
    if os.name == "nt":
        return f'"{pid}"' in subprocess.run(["tasklist", "/fi", f"pid eq {pid}", "/fo", "csv", "/nh"], capture_output=True, text=True).stdout
    return Path(f"/proc/{pid}").exists()


def gone(pid):
    end = time.monotonic() + 20
    while runs(pid) and time.monotonic() < end:
        time.sleep(0.2)
    return not runs(pid)


class Started(unittest.TestCase):
    def test_a_program_that_hangs_is_ended_with_all_that_was_started(self):
        with Programs() as programs:
            with programs.start([sys.executable, "-c", STARTS], stdout=subprocess.PIPE) as one:
                started = int(one.stdout.readline())
                with self.assertRaises(subprocess.TimeoutExpired):
                    programs.run([sys.executable, "-c", SLEEPS], 2)
            self.assertTrue(gone(started))

    def test_a_program_that_ends_gives_its_streams_and_its_code(self):
        with Programs() as programs:
            done = programs.run([sys.executable, "-c", "import sys; print(1); print(2, file=sys.stderr); sys.exit(3)"], 60)
        self.assertEqual((done.returncode, done.stdout.split(), done.stderr.split()), (3, [b"1"], [b"2"]))

    def test_process_memory_limit_follows_requested_gib(self):
        self.assertEqual(process_memory_limit(None), MEMORY)
        self.assertEqual(process_memory_limit(12), 12 << 30)
        self.assertEqual(process_memory_limit(4), 4 << 30)

    @unittest.skipUnless(os.name == "nt", "only Windows holds a job to its memory")
    def test_no_program_gets_all_the_memory(self):
        wants = "import ctypes; get = ctypes.windll.kernel32.VirtualAlloc; get.restype = ctypes.c_void_p; get.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_uint32, ctypes.c_uint32]; " \
                "print([bool(get(None, size << 30, 0x3000, 4)) for size in (1, 9)])"
        with Programs() as programs:
            self.assertEqual(programs.run([sys.executable, "-c", wants], 60).stdout.split(), [b"[True,", b"False]"])

    @unittest.skipUnless(os.name == "nt", "only Windows holds a job to so many processes")
    def test_programs_that_begin_each_other_without_end_are_ended(self):
        begins = "import os, subprocess, sys; subprocess.run([sys.executable, '-S', '-c', os.environ['SAID']])"
        with self.assertRaisesRegex(MemoryError, f"{PROCESSES} processes"), Programs() as programs:
            programs.run([sys.executable, "-S", "-c", begins], 120, env={**os.environ, "SAID": begins})

    @unittest.skipUnless(os.name == "nt", "only Windows ends a job with the tool that holds it")
    def test_it_ends_when_the_tool_is_killed(self):
        with subprocess.Popen([sys.executable, "-c", SLEEPS]) as bystander, subprocess.Popen([sys.executable, "-c", TOOL], stdout=subprocess.PIPE) as tool:
            started = int(tool.stdout.readline())
            self.assertTrue(runs(started))
            tool.kill()
            self.assertTrue(gone(started))
            self.assertIsNone(bystander.poll())
            bystander.kill()


if __name__ == "__main__":
    unittest.main()
