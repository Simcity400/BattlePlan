"""Builds the Rust side: the app's own viewer, which with MW_CASES and MW_OUT writes every window of a list down before its still picture.

    python blood/apps/parity/map-windows/reference.py TREE OUT [--only-write]

TREE: a worktree of the Rust app at the reference commit (5cab099c3a, pull request 2060). OUT gets viewer.exe and what stands beside it.
"""
from pathlib import Path
import shutil
import subprocess
import sys

tree, out = map(Path, sys.argv[1:3])
here = Path(__file__).with_name("reference")
crates = tree / "crates"


def put(path, pairs):
    """Every old text stands once. What is there already stays."""
    file = crates / path
    text = file.read_bytes().decode("utf-8").replace("\r\n", "\n")
    for old, new in pairs:
        if new in text:
            continue
        assert text.count(old) == 1, (path, text.count(old), old)
        text = text.replace(old, new)
    file.write_bytes(text.encode("utf-8"))


shutil.copy(here / "told.rs", crates / "viewer-gpu/src/textures/told.rs")
shutil.copy(here / "values.rs", crates / "viewer-combat/src/values.rs")
shutil.copy(here / "tell.rs", crates / "viewer/src/tell.rs")
shutil.copy(here / "dump.rs", crates / "viewer/src/windows_dump.rs")
put("viewer-gpu/src/textures.rs", [("mod gui;\n", "mod gui;\npub mod told;\n")])
put("viewer-world/src/scene.rs", [("        self.0.lock().icon_sources = Some(images.into());\n", "        viewer_gpu::textures::told::give(&images);\n        self.0.lock().icon_sources = Some(images.into());\n")])
put("viewer-native-gui/src/lazy_icons.rs", [
    ("            state.slots.insert(path, slot);\n        }\n", "            if let ImageSlot::Loaded { id, .. } = &slot { viewer_gpu::textures::told::late(*id, path.clone()) }\n            state.slots.insert(path, slot);\n        }\n"),
])
put("viewer-native-gui/src/native_resources.rs", [("                    images.push(GuiSource::deferred_stack(source_layers, recorded, name.to_vec(), self.decode, &texture.image));\n                    id\n                };\n", "                    images.push(GuiSource::deferred_stack(source_layers, recorded, name.to_vec(), self.decode, &texture.image));\n                    id\n                };\n                if self.uploads.is_some() { viewer_gpu::textures::told::late(id, String::from_utf8_lossy(name).into_owned()) }\n")])
put("viewer-combat/src/lib.rs", [("mod tooltips;\n", "mod tooltips;\npub mod values;\n")])
# The app's own still pictures leave the hovers out; here they are asked for, so that their texts are written down too.
put("viewer/src/app.rs", [("mod minimap;\n", "pub(crate) mod minimap;\n")])
put("viewer/src/app/picker.rs", [("        viewer_combat::TextScale::default(),\n        false,\n        options.presentation_time,\n", "        viewer_combat::TextScale::default(),\n        std::env::var_os(\"MW_OUT\").is_some(),\n        options.presentation_time,\n")])
put("viewer/src/app/find_view.rs", [(".draw(&document.combat, &state, extent, false, options.presentation_time, true, None, &mut drawn, &mut window_refused)", ".draw(&document.combat, &state, extent, std::env::var_os(\"MW_OUT\").is_some(), options.presentation_time, true, None, &mut drawn, &mut window_refused)")])
minimap = crates / "viewer/src/app/minimap.rs"
text = minimap.read_text(encoding="utf-8")
if "pub(crate) fn dump(" not in text:
    minimap.write_text(text + (here / "minimap.rs").read_text(encoding="utf-8"), encoding="utf-8", newline="\n")
put("viewer/src/lib.rs", [
    ("mod ui_scale;\npub use viewer_layer_core", "mod ui_scale;\nmod tell;\nmod windows_dump;\npub use viewer_layer_core"),
    ("        document.demilitarized_override = options.demilitarized.clone();\n", "        document.demilitarized_override = options.demilitarized.clone();\n        if std::env::var_os(\"MW_OUT\").is_some() { return windows_dump::run(&mut document, &options, options.ui_scale.unwrap_or(1.0)) }\n"),
])
if "--only-write" not in sys.argv:
    out.mkdir(parents=True, exist_ok=True)
    subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "viewer-app", "--out", str(out)], cwd=tree, check=True)
