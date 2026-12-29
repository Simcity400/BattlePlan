"""Stage runtime libraries beside the test executable for the system that runs it."""
from pathlib import Path
import shutil


def for_tests(tree, target):
    if target == "windows":
        return sorted((Path(tree) / "pkg").rglob("*.dll"))
    library = Path(tree) / "pkg/wgpu/lib/libwgpu_native.so"
    return [library] if library.is_file() else []


def stage(tree, target, destination):
    for library in for_tests(tree, target):
        shutil.copy2(library, destination)
