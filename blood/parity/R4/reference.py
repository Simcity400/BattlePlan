"""Builds the Rust side: script.rs and hours.rs beside the Rust app's own crates, on Boat.

    python blood/parity/R4/reference.py TREE OUT

TREE: a worktree of the Rust app at the reference commit; it gets the files as an example of recording-writer. OUT gets r4_script.exe:

    r4_script.exe seeds FROM TO PREFIX [HOURS]     made-up calls to the writer: PREFIXn.script and the recording PREFIXn.rust
    r4_script.exe hours FROM TO PREFIX [HOURS]     made-up hours of the recorder's store: PREFIXn.hours, .rust and .trace
    r4_script.exe dump RECORDING SCRIPT [HOURS] [--cycles]     a recording as calls to the writer, with compactions if asked
    r4_script.exe play SCRIPT RECORDING [--trace]
    r4_script.exe take-up RECORDING PREFIX         goes on with a recording that is still written, and ends it
"""
from pathlib import Path
import shutil
import subprocess
import sys

tree, out = map(Path, sys.argv[1:3])
example = tree / "crates/recording-writer/examples/r4_script"
example.mkdir(parents=True, exist_ok=True)
shutil.copyfile(Path(__file__).with_name("script.rs"), example / "main.rs")
shutil.copyfile(Path(__file__).with_name("hours.rs"), example / "hours.rs")
subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "recording-writer", "--example", "r4_script", "--out", str(out)], cwd=tree, check=True)
