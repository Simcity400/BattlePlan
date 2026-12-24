"""Opens to the reference program what the app keeps to itself, in the checkout it runs in. Nothing else changes."""
import pathlib
import re

CRATES = pathlib.Path("crates")


def edit(name, *pairs):
    path = CRATES / name
    text = path.read_text(encoding="utf-8")
    for old, new in pairs:
        assert text.count(old) == 1, (name, old, text.count(old))
        text = text.replace(old, new)
    path.write_text(text, encoding="utf-8", newline="\n")


edit("app-ui/src/welcome.rs", ("pub(crate) fn show(", "pub fn show("))
edit("app-ui/src/components/mod.rs", ("pub(crate) fn bare_empty_state(", "pub fn bare_empty_state("), ("pub(crate) enum EmptyPress", "pub enum EmptyPress"))
edit("app-ui/src/chrome.rs", ("pub(crate) fn search_field(", "pub fn search_field("))
edit("app-ui/src/arrange.rs", ("\nfn corner_mark(", "\npub fn corner_mark("), ("\nfn lifted(", "\npub fn lifted("))
edit("app-ui/src/overlay.rs", ("    fn paint(&self, ui: &egui::Ui, kit: &Kit, timeline", "    pub fn paint(&self, ui: &egui::Ui, kit: &Kit, timeline"))
edit("app-ui/src/update_entry.rs", ("\nfn release_popover(", "\npub fn release_popover("))
main = (CRATES / "recorder-app/src/main.rs").read_text(encoding="utf-8")
modules = re.findall(r"^mod (\w+);$", main, re.M)
(CRATES / "recorder-app/src/lib.rs").write_text("#![allow(dead_code, private_interfaces, unused)]\n" + "".join(f"pub mod {name};\n" for name in modules), encoding="utf-8", newline="\n")
edit("recorder-app/Cargo.toml", ("[[bin]]\n", "[lib]\nname = \"recorder_app\"\npath = \"src/lib.rs\"\n\n[[bin]]\n"))
