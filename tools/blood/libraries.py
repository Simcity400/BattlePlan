"""Lays the DLLs of the source beside every test program on Windows.

The compiler starts a test that needs nothing of the computer with a PATH of its own, C:\\Windows alone (compiler/runner/test_exec.blood, `test_child_env_for`), in an empty folder. Its program is the one of
all tests of the call, so with tests of the app it is linked with SDL3 and wgpu, Windows finds neither, and it ends with 53, the last byte of 0xC0000135, before it begins. The one place that is left where
Windows looks is the program's own folder, which the compiler makes anew in TEMP for each call, seconds before the program is linked into it."""
import contextlib
import os
from pathlib import Path
import shutil
import tempfile
import threading

LOOK_AGAIN = 0.05


def dlls(tree):
    return sorted((Path(tree) / "pkg").glob("*/**/*.dll"))


def lay(folder, files, known):
    for place in [Path(one.path) for one in os.scandir(folder) if one.is_dir() and one.name not in known]:
        with contextlib.suppress(OSError):
            for file in files:
                if not (laid := place / file.name).exists():
                    try:
                        os.link(file, laid)
                    except OSError:
                        shutil.copy2(file, laid)
            known.add(place.name)


@contextlib.contextmanager
def beside_tests(files, parent=None):
    """The variables for the compiler: a TEMP of its own, in whose folders the files lie as soon as each is made."""
    folder, over, known = tempfile.mkdtemp(prefix="blood-tests-", dir=parent), threading.Event(), set()

    def watch():
        while not over.wait(LOOK_AGAIN):
            lay(folder, files, known)

    watcher = threading.Thread(target=watch, daemon=True)
    watcher.start()
    try:
        yield {name: folder for name in ("TEMP", "TMP", "TMPDIR")}
    finally:
        over.set()
        watcher.join()
        shutil.rmtree(folder, ignore_errors=True)
