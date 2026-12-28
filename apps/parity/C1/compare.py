"""Compares unit C1 with the Rust app's own code: builds the oracle against the libraries of the reference checkout,
runs it and the Blood program on the same inputs and shows where the first lines differ.

usage: compare.py --rust BUILD_DIR --work DIR --game GAME [--mod MOD] [--blood PROGRAM] [KIND ...]
BUILD_DIR is target/release/build of the checkout of blood-reference. KIND: numbers grammar textures pictures sizes cursors mounts (after stacks.py)
      packs (after `oracle.exe cut-packs WORK RECORDING ..`) recorded (after both) defines visual (after stacks.py)
      extra helpers places (after more.py) changes (after changes.py)
"""
import argparse
import itertools
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

from folders import forget

HERE = Path(__file__).parent
CRATES = ["content_reader_define_values", "content_reader_image", "content_reader_layers", "content_reader_parser", "content_reader_save_core", "recording_format", "replay_identity", "sha2", "zstd"]
INPUTS = {"numbers": "words.bin", "grammar": "texts.list", "textures": "textures.list", "pictures": "pictures.list", "sizes": "pictures.list", "cursors": "cursors.list", "mounts": "stacks.list", "packs": "packs.list", "recorded": "recorded.list", "defines": "defines.list", "visual": "visual.list",
          "extra": "extra.list", "changes": "changes/steps.list", "helpers": "helpers.list", "places": "places.list"}


NEEDED = "blake3 content_reader_image content_reader_parser engine_allocation engine_executable job_priority miniz_oxide replay_identity rmp_serde serde serde_json sha2 windows_sys zstd".split()


def libraries(build, work):
    """The libraries for the oracle, chosen once for a work folder. The layers' crate is compiled anew from this checkout's source, with
    the feature that gives the recorder its writer of packs, because the reference checkout holds it without."""
    chosen, own = work / "libraries.txt", work / "libcontent_reader_layers.rlib"
    if chosen.exists():
        return chosen
    folders = [x for folder in sorted(build.glob("*/*/out")) for x in ("-L", f"dependency={folder.as_posix()}")]
    (work / "folders.txt").write_text("\n".join(folders))
    built = {name: sorted(build.glob(f"*/*/out/lib{name}-*.rlib"), key=lambda path: -path.stat().st_mtime) for name in {*CRATES, *NEEDED}}
    source = HERE.parents[3] / "crates/content-reader-layers/src/lib.rs"
    several = [name for name in NEEDED if len(built[name]) > 1]
    for picked in itertools.product(*(built[name] for name in several)):
        use = {name: built[name][0] for name in NEEDED} | dict(zip(several, picked))
        externs = [x for name, path in use.items() for x in ("--extern", f"{name}={path.as_posix()}")]
        command = ["rustc", "+1.100.1", "--edition", "2024", "--crate-name", "content_reader_layers", "--crate-type", "rlib", "-O", "--cap-lints", "allow", "--cfg", 'feature="recording"', str(source), "-o", str(own), *externs, f"@{work / 'folders.txt'}"]
        if subprocess.run(command, capture_output=True).returncode == 0:
            externs = {name: use.get(name, built[name][0]) for name in CRATES} | {"content_reader_layers": own}
            chosen.write_text("\n".join(folders + [x for name, path in externs.items() for x in ("--extern", f"{name}={path.as_posix()}")]))
            return chosen
    raise SystemExit("no set of the reference checkout's libraries fits the layers' crate")


def compiled(source, program, build, work):
    if program.exists() and program.stat().st_mtime > max(path.stat().st_mtime for path in (source, *HERE.glob("*.rs"))):
        return program
    subprocess.run(["rustc", "+1.100.1", "--edition", "2024", "-C", "linker=lld-link", "-O", str(source), f"@{libraries(build, work)}", "-o", str(program)], check=True)
    return program


