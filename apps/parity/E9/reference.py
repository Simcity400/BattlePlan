"""Lays the Rust side of the comparison into a checkout of blood/Z6-recorder, as the example `politics` of trace-replay."""
from pathlib import Path
import shutil
import sys

here = Path(__file__).resolve().parent
crate = Path(sys.argv[1]).resolve() / "crates" / "trace-replay"
into = crate / "examples" / "politics"
into.mkdir(parents=True, exist_ok=True)
shutil.copyfile(here / "state.rs", into / "main.rs")
for name in ("fixed.rs", "single.rs", "politics.rs", "intel.rs", "grafts.rs"):
    shutil.copyfile(here / name, into / name)
for name in ("pages.rs", "trace.rs"):
    shutil.copyfile(crate / "src" / name, into / name)
manifest = crate / "Cargo.toml"
text = manifest.read_text(encoding="utf-8")
if "[dev-dependencies]" not in text:
    names = ("engine-intelligence", "engine-native-intelligence", "engine-native-parts", "engine-native-politics", "engine-stability")
    text = text.replace("[lints]", "[dev-dependencies]\n" + "".join(f"{name}.workspace = true\n" for name in names) + "\n[lints]")
    manifest.write_text(text, encoding="utf-8", newline="\n")
