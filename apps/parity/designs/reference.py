"""Builds the Rust side: the app's own windows of the game, opened by themselves and written down.

    python apps/parity/designs/reference.py TREE OUT [--only-write]

TREE: a worktree of the Rust app at the reference commit (5cab099c3a, pull request 2060). OUT gets designs-parity.exe and what stands beside it.
"""
from pathlib import Path
import shutil
import subprocess
import sys

tree, out = map(Path, sys.argv[1:3])
here = Path(__file__).with_name("reference")
crate = tree / "crates/designs-parity"


def put(path, pairs):
    """Every old text stands once. What is there already stays."""
    file = tree / path
    text = file.read_bytes().decode("utf-8").replace("\r\n", "\n")
    for old, new in pairs:
        if new in text:
            continue
        assert text.count(old) == 1, (path, text.count(old), old)
        text = text.replace(old, new)
    file.write_bytes(text.encode("utf-8"))


(crate / "src").mkdir(parents=True, exist_ok=True)
shutil.copy(here / "Cargo.toml", crate / "Cargo.toml")
for name in ("main.rs", "tell.rs"):
    shutil.copy(here / name, crate / "src" / name)
# The pictures of a window have numbers; its files say which is which.
put("crates/viewer-window-host/src/lib.rs", [
    ("    pub textures: IconTextures,\n    pub lazy: Arc<LazyTextures>,\n    pub effects:", "    pub textures: IconTextures,\n    pub images: Vec<viewer_gpu::textures::GuiSource>,\n    pub lazy: Arc<LazyTextures>,\n    pub effects:"),
    ("            textures: IconTextures::new(device, queue, &[])?,\n", "            textures: IconTextures::new(device, queue, &[])?,\n            images: Vec::new(),\n"),
    ("            textures,\n            lazy: Arc::clone(&cached.lazy),\n            effects:", "            textures,\n            images: cached.images.clone(),\n            lazy: Arc::clone(&cached.lazy),\n            effects:"),
    # DP_NO_DLC: bits of the recorded DLC that count as not there, because no recording of ours lacks By Blood Alone or Man the Guns.
    ("        let frame: Arc<DecodedFrame> = Arc::from(read_through(frames, branch, request.hour, tables)?);\n", "        let mut frame = read_through(frames, branch, request.hour, tables)?;\n        if let Some(hidden) = std::env::var(\"DP_NO_DLC\").ok().and_then(|own| own.parse::<u32>().ok()) {\n            let own = &mut frame.tables[TableId::SimulationFeatures.index()];\n            if let replay_frame::frame::TableView::Complete(replay_data::rows::TableRows::SimulationFeatures(rows)) = own.held() {\n                let mut rows = rows.clone();\n                for row in &mut rows { row.dlc_mask &= !hidden }\n                *own = replay_frame::frame::TableView::Complete(replay_data::rows::TableRows::SimulationFeatures(rows)).into();\n            }\n        }\n        let frame: Arc<DecodedFrame> = Arc::from(frame);\n"),
])
# DP_WHOLE_GRIDS: a template's grids get the empty squares that the game doesn't keep. Without them the app takes a unit that is set behind the last one and does nothing, a fault of its own
# (bugs-found.md); with them everything else about a changed template can be compared.
put("crates/viewer-game-windows/src/division_designer.rs", [
    ("        Recorded::Value(Some(layout)) => Ok(layout.as_ref().clone()),\n        _ => Err(NOT_READ.to_owned()),\n    });\n    let grids", "        Recorded::Value(Some(layout)) => Ok({\n            let mut whole = layout.as_ref().clone();\n            if std::env::var_os(\"DP_WHOLE_GRIDS\").is_some() { for grid in [&mut whole.regiments, &mut whole.support, &mut whole.regimental_support] { grid.cells.resize((grid.columns * grid.rows) as usize, TemplateCell::default()) } }\n            whole\n        }),\n        _ => Err(NOT_READ.to_owned()),\n    });\n    let grids"),
])
names = [line.split(".")[0] for line in (here / "Cargo.toml").read_text().split("[dependencies]\n")[1].splitlines() if line]
lock = '[[package]]\nname = "designs-parity"\nversion = "0.1.0"\ndependencies = [\n' + "".join(f' "{name}",\n' for name in names) + "]\n\n"
text = (tree / "Cargo.lock").read_bytes().decode("utf-8").replace("\r\n", "\n")
if 'name = "designs-parity"' not in text:
    parts = text.split("[[package]]\n")
    at = next(i for i, part in enumerate(parts) if i and part.split('"')[1] > "designs-parity")
    parts[at] = lock.removeprefix("[[package]]\n") + "[[package]]\n" + parts[at]
    (tree / "Cargo.lock").write_bytes("[[package]]\n".join(parts).encode("utf-8"))
if "--only-write" not in sys.argv:
    out.mkdir(parents=True, exist_ok=True)
    subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "designs-parity", "--out", str(out)], cwd=tree, check=True)