PLACES_HEAD = """use content_reader_parser::{fields::invalid as content_error, parser::{self, Document}};
use replay_identity::same_mod_id;
use std::{fmt::Write as _, fs, io, path::{Path, PathBuf}};
mod folder { pub fn names(path: &std::path::Path) -> std::io::Result<Vec<std::ffi::OsString>> { std::fs::read_dir(path)?.map(|entry| entry.map(|entry| entry.file_name())).collect() } }
fn invalid(why: impl Into<String>) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, why.into()) }
#[derive(Clone, Copy, PartialEq)]
enum Location { Folder, Archive }
"""
PLACES_TAIL = """
fn unsystem(text: &str) -> String {
    let mut text = text.replace("\\\\\\\\?\\\\", "");
    while let Some(end) = text.find("(os error ") { let from = text[..end].rfind(": ").map_or(0, |at| at + 2); let to = end + text[end..].find(')').unwrap() + 1; text.replace_range(from..to, "<system>"); }
    text.replace('\\\\', "\\\\\\\\")
}
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = String::new();
    for line in fs::read_to_string(&args[1]).unwrap().lines() {
        let p: Vec<&str> = line.split('\\t').collect();
        let some = |text: &'static str| text;
        let _ = some;
        let found = same_mod_here(p[0], Path::new(p[1]), (!p[2].is_empty()).then(|| Path::new(p[2])), (!p[3].is_empty()).then_some(p[3]), if p[4] == "folder" { Location::Folder } else { Location::Archive });
        writeln!(out, "{line} | {}", match found { Ok(path) => unsystem(&path.display().to_string()), Err(error) => format!("!{} {}", error.kind() == io::ErrorKind::NotFound, unsystem(&error.to_string())) }).unwrap();
    }
    fs::write(&args[2], out).unwrap();
}
"""


def places(build, work):
    """The app compiles the functions that find a mod by a Windows path only for Linux. Here they are cut out of its source."""
    source = (HERE.parents[3] / "crates/content-reader-layers/src/content.rs").read_text(encoding="utf-8")
    cut = []
    for name in ("scalar", "located", "windows_parts", "same_mod_here", "installed_mod_id", "folded_path", "folded_candidates"):
        cut.append(re.search(rf"^(?:pub\(super\) )?fn {name}\(.*?^}}$", source, re.M | re.S).group().replace("pub(super) ", ""))
    text = PLACES_HEAD + "\n".join(cut) + PLACES_TAIL
    path = work / "places.rs"
    if not path.exists() or path.read_text(encoding="utf-8") != text:
        path.write_text(text, encoding="utf-8")
    return compiled(path, work / "places.exe", build, work)


def folders_that_change(work, rust, env):
    """Each program gets its own copy of the folders, and a list of steps that begins with where its copy lies."""
    import _winapi
    steps = (work / "changes/steps.list").read_text(encoding="utf-8")
    lists = {}
    for who in ("rust", "blood"):
        root = work / "changes" / who
        forget(root)
        shutil.copytree(work / "changes/base", root)
        for line in (work / "changes/links.list").read_text().splitlines():
            kind, link, target = [cell.replace("~", str(root)).replace("/", "\\") for cell in line.split("\t")]
            if kind == "file":
                os.symlink(target, link)
            else:
                _winapi.CreateJunction(target, link)
        for path in {*root.glob("*/*/mod/*.mod"), *root.glob("*/*/mod/zz.*"), *root.glob("*/shared/*.mod")}:
            path.write_text(path.read_text().replace("@ROOT@", root.as_posix()), newline="\n")
        for line in (work / "changes/packs.list").read_text().splitlines():
            pack = root / line.removeprefix("~/")
            if who == "rust":
                case = root / pack.stem
                subprocess.run([rust, "carry", case / "game", case / "player", work / "changes/cache", pack], check=True, env=env)
            else:
                shutil.copy(work / "changes/rust" / pack.name, pack)
        for line in (work / "changes/denied.list").read_text().splitlines():
            subprocess.run(["icacls", str(root / line.removeprefix("~/")), "/deny", "*S-1-1-0:(RD)"], check=True, capture_output=True)
        lists[who] = work / f"changes/{who}.list"
        lists[who].write_text(f"{root}\n{steps}", encoding="utf-8", newline="\n")
    return lists


