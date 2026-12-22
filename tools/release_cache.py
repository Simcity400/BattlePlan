"""Prune a Cargo release target directory to the live units of the last build (Python 3.11+).

usage: python tools/release_cache.py prune --target DIR --messages JSONL [--commit SHA]

Reads Cargo's `--message-format=json-render-diagnostics` output, keeps only the unit folders
(`build/<package>/<hash>`) the build used, drops final binaries, shared libraries, PDBs and
incremental state (which are large and never reused across releases), and
writes the built commit SHA to `<target>/ci-built-from` so `tools/ci.py times` sets file mtimes
accurately on the next cached run.

usage: python tools/release_cache.py retire --key KEY

Deletes main's older caches of the same name as KEY, which was just saved. A job restores the newest
one, and GitHub evicts the least recently used past 10 GB: three generations of CI's caches filled
that, so the daily release found none of its own and compiled everything.
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BUILT_FROM = "ci-built-from"
UNIT = re.compile(r"/build/[^/]+/([0-9a-f]{16})(?=/|$)")
UNIT_NAME = re.compile(r"[0-9a-f]{16}")
HASHED = re.compile(r"-[0-9a-f]{16}(?=\.|$)")
GENERATION = re.compile(r"(.+)-[0-9a-f]{64}-[0-9a-f]{40}")
DROP_SUFFIXES = (".exe", ".dll", ".pdb", ".dwp", ".dSYM")


def live_units(messages: str) -> set[str]:
    """The unit hashes a Cargo build used, from its JSON messages: the unit folder
    (`build/<package>/<hash>/`) holding each artifact and each build script's output. A binary,
    a dylib or a library named on the command line is reported at the copy Cargo hard-links up
    into the profile folder, which names no unit, so it counts for the unit holding the same file."""
    live: set[str] = set()
    uplifted: list[Path] = []
    for line in messages.splitlines():
        try:
            message = json.loads(line)
        except ValueError:
            continue
        paths = list(message.get("filenames") or ())
        if message.get("reason") == "build-script-executed" and message.get("out_dir"):
            paths.append(message["out_dir"])
        for path in paths:
            if found := UNIT.findall(str(path).replace("\\", "/")):
                live.update(found)
            else:
                uplifted.append(Path(path))
    return live | uplifted_units(uplifted)


def uplifted_units(paths: list[Path]) -> set[str]:
    """The units whose `out` holds the same file as each copy Cargo hard-linked up into a profile
    folder (or its `examples`). A unit's library keeps a `-<hash>` its copy drops."""
    outputs: dict[Path, dict[str, list[Path]]] = {}
    units: set[str] = set()
    for path in paths:
        if not path.is_file():
            continue
        profile = next((folder for folder in path.parents[:2] if (folder / "build").is_dir()), None)
        if profile is None:
            continue
        if profile not in outputs:
            outputs[profile] = {}
            for entry in profile.glob("build/*/*/out/*"):
                outputs[profile].setdefault(HASHED.sub("", entry.name), []).append(entry)
        units.update(entry.parent.parent.name for entry in outputs[profile].get(path.name, ()) if os.path.samefile(entry, path))
    return units


def superseded(saved: str, caches: list[dict]) -> list[dict]:
    """The caches `saved` replaces: the same name with another inputs hash or commit. A name can start
    another (`rust-rust-linux-` and `rust-rust-linux-clippy-`), so the whole key has to match."""
    parts = GENERATION.fullmatch(saved)
    if parts is None:
        sys.exit(f"{saved!r} is not a <name>-<inputs hash>-<commit> cache key")
    kept = next((cache for cache in caches if cache["key"] == saved), None)
    if kept is None:
        return []
    return [cache for cache in caches
            if (other := GENERATION.fullmatch(cache["key"])) and other[1] == parts[1]
            and cache["key"] != saved and cache["createdAt"] <= kept["createdAt"]]


def retire(saved: str) -> int:
    """Delete what `saved` replaces. Whatever GitHub will not list or delete is left for it to evict, so tidying
    never fails the build that saved the cache."""
    listed = subprocess.run(["gh", "cache", "list", "--ref", "refs/heads/main", "--limit", "100", "--json", "id,key,createdAt"],
                            stdout=subprocess.PIPE, text=True, encoding="utf-8", check=False)
    if listed.returncode:
        return 0
    gone = 0
    for cache in superseded(saved, json.loads(listed.stdout)):
        gone += subprocess.run(["gh", "cache", "delete", str(cache["id"])], check=False).returncode == 0
    return gone


