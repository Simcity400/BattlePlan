//! What `navy` is asked, the game it opens, and the setups it reads.

use app_details::io::Reader;
use app_runtime::shell::simulator::{self, Bench, Folders};
use app_state::session::{Recording, default_branch};
use naval_setup::setup::Setup;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub struct Asked {
    pub words: Vec<String>,
    named: BTreeMap<String, String>,
}

impl Asked {
    pub fn read(from: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let (mut words, mut named, mut from) = (Vec::new(), BTreeMap::new(), from.into_iter());
        while let Some(word) = from.next() {
            match word.strip_prefix("--") {
                None => words.push(word),
                Some(name) => {
                    let value = from.next().ok_or_else(|| format!("{word} needs a value"))?;
                    named.insert(name.to_owned(), value);
                }
            }
        }
        Ok(Self { words, named })
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.named.get(name).map(String::as_str)
    }

    pub fn needs(&self, name: &str) -> Result<&str, String> {
        self.get(name).ok_or_else(|| format!("--{name} is missing"))
    }

    pub fn number<T: std::str::FromStr>(&self, name: &str, usual: T) -> Result<T, String> {
        self.get(name).map_or(Ok(usual), |held| held.parse().map_err(|_| format!("--{name} takes a number, not {held}")))
    }

    /// `3`, `1,5,9` or `0..100` (without the last).
    pub fn seeds(&self) -> Result<Vec<u32>, String> {
        let held = self.get("seeds").unwrap_or("0");
        let refused = |_| format!("--seeds takes 3, 1,5,9 or 0..100, not {held}");
        if let Some((from, to)) = held.split_once("..") {
            return Ok((from.parse().map_err(refused)?..to.parse().map_err(refused)?).collect());
        }
        held.split(',').map(|seed| seed.parse().map_err(refused)).collect()
    }

    pub fn write(&self, text: &str) -> Result<(), String> {
        let path = self.needs("out")?;
        std::fs::write(path, text).map_err(|error| format!("{path}: {error}"))
    }
}

/// The game with its catalogue, as the four commands open it, and the recording if one is named.
pub struct Opened {
    pub bench: Bench,
    pub recording: Option<(Recording, Reader)>,
}

/// `--game DIR --user DIR --cache DIR [--recording FILE]`. The made-up game needs its recording: only that holds the tables of its executable.
pub fn open(asked: &Asked) -> Result<Opened, String> {
    let folders = Folders { game: asked.needs("game")?.into(), user: asked.needs("user")?.into(), cache: asked.needs("cache")?.into() };
    std::fs::create_dir_all(&folders.cache).map_err(|error| format!("{}: {error}", folders.cache.display()))?;
    content_reader_layers::set_install_dirs(folders.game.clone(), folders.user.clone());
    content_reader_layers::set_hash_cache_dir(folders.cache.clone());
    let recording = asked.get("recording").map(|path| app_details::io::open(Path::new(path), &Default::default())).transpose()?;
    let bench = simulator::open(&folders, recording.as_ref().map(|(_, reader)| reader))?;
    Ok(Opened { bench, recording })
}

impl Opened {
    pub fn recorded<T>(&self, read: impl FnOnce(&naval_record::Source<'_>) -> T) -> Result<T, String> {
        let (recording, reader) = self.recording.as_ref().ok_or("--recording is missing")?;
        let main = default_branch(&recording.branches).ok_or("the recording holds no history")?;
        simulator::from_recording(Some(reader), main.id, read)
    }
}

/// One setup a line, `{"name":..,"setup":..}`; `--only A,B` takes those names, `--part 2/8` every eighth line from the third.
pub fn setups(asked: &Asked) -> Result<Vec<(String, Setup)>, String> {
    let path = PathBuf::from(asked.needs("setups")?);
    let text = std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let part = asked.get("part").map(|held| held.split_once('/').and_then(|(at, of)| Some((at.parse::<usize>().ok()?, of.parse::<usize>().ok().filter(|of| *of > 0)?))).ok_or_else(|| format!("--part takes 2/8, not {held}")));
    let (at, of) = part.transpose()?.unwrap_or((0, 1));
    let only: Option<Vec<&str>> = asked.get("only").map(|held| held.split(',').collect());
    let mut out = Vec::new();
    for (line, held) in text.lines().enumerate().filter(|(line, held)| line % of == at && !held.is_empty()) {
        let refused = |error: serde_json::Error| format!("{} line {}: {error}", path.display(), line + 1);
        let mut held: serde_json::Value = serde_json::from_str(held).map_err(refused)?;
        let name = held["name"].as_str().unwrap_or_default().to_owned();
        if only.as_ref().is_none_or(|only| only.contains(&name.as_str())) {
            out.push((name, serde_json::from_value(held["setup"].take()).map_err(refused)?));
        }
    }
    if out.is_empty() { Err(format!("{} holds none of the setups that are asked for", path.display())) } else { Ok(out) }
}

/// A setup as one line of such a file, its fields in the order of the struct.
pub fn line(name: &str, setup: &Setup) -> String {
    let text = |held: Result<String, serde_json::Error>| held.expect("a setup is always written");
    format!("{{\"name\":{},\"setup\":{}}}\n", text(serde_json::to_string(name)), text(serde_json::to_string(setup)))
}
