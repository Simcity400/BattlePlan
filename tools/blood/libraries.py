"""Lay the app's shared libraries beside each test program.

The compiler gives isolated tests a clean PATH and no LD_LIBRARY_PATH. Windows searches beside the
program for SDL3 and wgpu. On Linux the wgpu package links with an $ORIGIN runpath. The compiler
makes the program's folder in TEMP before it links each cohort.
"""
import contextlib
import os
from pathlib import Path
import shutil
import tempfile
import threading

LOOK_AGAIN = 0.05
PROGRAM_FOLDERS = (".k2-cohort.blood-tmp-", ".k2-test.blood-tmp-")


def dlls(tree):
    return sorted((Path(tree) / "pkg").glob("*/**/*.dll"))


def for_tests(tree):
    if os.name == "nt":
        return dlls(tree)
    library = Path(tree) / "pkg/wgpu/lib/libwgpu_native.so"
    return [library] if library.is_file() else []


def lay(folder, files, known):
    for one in os.scandir(folder):
        if not one.name.startswith(PROGRAM_FOLDERS) or one.name in known or not one.is_dir(follow_symlinks=False):
            continue
        place = Path(one.path)
        with contextlib.suppress(OSError):   # the compiler may have taken the folder away again
            for file in files:
                if not (laid := place / file.name).exists():
                    try:
                        os.link(file, laid)
                    except OSError:
                        shutil.copy2(file, laid)
            known.add(place.name)


@contextlib.contextmanager
def beside_tests(files, parent=None):
    """Give the compiler a private TEMP and stage libraries in each new program folder."""
    if not files:
        yield {}
        return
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
