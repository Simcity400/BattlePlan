"""Builds a C library that is written in Rust from the commit and patches its libs/NAME.toml pins.

Every worktree shares one build of it, in the repository's Git folder under the hash of the pin and its patches.
Everything is compiled on this computer, with the release of Rust that the pin names; rustup fetches it.
"""
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

from check_support import git_common_dir
import glibc

IS_WINDOWS = os.name == "nt"


def lines(path):
    return path.read_bytes().replace(b"\r\n", b"\n")


def patches(manifest, pin):
    return [manifest.with_suffix("") / name for name in pin["patches"]]


def mark(manifest, pin):
    """What the library is made of: another pin, patch, compiler or system makes another one."""
    parts = [lines(path) for path in [manifest, *patches(manifest, pin), Path(__file__)]]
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
    """The same compiler settings on every computer, and no folder of this one in what comes out."""
    home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
    llvm = Path(os.environ.get("ProgramFiles", "")) / "LLVM" / "bin"
    flags = [f"--remap-path-prefix={source}=source", f"--remap-path-prefix={home}=cargo",
             *(["-Clink-arg=/Brepro"] if IS_WINDOWS else ["-Clink-arg=-Wl,-z,nopack-relative-relocs"])]
    env = {**os.environ, "RUSTFLAGS": " ".join(flags), "CARGO_INCREMENTAL": "0", "RUSTC_BOOTSTRAP": "-1", **pin["cargo"].get("env", {})}
    if IS_WINDOWS and (llvm / "libclang.dll").is_file():
        env.setdefault("LIBCLANG_PATH", str(llvm))
    if not IS_WINDOWS:
        inc = ROOT / "libs" / "glibc"
        if (inc / "features.h").is_file():
            flag = f"-isystem {inc}"
            for key in ("CFLAGS", "CXXFLAGS"):
                env[key] = f"{flag} {env[key]}".strip() if env.get(key) else flag
    return env


def _taken_files(pin):
    return {**pin.get("take", {}), **pin.get(f"take_{sys.platform}", {})}


def _check_glibc(folder, pin):
    for place in _taken_files(pin).values():
        path = folder / place
        if path.suffix == ".so" and glibc.check_file(path, require_elf=True):
            raise RuntimeError(f"{path} asks for a newer glibc or runtime than supported")


def compile_library(pin, source):
    command = ["cargo", f"+{pin['cargo']['toolchain']}", "build", "--release", "--locked", "--no-default-features",
               "--features", ",".join(pin["cargo"]["features"]), "--manifest-path", str(source / "Cargo.toml")]
    subprocess.run(command, cwd=ROOT, env=environment(pin, source), check=True)


def built(manifest, pin):
    """The folder that holds the finished library, which is made first if this repository has none."""
    shared = git_common_dir(ROOT) / "blood" / "libs"
    folder = shared / f"{manifest.stem}-{mark(manifest, pin)[:16]}"
    if folder.is_dir():
        _check_glibc(folder, pin)
        return folder
    shared.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=shared, prefix="new-", ignore_cleanup_errors=True) as staged:
        source, new = Path(staged) / "source", Path(staged) / "library"
        fetch(manifest, pin, source)
        compile_library(pin, source)
        new.mkdir()
        for name, place in _taken_files(pin).items():
            data = (source / name).read_bytes()
            if any(str(path).encode() in data for path in (Path.home(), ROOT)):
                raise RuntimeError(f"{name} names a folder of this computer")
            (new / place).write_bytes(data)
        _check_glibc(new, pin)
        if not folder.is_dir():
            new.rename(folder)
    return folder


def install(manifest, pin, into, name_of_mark):
    """Puts the library where its package links it."""
    held = mark(manifest, pin)
    if (into / name_of_mark).is_file() and (into / name_of_mark).read_text() == held:
        _check_glibc(into, pin)
        return "is there"
    folder = built(manifest, pin)
    with tempfile.TemporaryDirectory(dir=into.parent, prefix=".new-", ignore_cleanup_errors=True) as staged:
        new = Path(staged) / "library"
        shutil.copytree(folder, new)
        (new / name_of_mark).write_text(held)
        shutil.rmtree(into, ignore_errors=True)
        new.rename(into)
    return f"laid into {pin['into']}"
