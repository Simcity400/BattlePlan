"""Builds the Rust side: spool.rs and session.rs beside the Rust app's own crates, on Boat.

    python blood/parity/R6/reference.py TREE OUT

TREE: a worktree of the Rust app at the reference commit; it gets the files as examples of replay-live, and two functions of
replay::campaign that only the crate itself could call become public. OUT gets r6_spool.exe:

    r6_spool.exe hours RECORDING FOLDER SEED HOURS    hands recorded hours over as a collector does: FOLDER/given, and the spool and journal in FOLDER/rust.
                                                      With `map` behind it, as a collector does that records for the map alone
    r6_spool.exe damaged FOLDER SEED COUNT            reads them cut off and damaged: FOLDER/cases and FOLDER/damaged.rust
    r6_spool.exe resealed FOLDER SEED COUNT           the same with a wrong byte whose sum is right, and every table of every frame: FOLDER/sealed, FOLDER/sealed.rust
    r6_spool.exe reordered FOLDER SEED COUNT          spools with records that are lost, twice there or in another order: FOLDER/order, FOLDER/order.rust
    r6_spool.exe recovery FOLDER ROUNDS               the thread time of reading a spool and a journal. `hours` tells its own; with seed 0 it
                                                      hands over as little as a unit that knows what changed
    r6_spool.exe read FOLDER OUT                      tells what a spool and a journal hold, also those that ours wrote

and r6_session.exe:

    r6_session.exe told RECORDING OUT                 what a recording says beside its hours, and OUT.state, the recorder's entry
    r6_session.exe facts RECORDING FILE OUT           the pack of game facts in a session's file, if it is of the recording's content
    r6_session.exe hold FILE GO                       opens a recording as its writer until there is a file GO; GO.said and GO.place tell of it
    r6_session.exe still FILE OUT                     whether somebody still records into it
    r6_session.exe shapes OUT                         what the recorder's store is told of every table
    r6_session.exe spool FOLDER OUT                   the history that a spool tells
    r6_session.exe damaged RECORDING FOLDER SEED COUNT    the same of damaged copies: FOLDER/cases and FOLDER/damaged.rust
    r6_session.exe commands FOLDER SEED COUNT         made-up players' commands: FOLDER/given and FOLDER/orders.rust
    r6_session.exe orders RECORDING FOLDER            the same for the commands of a recording
    r6_session.exe time RECORDING ROUNDS              the thread time of counting its players' commands
    r6_session.exe history FOLDER SEED COUNT          made-up records: FOLDER/given and FOLDER/history.rust
"""
from pathlib import Path
import shutil
import subprocess
import sys

tree, out = map(Path, sys.argv[1:3])
examples = tree / "crates/replay-live/examples"
examples.mkdir(exist_ok=True)
for name in ["spool", "session"]:
    shutil.copyfile(Path(__file__).with_name(f"{name}.rs"), examples / f"r6_{name}.rs")
manifest = tree / "crates/replay-live/Cargo.toml"
text = manifest.read_text(encoding="utf-8")
if "crc32fast" not in text:
    manifest.write_text(text.replace("serde_json.workspace = true\n", 'serde_json.workspace = true\n\n[dev-dependencies]\ncrc32fast = "1"\nreplay-capture-spool = { workspace = true, features = ["test-support"] }\n', 1), encoding="utf-8", newline="\n")
campaign = tree / "crates/replay/src/campaign.rs"
text = campaign.read_text(encoding="utf-8")
for name in ["build_history", "validate_records"]:
    text = text.replace(f"\nfn {name}(", f"\npub fn {name}(")
campaign.write_text(text, encoding="utf-8", newline="\n")
subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "replay-live", "--example", "r6_spool", "--example", "r6_session", "--out", str(out)], cwd=tree, check=True)