def profile_dirs(target: Path) -> list[Path]:
    """Every profile output folder under `target` (both `target/<profile>` and `target/<triple>/<profile>`)."""
    found: list[Path] = []
    if not target.is_dir():
        return found
    for child in sorted(target.iterdir()):
        if not child.is_dir():
            continue
        if (child / "build").is_dir():
            found.append(child)
        else:
            for grand in sorted(child.iterdir()):
                if grand.is_dir() and (grand / "build").is_dir():
                    found.append(grand)
    return found


def is_final_binary(entry: Path) -> bool:
    if not entry.is_file() and not entry.is_symlink():
        return False
    lower = entry.name.lower()
    if lower.endswith(DROP_SUFFIXES):
        return True
    if entry.suffix == "" and entry.name not in (".cargo-lock",):
        return True
    return False


def compiled_outputs(unit: Path) -> list[Path]:
    """The files rustc wrote into a unit folder's `out`; none for a build script, whose `out`
    holds the script itself or, once it has run, the OUT_DIR it writes."""
    if (unit / "run").exists():
        return []
    return [entry for entry in (unit / "out").glob("*") if entry.is_file() and not entry.name.startswith("build_script_")]


def prune_profile(profile: Path, live: set[str], *, is_host: bool = False) -> int:
    """Remove unused units, final binaries/PDBs and incremental directories from `profile`. The
    `.fingerprint` and `deps` folders of Cargo before 1.97 hold nothing it reads now and go whole."""
    removed = 0
    for folder in (".fingerprint", "deps", "incremental"):
        if (profile / folder).is_dir():
            shutil.rmtree(profile / folder)
            removed += 1
    unit_drop = tuple(s for s in DROP_SUFFIXES if s != ".dll") if is_host else DROP_SUFFIXES
    for package in list((profile / "build").glob("*")):
        for unit in list(package.glob("*")):
            if UNIT_NAME.fullmatch(unit.name) and unit.name in live:
                for entry in compiled_outputs(unit):
                    if entry.name.lower().endswith(unit_drop):
                        entry.unlink()
                        removed += 1
            else:
                if unit.is_dir() and not unit.is_symlink():
                    shutil.rmtree(unit)
                else:
                    unit.unlink()
                removed += 1
        if package.is_dir() and not any(package.iterdir()):
            package.rmdir()
    for entry in list(profile.iterdir()):
        if is_final_binary(entry):
            entry.unlink()
            removed += 1
    return removed


def head_commit(root: Path = ROOT) -> str:
    done = subprocess.run(["git", "-C", str(root), "rev-parse", "HEAD"], capture_output=True, text=True, check=True)
    return done.stdout.strip()


def prune_target(target: Path, messages_path: Path, commit: str | None = None, root: Path = ROOT) -> tuple[int, int]:
    messages = messages_path.read_text(encoding="utf-8", errors="replace")
    live = live_units(messages)
    removed = sum(prune_profile(profile, live, is_host=(profile.parent == target)) for profile in profile_dirs(target))
    timings = target / "cargo-timings"
    if timings.is_dir():
        shutil.rmtree(timings)
        removed += 1
    target.mkdir(parents=True, exist_ok=True)
    (target / BUILT_FROM).write_text((commit or head_commit(root)) + "\n", encoding="utf-8")
    return len(live), removed


def summarize_timings(target: Path, top: int = 12) -> list[str]:
    """Summarize the newest Cargo `--timings` HTML report (slowest units + aws-lc-*)."""
    timings_dir = target / "cargo-timings"
    if not timings_dir.is_dir():
        return []
    reports = sorted(timings_dir.glob("cargo-timing*.html"), key=lambda p: p.stat().st_mtime)
    if not reports:
        return []
    text = reports[-1].read_text(encoding="utf-8", errors="replace")
    match = re.search(r"const UNIT_DATA = (\[.*?\]);", text, re.S)
    if not match:
        return []
    units = json.loads(match.group(1))
    lines = []
    aws = [u for u in units if str(u.get("name", "")).startswith("aws-lc")]
    if aws:
        lines.append("aws-lc timings:")
        for u in aws:
            lines.append(f"  {u['duration']:6.1f}s  {u['name']} {u.get('target', '')}".rstrip())
    lines.append(f"top {top} units:")
    for u in sorted(units, key=lambda item: float(item.get("duration", 0.0)), reverse=True)[:top]:
        lines.append(f"  {u['duration']:6.1f}s  {u['name']} {u.get('target', '')}".rstrip())
    return lines