OVER, STANDS = "  over", "  stands"
KINDS = ("mount", "carried", "bare", "installed")
LISTED = {"changes": {(f"> case {case}", ours, theirs): lines for ours, theirs, cases in (
    (OVER, STANDS, {"linked-missing": 1, "linked-listing": 1, "exe-mounted-twice": 2, "relinked-game-installed": 2, "relinked-look": 2, "unlinked-mod-mount": 2, "unlinked-mod-installed": 2}),
    (OVER, STANDS, {f"{what}-{way}": lines for what in ("mod-returns", "mod-folder-returns", "mods-return", "workshop-item-returns", "workshop-returns", "integrated-returns") for way, lines in (("looked", 1), ("heard", 2))}),
    (OVER, STANDS, {f"relinked-{what}-{how}": 2 for what in ("mod", "player-mods") for how in KINDS if (what, how) != ("player-mods", "installed")}),
    (STANDS, OVER, {"relinked-unread": 2, "relinked-one-dlc": 2, "replaced-carried-in-place": 1} | {f"listed-overwritten-{how}": 2 for how in KINDS}),
) for case, lines in cases.items()}}


def differences(kind, ours, theirs, shown):
    count = lines = 0
    where = ""
    listed = dict(LISTED.get(kind, {}))
    with open(ours, encoding="utf-8", errors="surrogateescape", newline="\n") as a, open(theirs, encoding="utf-8", errors="surrogateescape", newline="\n") as b:
        for x, y in itertools.zip_longest(a, b):
            lines += 1
            if y and y.startswith(("== ", "> case", "pick ")):
                where = y.strip()[:140]
            if x != y and listed.get(meant := (where, (x or "").rstrip("\n"), (y or "").rstrip("\n"))):
                listed[meant] -= 1
                continue
            if x != y:
                count += 1
                if count <= shown:
                    parts = [(p, q) for p, q in itertools.zip_longest((x or "").split(" | "), (y or "").split(" | ")) if p != q]
                    print(f"  line {lines}, below {where!r}: {(y or '').split(' | ')[0][:150]!r}")
                    for p, q in parts[:3]:
                        print(f"    blood {(p or '')[:260]!r}\n    rust  {(q or '')[:260]!r}")
    for (part, mine, _), lines_left in listed.items():
        if lines_left:
            count += 1
            print(f"  not met, though listed: {part!r} with {mine!r}")
    return count, lines


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rust", type=Path, required=True)
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--game", required=True)
    parser.add_argument("--mod")
    parser.add_argument("--blood", type=Path)
    parser.add_argument("--without-tables", action="store_true", help="for a branch without unit C2: leave out what Rust says about the tables of the game's program")
    parser.add_argument("--show", type=int, default=5)
    parser.add_argument("kinds", nargs="*")
    args = parser.parse_args()
    args.work.mkdir(parents=True, exist_ok=True)
    rust = compiled(HERE / "oracle.rs", args.work / "oracle.exe", args.rust, args.work)
    theirs_only = os.environ | {name: str((args.work / "data").resolve()) for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE")} | ({"C1_WITHOUT_TABLES": "1"} if args.without_tables else {})
    if not (args.work / "words.bin").exists():
        subprocess.run([rust, "inputs", args.work, args.game, *([args.mod] if args.mod else [])], check=True, env=theirs_only)
    failed = 0
    for kind in args.kinds or INPUTS:
        source, theirs, ours = args.work / INPUTS[kind], args.work / f"{kind}.rust", args.work / f"{kind}.blood"
        program = places(args.rust, args.work) if kind == "places" else rust
        lists = folders_that_change(args.work, rust, theirs_only) if kind == "changes" else {"rust": source, "blood": source}
        if kind == "changes" or not theirs.exists() or theirs.stat().st_mtime < max(program.stat().st_mtime, source.stat().st_mtime):
            subprocess.run([program, kind, lists["rust"], theirs], check=True, env=theirs_only)
        if args.blood:
            run = subprocess.run([args.blood, kind, lists["blood"], ours])
            if run.returncode:
                print(f"{kind}: the Blood program ended with {run.returncode}")
                failed += 1
                continue
            count, lines = differences(kind, ours, theirs, args.show)
            meant = sum(LISTED.get(kind, {}).values())
            print(f"{kind}: {count} of {lines} lines differ{f', besides {meant} on purpose' if meant else ''}")
            failed += count > 0
    raise SystemExit(1 if failed else 0)


if __name__ == "__main__":
    main()
