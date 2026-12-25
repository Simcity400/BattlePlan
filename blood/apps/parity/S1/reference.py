"""Lays the Rust side of S1's comparison into a checkout of blood-reference: python reference.py CHECKOUT"""
import pathlib
import shutil
import sys

here, checkout = pathlib.Path(__file__).parent, pathlib.Path(sys.argv[1])
source = checkout / "crates/reference/src"
shutil.copy(here / "oracle.rs", source / "triggers.rs")
main = (source / "main.rs").read_text(encoding="utf8")
if "mod triggers;" not in main:
    main = main.replace("mod texts;\n", "mod texts;\nmod triggers;\n", 1)
    main = main.replace('        Some("content") =>', '''        Some("triggers") => {
            install();
            triggers::write(&out, &triggers::Wanted {
                recording: file(1)?,
                hours: Path::new(asked.needed("hours")?),
                game: folder("game")?,
                user: folder("user")?,
                cache: folder("cache")?,
                stack: asked.named("stack").map(PathBuf::from),
                only: asked.named("only").map(|only| only.split(',').map(str::to_owned).collect()),
                linked: asked.named("linked").is_some(),
                speed: asked.named("speed").is_some(),
                threads,
            })
        }
        Some("content") =>''', 1)
    (source / "main.rs").write_text(main, encoding="utf8", newline="\n")
toml = checkout / "crates/reference/Cargo.toml"
text = toml.read_text(encoding="utf8")
if "content-reader-script." not in text:
    toml.write_text(text.replace("content-reader-regions.workspace = true\n", "content-reader-regions.workspace = true\ncontent-reader-script.workspace = true\n", 1), encoding="utf8", newline="\n")
lock = checkout / "Cargo.lock"
text = lock.read_text(encoding="utf8")
at = text.index('name = "reference"\n')
end = text.index("\n]", at)
if ' "content-reader-script",' not in text[at:end]:
    part = text[at:end].replace(' "content-reader-regions",\n', ' "content-reader-regions",\n "content-reader-script",\n', 1)
    lock.write_text(text[:at] + part + text[end:], encoding="utf8", newline="\n")
triggers = checkout / "crates/content-reader-key-names/src/scripted_triggers.rs"
text = triggers.read_text(encoding="utf8")
if "S1_AS_SHIPPED" not in text:
    text = text.replace('''        let folded = c_string(text).to_ascii_lowercase();
        {
            let cache = self.lookup_cache''', '''        let folded = c_string(text).to_ascii_lowercase();
        if std::env::var_os("S1_AS_SHIPPED").is_none() {
            static WHOLE: OnceLock<Result<HashMap<Vec<u8>, Arc<Template>>, String>> = OnceLock::new();
            let whole = WHOLE.get_or_init(|| {
                let read = read(layers, self.defines).map_err(|why| why.to_string())?;
                Ok(read.templates.into_iter().map(|(name, template)| (name, Arc::new(template))).collect())
            });
            return whole.as_ref().map(|held| held.get(&folded).cloned()).map_err(|why| io::Error::other(why.clone()));
        }
        {
            let cache = self.lookup_cache''', 1)
    assert "S1_AS_SHIPPED" in text
    triggers.write_text(text, encoding="utf8", newline="\n")