def _copy_tree_filtered(
    src: Path,
    dst: Path,
    *,
    skip_suffixes: tuple[str, ...] = (),
    top_level_only: bool = False,
) -> int:
    pairs: list[tuple[Path, Path]] = []
    for root, dirs, files in os.walk(src):
        if top_level_only:
            dirs.clear()
        rel = Path(root).relative_to(src)
        target_dir = dst / rel
        target_dir.mkdir(parents=True, exist_ok=True)
        for name in files:
            if skip_suffixes and name.lower().endswith(skip_suffixes):
                continue
            pairs.append((Path(root) / name, target_dir / name))
    with ThreadPoolExecutor(max_workers=8) as pool:
        list(pool.map(lambda pair: shutil.copyfile(pair[0], pair[1]), pairs))
    return len(pairs)


def _version_key(path: Path) -> tuple[int, ...]:
    return tuple(int(part) for part in re.findall(r"\d+", path.name))


def locate_windows_sdk() -> tuple[Path, Path, Path]:
    """Find the newest local MSVC toolset and Windows 10 SDK Include/Lib folders."""
    vswhere = Path(r"C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe")
    installs: list[Path] = []
    if vswhere.is_file():
        found = subprocess.run(
            [str(vswhere), "-latest", "-products", "*", "-requires", "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property", "installationPath"],
            capture_output=True, text=True,
        )
        if found.returncode == 0 and found.stdout.strip():
            installs.append(Path(found.stdout.strip()))
    for base in (Path(r"C:\Program Files\Microsoft Visual Studio"), Path(r"C:\Program Files (x86)\Microsoft Visual Studio")):
        if base.is_dir():
            installs.extend(sorted(base.glob("*/*")))
    msvc_dirs = [d for inst in installs for d in (inst / "VC" / "Tools" / "MSVC").glob("*") if d.is_dir()]
    if not msvc_dirs:
        raise FileNotFoundError("MSVC toolset not found under Visual Studio installation")
    msvc = max(msvc_dirs, key=_version_key)
    kits = Path(r"C:\Program Files (x86)\Windows Kits\10")
    inc_dirs = [d for d in (kits / "Include").glob("10.*") if (d / "ucrt").is_dir() and (d / "um").is_dir()]
    lib_dirs = [d for d in (kits / "Lib").glob("10.*") if (d / "ucrt" / "x64").is_dir() and (d / "um" / "x64").is_dir()]
    if not inc_dirs or not lib_dirs:
        raise FileNotFoundError(f"Windows 10 SDK Include/Lib not found under {kits}")
    return msvc, max(inc_dirs, key=_version_key), max(lib_dirs, key=_version_key)


def stage_xwin(out_dir: Path, msvc: Path | None = None, sdk_include: Path | None = None, sdk_lib: Path | None = None) -> int:
    """Copy x86_64 MSVC CRT and Windows SDK into `cargo-xwin`'s `<out>/xwin` layout."""
    if msvc is None or sdk_include is None or sdk_lib is None:
        msvc, sdk_include, sdk_lib = locate_windows_sdk()
    xwin = out_dir / "xwin"
    if xwin.exists():
        shutil.rmtree(xwin)
    copied = 0
    copied += _copy_tree_filtered(msvc / "include", xwin / "crt" / "include")
    copied += _copy_tree_filtered(msvc / "lib" / "x64", xwin / "crt" / "lib" / "x86_64", skip_suffixes=(".pdb",), top_level_only=True)
    for sub in ("ucrt", "um", "shared"):
        src = sdk_include / sub
        if src.is_dir():
            copied += _copy_tree_filtered(src, xwin / "sdk" / "include" / sub)
    for sub in ("ucrt", "um"):
        copied += _copy_tree_filtered(sdk_lib / sub / "x64", xwin / "sdk" / "lib" / sub / "x86_64", skip_suffixes=(".pdb",), top_level_only=True)
    (xwin / "DONE").write_text("x86_64\n", encoding="utf-8")
    return copied


