use content_reader_key_names::key_name_products::KeyNamesExt as _;

use crate::{ResolvedLayers, defines, parser, sound::Notes, sound::registered};
use content_reader_script::native::{self, Shape};
use std::{collections::BTreeMap, io, path::Path};

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub name: String,
    pub path: String,
    pub volume: f32,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub track: usize,
    pub station: String,
    pub chance: Vec<parser::Item>,
    pub source: String,
}

#[derive(Clone, Debug, Default)]
pub struct Music {
    pub tracks: Vec<Track>,
    pub songs: Vec<Song>,
    pub notes: Notes,
    track_names: BTreeMap<Vec<u8>, usize>,
}

impl Music {
    pub fn read(layers: &ResolvedLayers) -> io::Result<Self> {
        let mut music = Self::default();
        let assets = layers.descriptor_paths("music", &[".asset"])?;
        for file in defines::load_order("music/", ".asset", &assets) {
            let bytes = file.read_uncovered(layers)?;
            let path = file.text();
            match parser::parse(&bytes) {
                Ok(document) => music.declare_tracks(&document, &path, file.folder_text()),
                Err(error) => music
                    .notes
                    .note(format!("{path}: unreadable music asset ({error})")),
            }
        }
        let names = layers.key_names(content_reader_defines::defines::read)?;
        let lists = layers.descriptor_paths("music", &[".txt"])?;
        for file in defines::load_order("music/", ".txt", &lists) {
            let bytes = file.read_uncovered(layers)?;
            music.read_songs(&bytes, &file.text(), &names);
        }
        Ok(music)
    }

    pub fn track(&self, name: &str) -> Option<usize> {
        self.track_names.get(name.as_bytes()).copied()
    }

    fn declare_tracks(
        &mut self,
        document: &parser::Document,
        path: &str,
        directory: Option<&str>,
    ) {
        for item in &document.items {
            if !item.keyword_is("music") {
                self.notes.note(format!(
                    "{path}: refused top-level {}",
                    String::from_utf8_lossy(item.key.as_deref().unwrap_or_default())
                ));
                continue;
            }
            let Some(fields) = item.value.items() else {
                self.notes.note(format!("{path}: refused scalar music"));
                continue;
            };
            for field in fields {
                let key = String::from_utf8_lossy(field.key.as_deref().unwrap_or_default());
                let known = ["name", "file", "volume"]
                    .iter()
                    .any(|name| field.keyword_is(name));
                if !known {
                    self.notes
                        .note(format!("{path}: music refused field {key}"));
                } else if field.value.scalar_str().is_none() {
                    self.notes
                        .note(format!("{path}: music refused non-scalar {key}"));
                }
            }
            let text = |key: &str| {
                fields
                    .iter()
                    .rev()
                    .find(|field| field.keyword_is(key))
                    .and_then(|field| field.value.scalar_str())
                    .map(str::to_owned)
            };
            let (Some(name), Some(file)) = (text("name"), text("file")) else {
                self.notes
                    .note(format!("{path}: refused music without a name or file"));
                continue;
            };
            if self.track_names.contains_key(registered(&name)) {
                self.notes
                    .note(format!("{path}: refused repeated music {name}"));
                continue;
            }
            let Some(directory) = directory else {
                self.notes.note(format!(
                    "{path}: refused music {name}: the file's folder name isn't UTF-8, so its track path can't be named"
                ));
                continue;
            };
            let volume = match text("volume") {
                None => 1.0,
                Some(value) => {
                    match crate::crt::scan_f32(value.as_bytes()).filter(|value| value.is_finite()) {
                        Some(volume) => volume,
                        None => {
                            self.notes.note(format!(
                                "{path}: music {name} refused non-numeric volume {value}"
                            ));
                            1.0
                        }
                    }
                }
            };
            let file = file.replace('\\', "/");
            self.track_names
                .insert(registered(&name).to_vec(), self.tracks.len());
            self.tracks.push(Track {
                name,
                path: if directory.is_empty() {
                    file
                } else {
                    format!("{directory}/{file}")
                },
                volume,
                source: path.to_owned(),
            });
        }
    }

