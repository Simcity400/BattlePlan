"""Lays the Rust side of the comparison into a checkout of blood/Z6-recorder, as the example `events` of trace-replay."""
from pathlib import Path
import shutil
import sys

here = Path(__file__).resolve().parent
crate = Path(sys.argv[1]).resolve() / "crates" / "trace-replay"
into = crate / "examples" / "events"
into.mkdir(parents=True, exist_ok=True)
for name in ("main.rs", "calls.rs", "world.rs", "recorded.rs", "tables.rs"):
    shutil.copyfile(here / name, into / name)
for name in ("pages.rs", "trace.rs"):
    shutil.copyfile(crate / "src" / name, into / name)
manifest = crate / "Cargo.toml"
text = manifest.read_text(encoding="utf-8")
if "[dev-dependencies]" not in text:
    names = ("engine-decisions", "engine-events", "engine-focus", "engine-peace", "engine-power-balance", "engine-scripts", "game-values")
    text = text.replace("[lints]", "[dev-dependencies]\n" + "".join(f"{name}.workspace = true\n" for name in names) + "\n[lints]")
    manifest.write_text(text, encoding="utf-8", newline="\n")
