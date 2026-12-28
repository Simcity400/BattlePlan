"""What BattlePlan's packages hold, by tools/shipped.json and the manifests in packaging/.

    python tools/blood/packages.py files windows-x86_64|linux-deb-amd64|linux-appimage-x86_64
    python tools/blood/packages.py check [--root DIR]
    python tools/blood/packages.py gather windows|linux --into NEW [--from DIR] [--only FILE ...]

`check` compares the manifests in DIR or this checkout and reports each difference. `gather` lays the finished
programs and the libraries they need beside them in one folder, from which tools/package_release.py packs.
"""
import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

from check_support import workspace
from tickets import Refused

WINDOWS, LINUX = "windows-x86_64", ("linux-deb-amd64", "linux-appimage-x86_64")
BESIDE = "usr/lib/battleplan/"
PROTON = BESIDE + "proton/"
SETUP = ("packaging/windows/BattlePlan.nsi", "packaging/windows/setup_coordination.nsh", "packaging/windows/setup_recovery.nsh")
ACTIONS = ("BP_LAY_FILE", "BP_DELETE_FILE", "BP_WAIT_FILE", "BP_FLUSH_FILE", "BP_PUBLISH_FILE", "BP_DROP_FILE")
INSTALLER, TRAY, PIPE = "pkg/update/install/windows.blood", "pkg/tray/program/program.blood", "pkg/update/control/control.blood"
FEED, FLAGS = "pkg/update/feed/feed.blood", "pkg/update/install/install.blood"
NAMES = (
    ("BP_SETUP_MUTEX", "setup_mutex", INSTALLER), ("BP_RUN_KEY", "run_key", TRAY), ("BP_RUN_VALUE", "run_value", TRAY),
    ("BP_UNINST_KEY", "uninstall_key", INSTALLER), ("BP_PROG_ID", "prog_id", None), ("BP_FILE_EXT", "extension", None),
    ("BP_FILE_DESC", "file_description", None), ("BP_CAPABILITIES_KEY", "capabilities_key", None), ("BP_PRODUCT_NAME", "name", None),
    ("BP_RECORDER_PRODUCT_NAME", "recorder_name", None),
)
WORDS = (
    ("the pipe that asks a program to close", "\\\\.\\pipe\\BattlePlan.$BpMySession.${role}", PIPE, "pipe\\\\BattlePlan.$session."),
    ("the role of the app at that pipe", '"dashboard"', PIPE, '"dashboard"'),
    ("the role of the recorder at that pipe", '"recorder"', PIPE, '"recorder"'),
    ("the flag for an update without questions", '"/P"', FLAGS, "/P "),
    ("the flag that starts the app again", '"/R"', FLAGS, "/P /R"),
    ("the flag that starts the recorder again", '"/BATTLEPLANRECORDER"', FLAGS, "/P /BATTLEPLANRECORDER"),
    ("the word for a start with Windows", "--startup", TRAY, '"--startup"'),
)


def index(root):
    return json.loads((Path(root) / "tools" / "shipped.json").read_text(encoding="utf-8"))


def manifest(platform, root):
    platforms = index(root)["platforms"]
    if platform not in platforms:
        raise Refused(f"{platform} is not one of {', '.join(platforms)}")
    return json.loads((Path(root) / platforms[platform]["manifest"]).read_text(encoding="utf-8"))


def files(platform, root=ROOT):
    """The paths that a platform's package places, in the order of its manifest.

        files("windows-x86_64")[:3] == ["battleplan.exe", "battleplan-recorder.exe", "collector.dll"]"""
    return [entry["path"] for entry in manifest(platform, root)["entries"] if entry.get("location", "install_dir") == "install_dir"]


def libraries(root=ROOT):
    """The libraries that libs/*.toml lays where the programs are linked against them, each by its name with its place."""
    found = {}
    for path in sorted((workspace(root) / "libs").glob("*.toml")):
        pin = tomllib.loads(path.read_text(encoding="utf-8"))
        for part in ("take", "take_win32", "take_linux"):
            for place in pin.get(part, {}).values():
                if PurePosixPath(place).suffix in (".dll", ".so"):
                    found[PurePosixPath(place).name] = workspace(root) / pin["into"] / place
    return found


def unshipped(root):
    windows = files(WINDOWS, root)
    for name in sorted(libraries(root)):
        if name.endswith(".dll") and name not in windows:
            yield f"libs/ lays {name} beside our programs, but no Windows package ships it"
        for platform in LINUX:
            place = (PROTON if name.endswith(".dll") else BESIDE) + name
            if place not in files(platform, root):
                yield f"libs/ lays {name} beside our programs, but {platform} doesn't ship {place}"


