"""Builds the Rust side of unit C4's comparison against the libraries of the reference checkout.

usage: oracle.py --rust BUILD_DIR --work DIR
BUILD_DIR is target/release/build of the checkout of blood-reference. The save reader is not among its libraries, so it
is compiled here, unchanged, from this checkout's crates/content-reader-save.
"""
import argparse
from pathlib import Path
import subprocess

HERE = Path(__file__).parent
TREE = HERE.parents[3]
SAVE = ["content_reader_defines", "content_reader_save_core", "content_reader_layers", "content_reader_map", "content_reader_parser", "content_reader_states", "replay_data", "content_reader_key_names"]
ORACLE = [*SAVE, "content_reader_localisation", "content_reader_script", "content_reader_military", "content_reader_politics", "content_reader_image", "engine_executable", "sha2"]


def newest(build, name):
    found = sorted(build.glob(f"*/*/out/lib{name}-*.rlib"), key=lambda path: path.stat().st_mtime)
    if not found:
        raise SystemExit(f"the reference checkout has no {name}")
    return found[-1]


def rustc(work, source, out, args):
    libraries = [Path(arg.partition("=")[2]) for arg in args if arg.endswith(".rlib")]
    if out.exists() and all(out.stat().st_mtime > path.stat().st_mtime for path in [*source.parent.rglob("*.rs"), *libraries]):
        return out
    listed = work / f"{out.stem}.args"
    listed.write_text("\n".join(args))
    subprocess.run(["rustc", "+1.100.1", "--edition", "2024", "-C", "linker=lld-link", "-O", str(source), f"@{listed}", "-o", str(out)], check=True)
    return out


def oracle(build, work):
    work.mkdir(parents=True, exist_ok=True)
    folders = [x for folder in sorted(build.glob("*/*/out")) for x in ("-L", f"dependency={folder.as_posix()}")]
    extern = lambda names: [x for name in names for x in ("--extern", f"{name}={newest(build, name).as_posix()}")]
    save = rustc(work, TREE / "crates/content-reader-save/src/lib.rs", work / "libcontent_reader_save.rlib", [*folders, *extern(SAVE), "--crate-type", "rlib", "--crate-name", "content_reader_save"])
    return rustc(work, HERE / "oracle.rs", work / "oracle.exe", [*folders, *extern(ORACLE), "-L", f"dependency={work.as_posix()}", "--extern", f"content_reader_save={save.as_posix()}"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rust", type=Path, required=True)
    parser.add_argument("--work", type=Path, required=True)
    args = parser.parse_args()
    print(oracle(args.rust, args.work))
