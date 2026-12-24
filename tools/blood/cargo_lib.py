"""Builds a C library that is written in Rust from the commit and patches its blood/libs/NAME.toml pins.

Every worktree shares one build of it, in the repository's Git folder under the hash of the pin and its patches.
Everything is compiled on this computer, in the queue of tools/cargo.py.
"""
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
sys.path.append(str(ROOT / "tools"))

from check_support import git_common_dir


def lines(path):
    return path.read_bytes().replace(b"\r\n", b"\n")


def patches(manifest, pin):
    return [manifest.with_suffix("") / name for name in pin["patches"]]


def mark(manifest, pin):
    """What the library is made of: another pin, patch, compiler or system makes another one."""
    parts = [lines(path) for path in [manifest, *patches(manifest, pin), ROOT / "rust-toolchain.toml", Path(__file__)]]
    return hashlib.sha256(b"\0".join([sys.platform.encode(), *parts])).hexdigest()


def git(folder, *words, **more):
    """Line ends stay as the commit has them, whatever this computer is set to."""
    subprocess.run(["git", "-c", "core.autocrlf=false", "-c", "core.eol=lf", *words], cwd=folder, check=True, **more)


def fetch(manifest, pin, source):
    source.mkdir()
    git(source, "init", "--quiet")
    git(source, "fetch", "--quiet", "--depth", "1", pin["address"], pin["commit"])
    git(source, "checkout", "--quiet", "--detach", "FETCH_HEAD")
    git(source, "submodule", "--quiet", "update", "--init", "--depth", "1", "--", *pin["cargo"]["submodules"])
    for patch in patches(manifest, pin):
        git(source, "apply", "--whitespace=nowarn", "-", input=lines(patch))


def environment(pin, source):
    """The same compiler settings on every computer, and no folder of this one in what comes out.

    MBX_GC_AUTO: a cache cleanup that starts after a build would keep its place in the queue of tools/cargo.py for minutes.
    """
    home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
    llvm = Path(os.environ.get("ProgramFiles", "")) / "LLVM" / "bin"
    flags = [f"--remap-path-prefix={source}=source", f"--remap-path-prefix={home}=cargo", *(["-Clink-arg=/Brepro"] if os.name == "nt" else [])]
    env = {**os.environ, "RUSTFLAGS": " ".join(flags), "CARGO_INCREMENTAL": "0", "RUSTC_BOOTSTRAP": "-1",
           "MBX_GC_AUTO": "false", **pin["cargo"].get("env", {})}
    if os.name == "nt" and (llvm / "libclang.dll").is_file():
        env.setdefault("LIBCLANG_PATH", str(llvm))
    return env


def compile_library(pin, source):
    command = [sys.executable, str(ROOT / "tools" / "cargo.py"), "--local", "build", "--release", "--locked", "--no-default-features",
               "--features", ",".join(pin["cargo"]["features"]), "--manifest-path", str(source / "Cargo.toml")]
    subprocess.run(command, cwd=ROOT, env=environment(pin, source), check=True)


def built(manifest, pin):
    """The folder that holds the finished library, which is made first if this repository has none."""
    shared = git_common_dir(ROOT) / "blood" / "libs"
    folder = shared / f"{manifest.stem}-{mark(manifest, pin)[:16]}"
    if folder.is_dir():
        return folder
    shared.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=shared, prefix="new-", ignore_cleanup_errors=True) as staged:
        source, new = Path(staged) / "source", Path(staged) / "library"
        fetch(manifest, pin, source)
        compile_library(pin, source)
        new.mkdir()
        for name, place in {**pin["take"], **pin.get(f"take_{sys.platform}", {})}.items():
            data = (source / name).read_bytes()
            if any(str(path).encode() in data for path in (Path.home(), ROOT)):
                raise RuntimeError(f"{name} names a folder of this computer")
            (new / place).write_bytes(data)
        if not folder.is_dir():
            new.rename(folder)
    return folder


def install(manifest, pin, into, name_of_mark):
    """Puts the library where its package links it."""
    held = mark(manifest, pin)
    if (into / name_of_mark).is_file() and (into / name_of_mark).read_text() == held:
        return "is there"
    folder = built(manifest, pin)
    with tempfile.TemporaryDirectory(dir=into.parent, prefix=".new-", ignore_cleanup_errors=True) as staged:
        new = Path(staged) / "library"
        shutil.copytree(folder, new)
        (new / name_of_mark).write_text(held)
        shutil.rmtree(into, ignore_errors=True)
        new.rename(into)
    return f"laid into blood/{pin['into']}"
