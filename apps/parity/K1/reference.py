"""Lays the Rust side of the comparison into a checkout of blood/Z6-recorder, as the example `rows` of trace-replay."""
from pathlib import Path
import shutil
import sys

here = Path(__file__).resolve().parent
crate = Path(sys.argv[1]).resolve() / "crates" / "trace-replay"
into = crate / "examples" / "rows"
into.mkdir(parents=True, exist_ok=True)
shutil.copyfile(here / "rows.rs", into / "main.rs")
for name in ("cost.rs", "spread.rs", "tell.rs", "walk.rs", "watch.rs", "words.rs"):
    shutil.copyfile(here / name, into / name)
for name in ("pages.rs", "trace.rs"):
    shutil.copyfile(crate / "src" / name, into / name)
manifest = crate / "Cargo.toml"
text = manifest.read_text(encoding="utf-8")
if "[dev-dependencies]" not in text:
    names = ("collector-extended-support", "collector-primitives", "collector-hooks", "collector-projection", "collector-raw", "engine-native-parts", "replay-columnar", "replay-frame")
    text = text.replace("[lints]", "[dev-dependencies]\ncrc32fast = \"1\"\n" + "".join(f"{name}.workspace = true\n" for name in names) + "replay-journal = { workspace = true, features = [\"journal\"] }\n\n[lints]")
    manifest.write_text(text, encoding="utf-8", newline="\n")