def pins(root):
    """A shader compiler that is another one than the pinned: with it the map looks otherwise, and nobody says so."""
    import ci
    pinned = ci.shader_compiler("windows")
    held = manifest(WINDOWS, root)["tools"]["dxc"]
    if (held["source_url"], held["archive_sha256"]) != (pinned.address, pinned.sha256):
        yield "packaging/windows/shipped.json names another shader compiler than tools/ci.py pins"
    pinned = ci.shader_compiler("linux")
    for platform in LINUX:
        for entry in manifest(platform, root)["entries"]:
            if entry.get("from") == "dxc" and entry["sha256"] != pinned.member_sha256:
                yield f"{platform} holds another shader compiler than tools/ci.py pins"


def made_of(root):
    """What the graphics library is built from: its commit, how it is built, the release of Rust and every patch, by one SHA-256. It is
    the same before and after the switch, which moves the release of Rust from rust-toolchain.toml into the pin."""
    path = workspace(root) / "libs" / "wgpu-native.toml"
    pin = tomllib.loads(path.read_text(encoding="utf-8"))
    how = {name: value for name, value in pin["cargo"].items() if name != "toolchain"}
    rust = pin["cargo"].get("toolchain") or tomllib.loads((root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
    parts = [json.dumps([pin["commit"], how, rust], sort_keys=True).encode()]
    parts += [(path.with_suffix("") / name).read_bytes().replace(b"\r\n", b"\n") for name in pin["patches"]]
    return hashlib.sha256(b"\0".join(parts)).hexdigest()


def graphics(root):
    """The graphics library is ours to build, and setup refuses other bytes than the pinned ones, but only after an hour of compiling."""
    entry = next(entry for entry in manifest(WINDOWS, root)["entries"] if entry["path"] == "wgpu_native.dll")
    if (made := made_of(root)) != entry["source_build"]:
        yield (f"libs/wgpu-native.toml or one of its patches has changed since packaging/windows/shipped.json pinned wgpu_native.dll: run "
               f"python tools/blood.py libs, then write the new SHA-256 of wgpu_native.dll there and source_build {made}")


def setup(root):
    text = "\n".join((root / path).read_text(encoding="utf-8") for path in SETUP)
    said = dict(re.findall(r'(?m)^!define (BP_\w+) "([^"\n]*)"', text))
    listed = re.search(r"(?ms)^!macro BP_EACH_SHIPPED \w+\n(.*?)^!macroend", text)
    held = {said.get(name, name) for name in re.findall(r'"\$\{(BP_\w+)\}"', listed[1])} if listed else set()
    approved = manifest(WINDOWS, root)
    laid = {entry["path"] for entry in approved["entries"] if entry["location"] == "install_dir" and entry["origin"] != "nsis_generated"}
    for name in sorted(laid - held):
        yield f"{name} stands in the Windows manifest, but not in setup's list BP_EACH_SHIPPED"
    for name in sorted(held - laid):
        yield f"{name} stands in setup's list BP_EACH_SHIPPED, but not in the Windows manifest"
    for action in ACTIONS:
        if f"!insertmacro BP_EACH_SHIPPED {action}\n" not in text:
            yield f"setup never does {action} for the files of its list"
    for name, key, path in NAMES:
        value = approved["product"][key]
        if said.get(name) != value:
            yield f"setup's {name} is {said.get(name)!r}, and the Windows manifest's {key} {value!r}"
        if path and not writes(root, path, value, value.replace("\\", "\\\\")):
            yield f"{path} doesn't write {value!r}, which setup calls {name}"
    for what, here, path, there in WORDS:
        if here not in text:
            yield f"setup doesn't write {here}, {what}"
        if not writes(root, path, there):
            yield f"{path} doesn't write {there}, {what}"


def writes(root, path, *forms):
    path = workspace(root) / path
    text = path.read_text(encoding="utf-8") if path.is_file() else ""
    return any(form in text for form in forms)


def constant(root, path, name):
    """The texts in a constant of a Blood file, one or a list of them."""
    path = workspace(root) / path
    found = re.search(rf"(?m)^pub const {name}: [^=]*= (.*)$", path.read_text(encoding="utf-8") if path.is_file() else "")
    return re.findall(r'"([^"]*)"', found[1]) if found else []


def linux(root):
    proton = constant(root, "pkg/recorder/proton/prefix.blood", "WINDOWS_FILES")
    native = [BESIDE + name for path, name in (("pkg/recorder/native/native.blood", "PROGRAM"), ("pkg/publish/games/started.blood", "LIBRARY"))
              for name in constant(root, path, name) or [f"the {name} of {path}, which isn't there"]]
    for platform in LINUX:
        held = files(platform, root)
        inside = {path.removeprefix(PROTON) for path in held if path.startswith(PROTON)}
        if inside != set(proton):
            yield f"{platform} holds {', '.join(sorted(inside))} for Proton, and the app looks for {', '.join(sorted(proton)) or 'nothing'}"
        for path in native:
            if path not in held:
                yield f"{platform} lacks {path}, which starts the native game"
    if any(path in files(platform, root) for platform in LINUX for path in native):
        asked = subprocess.run([sys.executable, str(root / "tools" / "blood" / "linux.py"), "left"], cwd=root, capture_output=True, text=True)
        if asked.returncode:
            yield f"the Linux packages hold the native recorder, but numbers of that game are missing: {(asked.stdout + asked.stderr).strip()[:300]}"


def key(root):
    for name in ("battleplan", "recorder"):
        path = f"apps/{name}/main.blood"
        if not writes(root, path, "shipped.MADE"):
            yield f"{path} ignores the version and update feed written by stamp.py"
    carried = constant(root, FEED, "PUBLIC_KEY")
    if carried != [(root / "packaging" / "updater.pub").read_text(encoding="utf-8").strip()]:
        yield f"packaging/updater.pub is not the key in {FEED}, by which the apps judge an update"


VENDOR_NOTICES = (
    ("vendor/bgpu/LICENSE", "LICENSES/bgpu-LICENSE-MIT.txt"),
    ("vendor/bgpu/THIRD-PARTY-NOTICES.md", "LICENSES/bgpu-THIRD-PARTY-NOTICES.txt"),
)


def licences(root):
    root = Path(root)
    listed = json.loads((root / index(root)["notices"]).read_text(encoding="utf-8"))["components"]
    shipped = {Path(name).as_posix() for component in listed for name in component["files"]}
    present = {f"LICENSES/{path.name}" for path in (root / "LICENSES").iterdir()} if (root / "LICENSES").is_dir() else set()
    for name in sorted(present - shipped):
        yield f"{name} is in no package's notices"
    for name in sorted(shipped):
        if not (root / name).is_file():
            yield f"{name} is in a package's notices but missing"
    for source, copy_path in VENDOR_NOTICES:
        origin = workspace(root) / source
        if not origin.is_file():
            continue
        copy = root / copy_path
        if not copy.is_file():
            yield f"{copy_path} is missing (required for {source})"
        elif copy.read_bytes().replace(b"\r\n", b"\n") != origin.read_bytes().replace(b"\r\n", b"\n"):
            yield f"{copy_path} does not match {source}"


PARTS = (unshipped, pins, graphics, setup, linux, key, licences)


def problems(root=ROOT):
    """Why the manifests and the code don't fit, a sentence each: a library that libs/*.toml lays beside a program and no package
    ships; a shader compiler that isn't the pinned one; a graphics library whose patches changed behind its pin; a file that setup installs and its backup, its rollback or uninstall
    forgets; a mutex, pipe, registry value or file name that setup and the Blood code write differently; a licence that is
    missing or in no package's notices; the native recorder while numbers of the native game are missing."""
    root = Path(root).resolve()
    sys.path.insert(0, str(root / "tools"))
    return [sentence for part in PARTS for sentence in part(root)]


def gather(system, into, built=None, root=ROOT, only=()):
    """Lays the programs of `built` (the folder of released programs) that a system's packages hold, and the libraries that they
    are linked against, into the new folder `into`. For Windows everything beside setup's own files; for Linux the app and what
    lies beside it but for the shader compiler, which the packers take from its archive. `only` names some of them, for a runner that builds a part."""
    into, built = Path(into), Path(built or workspace(root) / "build" / "release")
    if into.exists() and any(into.iterdir()):
        raise Refused(f"{into} is not empty; give a new folder")
    if system == "windows":
        names = [entry["path"] for entry in manifest(WINDOWS, root)["entries"] if entry["origin"] in ("blood", "library")]
    else:
        names = [PurePosixPath(entry["path"]).name for entry in manifest(LINUX[0], root)["entries"] if entry.get("from") in ("app", "recorder", "collector", "graphics")]
    if strange := sorted(set(only) - set(names)):
        raise Refused(f"{', '.join(strange)} is none of {', '.join(names)}")
    names, laid = [name for name in names if not only or name in only], libraries(root)
    into.mkdir(parents=True, exist_ok=True)
    for name in names:
        source = laid.get(name, built / name)
        if not source.is_file():
            raise Refused(f"{source} is not there: {'python tools/blood.py libs' if name in laid else 'python tools/blood.py build'} makes it")
        shutil.copy2(source, into / name)
    return names


def main(arguments):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    commands = parser.add_subparsers(dest="command", required=True)
    command = commands.add_parser("files")
    command.add_argument("platform")
    command = commands.add_parser("check")
    command.add_argument("--root", type=Path, default=ROOT)
    command = commands.add_parser("gather")
    command.add_argument("system", choices=("windows", "linux"))
    command.add_argument("--into", type=Path, required=True)
    command.add_argument("--from", dest="built", type=Path)
    command.add_argument("--only", nargs="+", default=[], metavar="FILE")
    asked = parser.parse_args(arguments)
    try:
        if asked.command == "files":
            print("\n".join(files(asked.platform)))
        elif asked.command == "gather":
            print("\n".join(gather(asked.system, asked.into, asked.built, only=asked.only)))
        elif found := problems(asked.root):
            print("\n".join(found), file=sys.stderr)
            return 1
    except (Refused, OSError) as error:
        print(f"packages.py: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
