"""Builds the Rust side: spool.rs beside the Rust app's own crates, on Boat.

    python blood/parity/R6/reference.py TREE OUT

TREE: a worktree of the Rust app at the reference commit; it gets the file as an example of replay-live. OUT gets r6_spool.exe:

    r6_spool.exe hours RECORDING FOLDER SEED HOURS    hands recorded hours over as a collector does: FOLDER/given, and the spool and journal in FOLDER/rust
    r6_spool.exe damaged FOLDER SEED COUNT            reads them cut off and damaged: FOLDER/cases and FOLDER/damaged.rust
    r6_spool.exe read FOLDER OUT                      tells what a spool and a journal hold, also those that ours wrote
"""
from pathlib import Path
import shutil
import subprocess
import sys

tree, out = map(Path, sys.argv[1:3])
examples = tree / "crates/replay-live/examples"
examples.mkdir(exist_ok=True)
shutil.copyfile(Path(__file__).with_name("spool.rs"), examples / "r6_spool.rs")
manifest = tree / "crates/replay-live/Cargo.toml"
text = manifest.read_text(encoding="utf-8")
if "crc32fast" not in text:
    manifest.write_text(text.replace("serde_json.workspace = true\n", 'serde_json.workspace = true\n\n[dev-dependencies]\ncrc32fast = "1"\n', 1), encoding="utf-8", newline="\n")
subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "replay-live", "--example", "r6_spool", "--out", str(out)], cwd=tree, check=True)
