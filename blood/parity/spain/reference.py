"""Builds r4_goes_on.exe, the Rust app's own writer going on in a finished recording:   python blood/parity/spain/reference.py TREE OUT

TREE: a worktree of the Rust app at the reference commit; it gets goes_on.rs as an example of recording-writer."""
import pathlib, shutil, subprocess, sys

tree, out = map(pathlib.Path, sys.argv[1:3])
example = tree / "crates/recording-writer/examples/r4_goes_on"
example.mkdir(parents=True, exist_ok=True)
shutil.copyfile(pathlib.Path(__file__).with_name("goes_on.rs"), example / "main.rs")
subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "recording-writer", "--example", "r4_goes_on", "--out", str(out)], cwd=tree, check=True)
