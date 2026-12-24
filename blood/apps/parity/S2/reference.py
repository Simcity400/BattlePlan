"""Lays the Rust side of S2's comparison into a checkout of blood-reference: python reference.py CHECKOUT"""
import pathlib
import shutil
import sys

here, checkout = pathlib.Path(__file__).parent, pathlib.Path(sys.argv[1])
NEEDED = ["content-reader-division-names", "content-reader-gfx", "content-reader-script", "content-reader-states", "dashboard-core"]


def changed(path, change):
    held = (checkout / path).read_text(encoding="utf8")
    made = change(held)
    if made != held:
        (checkout / path).write_text(made, encoding="utf8", newline="\n")


def manifest(text):
    head, rest = text.split("[dependencies]\n", 1)
    listed, tail = rest.split("\n\n", 1)
    lines = listed.split("\n")
    lines += [f"{name}.workspace = true" for name in NEEDED if f"{name}.workspace = true" not in lines]
    return f"{head}[dependencies]\n" + "\n".join(sorted(lines)) + "\n\n" + tail


def lock(text):
    at = text.index('name = "reference"\n')
    start = text.index("dependencies = [\n", at) + len("dependencies = [\n")
    end = text.index("]", start)
    lines = set(text[start:end].splitlines()) | {f' "{name}",' for name in NEEDED}
    return text[:start] + "\n".join(sorted(lines)) + "\n" + text[end:]


def main(text):
    if "mod gametexts;" in text:
        return text
    text = text.replace("mod digests;\n", "mod digests;\nmod gametexts;\n", 1)
    return text.replace('        Some("content") =>', '''        Some("gametexts") => {
            install();
            gametexts::write(&out, &gametexts::Wanted {
                recording: file(1)?,
                hours: Path::new(asked.needed("hours")?),
                game: folder("game")?,
                user: folder("user")?,
                cache: folder("cache")?,
                stack: asked.named("stack").map(PathBuf::from),
                language: asked.named("language").map(str::to_owned),
                groups: asked.named("groups").unwrap_or("lmdnocvy").to_owned(),
                only: asked.named("only").map(|only| only.split(',').map(str::to_owned).collect()),
                threads,
            })
        }
        Some("content") =>''', 1)


shutil.copy(here / "oracle.rs", checkout / "crates/reference/src/gametexts.rs")
changed("crates/reference/Cargo.toml", manifest)
changed("Cargo.lock", lock)
changed("crates/reference/src/main.rs", main)