INCLUDE_RE = re.compile(rb'^\s*#\s*include\s*[<"]([^">\\/\r\n]+)[">]', re.M)


def lowercase_xwin(root_dir: Path) -> int:
    """Create lowercase and include-cased symlinks in `xwin/{crt,sdk}` for case-sensitive Linux builds."""
    xwin = root_dir / "xwin"
    linked = 0
    for tree in (xwin / "crt", xwin / "sdk"):
        if not tree.is_dir():
            continue
        for current, _, files in os.walk(tree):
            folder = Path(current)
            for name in files:
                lower = name.lower()
                if lower != name:
                    alias = folder / lower
                    if not alias.exists() and not alias.is_symlink():
                        os.symlink(name, alias)
                        linked += 1
    for lib_parent in (xwin / "crt" / "lib", xwin / "sdk" / "lib" / "ucrt", xwin / "sdk" / "lib" / "um"):
        if (lib_parent / "x86_64").is_dir():
            alias = lib_parent / "x64"
            if not alias.exists() and not alias.is_symlink():
                os.symlink("x86_64", alias)
                linked += 1
    include_dirs = [
        xwin / "crt" / "include",
        xwin / "sdk" / "include" / "ucrt",
        xwin / "sdk" / "include" / "um",
        xwin / "sdk" / "include" / "shared",
    ]
    by_lower: dict[str, list[tuple[Path, str]]] = {}
    referenced: set[str] = set()
    for inc in include_dirs:
        if not inc.is_dir():
            continue
        for entry in inc.iterdir():
            if not entry.is_file() or entry.is_symlink():
                continue
            by_lower.setdefault(entry.name.lower(), []).append((inc, entry.name))
            try:
                data = entry.read_bytes()
            except OSError:
                continue
            for match in INCLUDE_RE.finditer(data):
                try:
                    referenced.add(match.group(1).decode("ascii"))
                except UnicodeDecodeError:
                    pass
    for wanted in sorted(referenced):
        for folder, actual in by_lower.get(wanted.lower(), ()):
            if wanted != actual:
                alias = folder / wanted
                if not alias.exists() and not alias.is_symlink():
                    os.symlink(actual, alias)
                    linked += 1
    return linked


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    prune_cmd = commands.add_parser("prune", help="prune target dir to live units and record HEAD")
    prune_cmd.add_argument("--target", required=True, type=Path)
    prune_cmd.add_argument("--messages", required=True, type=Path)
    prune_cmd.add_argument("--commit")
    retire_cmd = commands.add_parser("retire", help="delete main's older caches of the same name as a saved one")
    retire_cmd.add_argument("--key", required=True)
    timings_cmd = commands.add_parser("timings", help="print slowest units and aws-lc timings from cargo-timings")
    timings_cmd.add_argument("--target", required=True, type=Path)
    stage_cmd = commands.add_parser("stage-xwin", help="stage local Windows MSVC CRT and SDK into cargo-xwin layout")
    stage_cmd.add_argument("--out", required=True, type=Path)
    lower_cmd = commands.add_parser("lowercase-xwin", help="add lowercase symlinks to a staged cargo-xwin directory")
    lower_cmd.add_argument("--dir", required=True, type=Path)
    args = parser.parse_args(argv)
    if args.command == "prune":
        live_count, removed = prune_target(args.target, args.messages, args.commit)
        print(f"release cache: kept {live_count} live units, pruned {removed} entries in {args.target}", flush=True)
    elif args.command == "retire":
        print(f"release cache: retired {retire(args.key)} older generations of {args.key}", flush=True)
    elif args.command == "timings":
        for line in summarize_timings(args.target):
            print(line, flush=True)
    elif args.command == "stage-xwin":
        copied = stage_xwin(args.out)
        print(f"xwin sdk: staged {copied} files into {args.out / 'xwin'}", flush=True)
    elif args.command == "lowercase-xwin":
        linked = lowercase_xwin(args.dir)
        print(f"xwin sdk: created {linked} case-insensitivity symlinks in {args.dir / 'xwin'}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