    fn read_songs(
        &mut self,
        bytes: &[u8],
        path: &str,
        names: &content_reader_script::key_names::KeyNames,
    ) {
        #[derive(Clone, Copy)]
        enum Node {
            File,
            Music,
            Chance,
            Unknown,
        }
        let read = native::read(
            bytes,
            native::Mode::KeepMark,
            native::Top::File(Node::File),
            Some(names),
            &mut |node, field| match node {
                Node::File => match field.keyword().as_deref() {
                    Some(b"music_station") => Shape::One,
                    Some(b"music") => Shape::Object(Node::Music),
                    _ => Shape::Skip,
                },
                Node::Music => match field.keyword().as_deref() {
                    Some(b"song") => Shape::One,
                    Some(b"chance") => Shape::Object(Node::Chance),
                    _ => Shape::ObjectIfOpen(Node::Unknown),
                },
                Node::Chance => native::mean_time_to_happen(field),
                Node::Unknown => Shape::Skip,
            },
        );
        if let Some(cause) = &read.unsettled {
            self.notes.note(format!(
                "{path}: songs after an unsettled read are unknown ({cause})"
            ));
        }
        for misread in &read.misreads {
            self.notes.note(format!("{path}: {misread}"));
        }
        let mut station: Option<String> = None;
        for item in read.items {
            if item.keyword_is("music_station") {
                station = item.value.scalar_str().map(str::to_owned);
                continue;
            }
            if !item.keyword_is("music") {
                self.notes.note(format!(
                    "{path}: refused top-level {}",
                    String::from_utf8_lossy(item.key.as_deref().unwrap_or_default())
                ));
                continue;
            }
            let fields = item.value.items().unwrap_or_default();
            for field in fields {
                if !field.keyword_is("song") && !field.keyword_is("chance") {
                    self.notes.note(format!(
                        "{path}: refused song-list field {}",
                        String::from_utf8_lossy(field.key.as_deref().unwrap_or_default())
                    ));
                }
            }
            let Some(song) = fields
                .iter()
                .rev()
                .find(|field| field.keyword_is("song"))
                .and_then(|field| field.value.scalar_str())
                .map(str::to_owned)
            else {
                self.notes
                    .note(format!("{path}: refused music without a song"));
                continue;
            };
            let Some(track) = self.track(&song) else {
                self.notes
                    .note(format!("{path}: song {song} names no music track"));
                continue;
            };
            let Some(station) = station.clone() else {
                self.notes
                    .note(format!("{path}: song {song} precedes any music_station"));
                continue;
            };
            let chance = fields
                .iter()
                .rev()
                .find(|field| field.keyword_is("chance"))
                .and_then(|field| field.value.items())
                .map(<[_]>::to_vec)
                .unwrap_or_default();
            self.songs.push(Song {
                track,
                station,
                chance,
                source: path.to_owned(),
            });
        }
    }
}


pub fn enabled_stations_with(
    user: &Path,
    read: impl FnOnce(&Path) -> io::Result<Vec<u8>>,
) -> io::Result<Option<Vec<String>>> {
    let bytes = match read(&user.join("playlists").join("settings.txt")) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(Some(parse_enabled(&bytes)?))
}

fn parse_enabled(bytes: &[u8]) -> io::Result<Vec<String>> {
    let document = parser::parse(bytes)?;
    Ok(document
        .items
        .iter()
        .filter(|item| item.keyword_is("enabled"))
        .flat_map(|item| item.value.items().unwrap_or_default())
        .filter(|item| item.key.is_none())
        .filter_map(|item| item.value.scalar_str())
        .map(str::to_owned)
        .collect())
}
