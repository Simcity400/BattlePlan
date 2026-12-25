"""Builds the programs of the folder reference beside the Rust app's own crates on Boat.

    python blood/apps/parity/M4/reference.py TREE OUT

TREE: a worktree of the Rust app at the reference commit; it gets the folder as the example m4 of viewer-playback. OUT gets m4.exe; without OUT nothing is built.

Two things are changed in the app's crates. The released app takes some scripted triggers for empty, which always holds (fault 18): as agreed for S1
the reference reads them whole, and with M4_AS_SHIPPED set it asks as the app does. And the vision's layer tells how long it waited for its fold's
thread, so that `m4 clock` does not count the fold twice.

`m4 clock .. HOURS FEW` times the app's own functions. Its lines hold a name, the hours, the nanoseconds of the first asking and of the quickest of
three more, both summed over the hours, and a sum of the answers. The layers of the vision and of the engagements run in the app's own host, without a
picture: from hour to hour, and in far jumps. What the host's worker puts together after a jump is counted, and so is the vision's fold.
"""
from pathlib import Path
import shutil
import subprocess
import sys

tree, out = Path(sys.argv[1]), sys.argv[2:]
examples = tree / "crates/viewer-playback/examples"
shutil.rmtree(examples, ignore_errors=True)
shutil.copytree(Path(__file__).with_name("reference"), examples / "m4")
manifest = tree / "crates/viewer-playback/Cargo.toml"
text = manifest.read_text(encoding="utf-8")
text = text.split("\n[dev-dependencies]")[0].rstrip("\n") + "\n"
names = "catalogue catalogue-native recorder-forms content-reader-key-names replay-combat content-reader-unit-path dashboard-tables replay replay-derive viewer-runtime viewer-unit-reads viewer-unit-history"
manifest.write_text(text + "\n[dev-dependencies]\n" + "".join(f'{name} = {{ path = "../{name}" }}\n' for name in names.split()), encoding="utf-8", newline="\n")
triggers = tree / "crates/content-reader-key-names/src/scripted_triggers.rs"
text = triggers.read_text(encoding="utf-8")
if "M4_AS_SHIPPED" not in text:
    place = "        let folded = c_string(text).to_ascii_lowercase();\n        {\n            let cache = self.lookup_cache"
    assert text.count(place) == 1
    whole = '''        let folded = c_string(text).to_ascii_lowercase();
        if std::env::var_os("M4_AS_SHIPPED").is_none() {
            static WHOLE: OnceLock<Result<HashMap<Vec<u8>, Arc<Template>>, String>> = OnceLock::new();
            let whole = WHOLE.get_or_init(|| {
                let read = read(layers, self.defines).map_err(|why| why.to_string())?;
                Ok(read.templates.into_iter().map(|(name, template)| (name, Arc::new(template))).collect())
            });
            return whole.as_ref().map(|held| held.get(&folded).cloned()).map_err(|why| io::Error::other(why.clone()));
        }
        {
            let cache = self.lookup_cache'''
    triggers.write_text(text.replace(place, whole), encoding="utf-8", newline="\n")
layer = tree / "crates/viewer-layer-core/src/vision"
text = (layer / "worker.rs").read_text(encoding="utf-8")
if "WAITED" not in text:
    place = "let made = if wait && !caught_up { receive.recv().ok() } else { receive.try_recv().ok() };"
    assert text.count(place) == 1
    text = text.replace(place, """let made = if wait && !caught_up {
                    let begun = std::time::Instant::now();
                    let made = receive.recv().ok();
                    super::WAITED.fetch_add(begun.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
                    made
                } else {
                    receive.try_recv().ok()
                };""")
    (layer / "worker.rs").write_text(text, encoding="utf-8", newline="\n")
    own = layer.with_suffix(".rs")
    told = "\npub static WAITED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);\n\npub fn waited() -> u64 {\n    WAITED.load(std::sync::atomic::Ordering::Relaxed)\n}\n"
    own.write_text(own.read_text(encoding="utf-8") + told, encoding="utf-8", newline="\n")
if out:
    sys.exit(subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "viewer-playback", "--example", "m4", "--out", out[0]], cwd=tree).returncode)
