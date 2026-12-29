#!/usr/bin/env bash
# build.sh CHECKOUT OUT: the Rust recorder of 19f46a0997 with `dev panel` (pictures.rs) and `dev content GAME USER CACHE ROUNDS` (content.rs) and nothing else changed, built on Boat into OUT.
set -eu
here=$(cd "$(dirname "$0")" && pwd); checkout=$(cd "$1" && pwd); out=$(mkdir -p "$2" && cd "$2" && pwd)
cd "$checkout"
trap 'rm -f crates/recorder-app/src/pictures.rs; git checkout -q crates/recorder-app crates/recorder' EXIT
cp "$here/pictures.rs" crates/recorder-app/src/pictures.rs
cat "$here/content.rs" >> crates/recorder/src/recording.rs
python - <<'PY'
import pathlib
main, dev = pathlib.Path("crates/recorder-app/src/main.rs"), pathlib.Path("crates/recorder-app/src/dev.rs")
main.write_text(main.read_text(encoding="utf-8").replace("mod panel;\n", "mod panel;\n#[allow(warnings)]\nmod pictures;\n", 1), encoding="utf-8", newline="\n")
dev.write_text(dev.read_text(encoding="utf-8").replace("    attach_console();\n", '    attach_console();\n    if args.first().is_some_and(|first| first == "panel") {\n        return crate::pictures::command(&args[1..]).map_err(|why| eprintln!("{why}")).is_err().into();\n    }\n    if args.first().is_some_and(|first| first == "content") {\n        return recorder::recording::check_content(&args[1..]).map_err(|why| eprintln!("{why}")).is_err().into();\n    }\n', 1), encoding="utf-8", newline="\n")
PY
python tools/boat.py build --release -p recorder-app --bin battleplan-recorder --out "$out"
