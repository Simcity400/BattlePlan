"""Builds vectors.rs against libraries of the Rust app that a worktree has built already, and runs it.

    python blood/apps/parity/R1/reference.py BUILD ROWS OUT [PART ..]

BUILD: target/release/build of a worktree at the reference commit that has built the program `reference`. Its replay-data
has the rows of the app's own tests (the feature test-support); another one beside it may lack them.
ROWS: the folder that `reference rows` wrote. OUT gets NAME.rust for each part, or only for the parts named here.
"""
from pathlib import Path
import subprocess
import sys

build, rows, out = map(Path, sys.argv[1:4])
out.mkdir(parents=True, exist_ok=True)


def newest(crate):
    found = list(build.glob(f"{crate}/*/out/lib{crate.replace('-', '_')}-*.rlib"))
    if crate == "replay-data":
        found = [path for path in found if path.read_bytes().count(b"sample_extended_table") > 9]
    if not found:
        sys.exit(f"{build} has no {crate}: build `reference` there with tools/cargo.py --local")
    return max(found, key=lambda path: path.stat().st_mtime).as_posix()


args = [part for folder in build.glob("*/*/out") for part in ("-L", f"dependency={folder.as_posix()}")]
for crate in ("replay-data", "replay-identity", "crc32fast"):
    args += ["--extern", f"{crate.replace('-', '_')}={newest(crate)}"]
listed = out / "rustc.args"
listed.write_text("\n".join(args), encoding="utf-8")
program = out / "vectors.exe"
source = Path(__file__).with_name("vectors.rs")
subprocess.run(["rustc", "+1.100.1", "--edition", "2024", "-C", "linker=lld-link", "-O", str(source), f"@{listed}", "-o", str(program)], check=True, timeout=900)
subprocess.run([str(program), str(rows), str(out), *sys.argv[4:]], check=True, timeout=1500)
