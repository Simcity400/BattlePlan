"""Lays the source of the C libraries that libs/*.toml pins into the workspace (Python 3.11+).

    [WGPU=wgpu-native] python tools/blood.py libs [--from DIR ...] [--offline]
    python tools/blood/libs.py --linux-runtime [--from DIR ...]    reference libraries for a packaging job without the compiler

Each archive is taken from a DIR or Cargo's own download folder when it lies there, and else from its address, once for all
worktrees: it is kept in the repository's Git folder under its hash. What does not have the pinned SHA-256 is refused. A
kit can supply native builds tied to their manifests and patches. Otherwise a library with a [cargo] table is built here
(cargo_lib.py), and one with a [build] table on that system alone by its
`script` in libs, called with the folder of its source and an empty one, where it leaves what it `makes`. Both are built
once for all worktrees. One that is already there is left alone. The graphics library is our own (bgpu.py). It lies in the place of
wgpu-native, beside its headers and what programs are linked with, which hold for both. WGPU=wgpu-native leaves the other there.
Windows programs link against the exports of the same DLL that runs beside them.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import filecmp
import hashlib
import http.client
import io
import os
from pathlib import Path, PurePosixPath
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import tomllib
import urllib.error
import urllib.parse
import urllib.request
import zipfile

import cargo_lib
from check_support import git_common_dir, workspace

ROOT = Path(__file__).resolve().parents[2]
TREE = workspace(ROOT)
MARK = ".pinned"


class Refused(Exception):
    pass


def cargo_downloads():
    home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
    return sorted((home / "registry" / "cache").glob("*"))


def shared():
    return git_common_dir(ROOT) / "blood"


def download(address, name):
    for attempt in range(4):
        try:
            with urllib.request.urlopen(address, timeout=60) as answer:
                return answer.read()
        except (urllib.error.URLError, ConnectionError, TimeoutError, http.client.IncompleteRead) as error:
            if isinstance(error, urllib.error.HTTPError):
                transient = error.code in (408, 429, 500, 502, 503, 504)
            else:
                reason = error.reason if isinstance(error, urllib.error.URLError) else error
                transient = isinstance(reason, (ConnectionError, TimeoutError, http.client.IncompleteRead))
            if not transient or attempt == 3:
                raise
            if isinstance(error, urllib.error.HTTPError):
                error.close()
            delay = 2 ** attempt
            print(f"retrying {name} in {delay}s after {str(error) or type(error).__name__}", flush=True)
            time.sleep(delay)


def archive(pin, folders, offline=False):
    name = urllib.parse.unquote(PurePosixPath(urllib.parse.urlparse(pin["address"]).path).name)
    kept = shared() / "archives" / pin["sha256"]
    candidates = [folder / key for folder in folders for key in (name, pin["sha256"])]
    found = next((path for path in [*candidates, kept] if path.is_file()), None)
    if found:
        data = found.read_bytes()
    elif offline:
        raise Refused(f"offline: missing {name} ({pin['sha256']})")
    else:
        print(f"fetching {name}", flush=True)
        data = download(pin["address"], name)
    if (held := hashlib.sha256(data).hexdigest()) != pin["sha256"]:
        if found == kept:
            kept.unlink()
        raise Refused(f"{found or pin['address']} has the SHA-256 {held}, not the pinned {pin['sha256']}")
    if not found:
        kept.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(dir=kept.parent, delete=False) as part:
            part.write(data)
        os.replace(part.name, kept)
    return data


def fetch_missing(manifests, folders):
    """Overlap independent downloads on a cold checkout. Installation still runs in linker dependency order."""
    with ThreadPoolExecutor() as pool:
        waiting = []
        for manifest in manifests:
            pin = tomllib.loads(manifest.read_text(encoding="utf-8"))
            if "build" in pin or "cargo" in pin or (TREE / pin["into"] / MARK).exists():
                continue
            if not (shared() / "archives" / pin["sha256"]).exists():
                waiting.append(pool.submit(archive, pin, folders))
        for one in waiting:
            one.result()


def recipe(manifest, pin):
    """Change the native library when its pinned source, patches, build script or headers change."""
    if "cargo" in pin:
        inputs = cargo_lib.patches(manifest, pin)
    else:
        build = pin["build"]
        inputs = [manifest.parent / name for name in (build["script"], *build.get("reads", ()))]
    return hashlib.sha256(b"\0".join(cargo_lib.lines(path) for path in [manifest, *inputs])).hexdigest()


def built(manifest, pin, folders, offline):
    """The folder with what the script of a library makes out of its source, made first if this repository has none."""
    build = pin["build"]
    mark = recipe(manifest, pin)
    folder = shared() / "libs" / f"{manifest.stem}-{mark[:16]}"
    if not folder.is_dir():
        folder.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=folder.parent, prefix="new-", ignore_cleanup_errors=True) as staged:
            source, out, new = (Path(staged) / name for name in ("source", "out", "library"))
            lay(archive(pin, folders, offline), {build["source"]: "."}, source)
            out.mkdir()
            new.mkdir()
            shell = shutil.which("bash") or "bash"
            if os.name == "nt" and (git := shutil.which("git")):
                git_bash = Path(git).parent.parent / "bin" / "bash.exe"
                if git_bash.is_file():
                    shell = str(git_bash)
            subprocess.run([shell, str(manifest.with_name(build["script"])), str(source), str(out)], check=True)
            for name in build["makes"]:
                shutil.copy(out / name, new / name)
            if not folder.is_dir():
                new.rename(folder)
    return folder, mark


def files_of(data):
    """The name of each file of a zip or tar archive and a call that reads it."""
    if data[:4] == b"PK\3\4":
        with zipfile.ZipFile(io.BytesIO(data)) as files:
            yield from ((member.filename, lambda: files.read(member)) for member in files.infolist() if not member.is_dir())
    else:
        with tarfile.open(fileobj=io.BytesIO(data)) as files:
            yield from ((member.name, lambda: files.extractfile(member).read()) for member in files if member.isfile())


def lay(data, take, folder):
    """Writes the wanted files of an archive, and nothing else of it, below `folder`."""
    if data.startswith(b"!<arch>\n"):
        if os.name == "nt":
            payload = subprocess.check_output(["tar", "-xOf", "-", "data.tar.zst"], input=data)
            for name, place in take.items():
                if ".." in Path(place).parts or Path(place).is_absolute():
                    raise Refused(f"{place} would be written outside its folder")
                target = folder / place
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(subprocess.check_output(["tar", "-xOf", "-", name], input=payload))
            return
        data = subprocess.check_output(["dpkg-deb", "--fsys-tarfile", "-"], input=data)
    wanted = {PurePosixPath(source): PurePosixPath(place) for source, place in take.items()}
    met = set()
    for name, read in files_of(data):
        path = PurePosixPath(name)
        source = next((held for held in wanted if path == held or held in path.parents), None)
        if source is None:
            continue
        target = folder / wanted[source] / path.relative_to(source)
        if ".." in target.parts:
            raise Refused(f"{name} would be written outside its folder")
        met.add(source)
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(read())
    if missing := set(wanted) - met:
        raise Refused(f"the archive does not hold {', '.join(map(str, sorted(missing)))}")


def contents(folder):
    """Cover the installed files as well as the manifest, including whole directories of headers."""
    digest = hashlib.sha256()
    for file in sorted(folder.rglob("*")):
        if file.name != MARK and file.is_file():
            digest.update(file.relative_to(folder).as_posix().encode() + b"\0")
            with file.open("rb") as data:
                digest.update(hashlib.file_digest(data, "sha256").digest())
    return digest.hexdigest()


def install(manifest, folders, offline=False, kit=None):
    text = manifest.read_bytes()
    pin = tomllib.loads(text.decode())
    folder, mark = TREE / pin["into"], hashlib.sha256(text).hexdigest()
    if "build" in pin and pin["build"]["system"] != sys.platform:
        return f"is for {pin['build']['system']}"
    held = None
    if kit and manifest.stem in kit[0].get("native", {}):
        host, root = kit
        if recipe(manifest, pin) != host["native"][manifest.stem]:
            raise Refused(f"{manifest} or a build input changed: supply a new {host['archive']}")
        held, mark = root / "native" / manifest.stem, host["toolchain"]
    elif "cargo" in pin:
        if offline:
            raise Refused(f"offline: the kit needs to include {manifest.stem}")
        return cargo_lib.install(manifest, pin, folder, MARK)
    elif "build" in pin:
        held, mark = built(manifest, pin, folders, offline)
    if (folder / MARK).is_file() and (folder / MARK).read_text() == f"{mark} {contents(folder)}":
        return "is there"
    folder.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=folder.parent, prefix=".new-") as staged:
        new = Path(staged) / "library"
        if held:
            shutil.copytree(held, new)
            if "cargo" in pin:
                cargo_lib._check_glibc(new, pin)
        else:
            lay(archive(pin, folders, offline), pin.get("sysroot") or pin["take"], new)
        if manifest.stem == "accesskit":
            library = new / "libaccesskit.a"
            prefix = pin["linux_build_root"].encode()
            library.write_bytes(library.read_bytes().replace(prefix, b"./".rjust(len(prefix))))
        if manifest.stem == "glibc":
            (new / "libc.so").write_bytes(b"GROUP ( libc.so.6 libc_nonshared.a AS_NEEDED ( ld-linux-x86-64.so.2 ) )\n")
        (new / MARK).write_text(f"{mark} {contents(new)}")
        old = Path(staged) / "previous"
        if folder.exists():
            folder.rename(old)
        try:
            new.rename(folder)
        except OSError:
            if old.exists() and not folder.exists():
                old.rename(folder)
            raise
    return f"laid into {pin['into']}"


def in_its_place(manifest):
    """Lays our own graphics library where wgpu-native lies."""
    import bgpu
    import glibc

    pin = tomllib.loads(manifest.read_text(encoding="utf-8"))
    made, folder, name = bgpu.built(), TREE / pin["into"], bgpu.SYSTEMS[bgpu.HERE][0]
    both = f"{cargo_lib.mark(manifest, pin)} {made.name}"
    if ((folder / MARK).is_file() and (folder / MARK).read_text() == both
            and (folder / name).is_file() and filecmp.cmp(made / name, folder / name, shallow=False)):
        if glibc.check_file(folder / name, require_elf=bgpu.HERE == "linux"):
            raise Refused(f"{folder / name} asks for a newer glibc or runtime than supported")
        return "is there"
    folder.mkdir(parents=True, exist_ok=True)
    (folder / MARK).unlink(missing_ok=True)
    shutil.copy2(made / name, folder / name)
    if bgpu.HERE == "windows" and sys.platform == "linux":
        from release_build import import_library

        import_library(folder / name, folder)
    (folder / MARK).write_text(both)
    return f"{made.name} laid into {pin['into']} in the place of wgpu-native"


def main():
    sys.path.insert(0, str(ROOT / "tools"))
    import blood

    parser = argparse.ArgumentParser(prog="python tools/blood/libs.py")
    parser.add_argument("--offline", action="store_true", help="use local archives only")
    parser.add_argument("--from", dest="folders", type=Path, action="append", default=[], help="a folder that may hold the archives")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--signer", action="store_true", help="install only the Windows imports for the release signer")
    group.add_argument("--linux-runtime", action="store_true", help="install only the reference libraries for the ELF check")
    args = parser.parse_args()
    folders = args.folders if args.offline else [*args.folders, *cargo_downloads()]
    ours = os.environ.get("WGPU") or "bgpu"
    try:
        if ours not in ("wgpu-native", "bgpu"):
            raise Refused(f"WGPU is wgpu-native, or nothing for bgpu, and not {ours}")
        if args.signer:
            manifests = [TREE / "libs/accesskit.toml", TREE / "libs/sdl3.toml"]
        else:
            manifests = sorted((TREE / "libs").glob("*.toml"))
            if args.linux_runtime:
                manifests = [m for m in manifests if "sysroot" in tomllib.loads(m.read_text(encoding="utf-8"))]
        if not args.offline:
            fetch_missing(manifests, folders)
        for manifest in manifests:
            if (manifest.stem, ours) == ("wgpu-native", "bgpu"):
                result = in_its_place(manifest)
            else:
                result = install(manifest, folders, args.offline)
            print(f"{manifest.stem}: {result}", flush=True)
        if not args.linux_runtime and not args.signer:
            blood.native_names.check(TREE)
    except (Refused, blood.Refused, RuntimeError, subprocess.CalledProcessError, OSError, http.client.IncompleteRead, tarfile.TarError, zipfile.BadZipFile, KeyError) as refusal:
        print(f"libs.py: {refusal}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
