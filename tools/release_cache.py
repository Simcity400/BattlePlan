"""Prune a Cargo release target directory to the live units of the last build (Python 3.11+).

usage: python tools/release_cache.py prune --target DIR --messages JSONL [--commit SHA]

Reads Cargo's `--message-format=json-render-diagnostics` output, keeps only the `.fingerprint`,
`build` and `deps` entries whose 16-hex unit hash the build used, drops final binaries, shared
libraries, PDBs and incremental state (which are large and never reused across releases), and
writes the built commit SHA to `<target>/ci-built-from` so `tools/ci.py times` sets file mtimes
accurately on the next cached run.
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BUILT_FROM = "ci-built-from"
UNIT = re.compile(r"-([0-9a-f]{16})(?=[./\\]|$)")
DROP_SUFFIXES = (".exe", ".dll", ".pdb", ".dwp", ".dSYM")


def live_units(messages: str) -> set[str]:
    """The 16-hex Cargo unit hashes present in JSON messages from a Cargo build."""
    live: set[str] = set()
    for line in messages.splitlines():
        try:
            message = json.loads(line)
        except ValueError:
            continue
        paths = list(message.get("filenames") or ())
        if message.get("reason") == "build-script-executed" and message.get("out_dir"):
            paths.append(message["out_dir"])
        for path in paths:
            live.update(UNIT.findall(str(path).replace("\\", "/")))
    return live


def profile_dirs(target: Path) -> list[Path]:
    """Every profile output folder under `target` (both `target/<profile>` and `target/<triple>/<profile>`)."""
    found: list[Path] = []
    if not target.is_dir():
        return found
    for child in sorted(target.iterdir()):
        if not child.is_dir():
            continue
        if (child / ".fingerprint").is_dir():
            found.append(child)
        else:
            for grand in sorted(child.iterdir()):
                if grand.is_dir() and (grand / ".fingerprint").is_dir():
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


def prune_profile(profile: Path, live: set[str], *, is_host: bool = False) -> int:
    """Remove unused units, final binaries/PDBs and incremental directories from `profile`."""
    removed = 0
    for folder in (".fingerprint", "build", "deps"):
        sub = profile / folder
        if not sub.is_dir():
            continue
        for entry in list(sub.iterdir()):
            found = UNIT.search(entry.name)
            if found and found.group(1) not in live:
                if entry.is_dir() and not entry.is_symlink():
                    shutil.rmtree(entry)
                else:
                    entry.unlink()
                removed += 1
    inc = profile / "incremental"
    if inc.is_dir():
        shutil.rmtree(inc)
        removed += 1
    for entry in list(profile.iterdir()):
        if is_final_binary(entry):
            entry.unlink()
            removed += 1
    deps = profile / "deps"
    dep_drop = tuple(s for s in DROP_SUFFIXES if s != ".dll") if is_host else DROP_SUFFIXES
    if deps.is_dir():
        for entry in list(deps.iterdir()):
            if entry.is_file() and entry.name.lower().endswith(dep_drop):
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


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    prune_cmd = commands.add_parser("prune", help="prune target dir to live units and record HEAD")
    prune_cmd.add_argument("--target", required=True, type=Path)
    prune_cmd.add_argument("--messages", required=True, type=Path)
    prune_cmd.add_argument("--commit")
    timings_cmd = commands.add_parser("timings", help="print slowest units and aws-lc timings from cargo-timings")
    timings_cmd.add_argument("--target", required=True, type=Path)
    args = parser.parse_args(argv)
    if args.command == "prune":
        live_count, removed = prune_target(args.target, args.messages, args.commit)
        print(f"release cache: kept {live_count} live units, pruned {removed} entries in {args.target}", flush=True)
    elif args.command == "timings":
        for line in summarize_timings(args.target):
            print(line, flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
