
use content_reader_layers::{ResolvedLayers, script_files};
use content_reader_parser::parser;
use std::{collections::BTreeMap, io};

fn invalid(message: impl Into<String>) -> io::Error {
    content_reader_parser::fields::invalid(message)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CountryTag {
    pub file: String,
    pub dynamic: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagIndex {
    pub files: BTreeMap<String, String>,
    pub skipped: Vec<String>,
}

impl TagIndex {
    pub fn warning(&self) -> Option<String> {
        if self.skipped.is_empty() {
            return None;
        }
        Some(format!(
            "{} common/country_tags keys are not three bytes, so the game declares no tag for them: {}",
            self.skipped.len(),
            self.skipped.join("; "),
        ))
    }
}

pub fn country_tag_index(layers: &ResolvedLayers) -> io::Result<TagIndex> {
    let mut index = TagIndex::default();
    for path in script_files::paths(layers, "common/country_tags/", Some(".txt"))? {
        add_tag_index(&path.text(), &path.read(layers)?, &mut index)?;
    }
    Ok(index)
}

pub fn read_definitions(layers: &ResolvedLayers) -> io::Result<BTreeMap<String, CountryTag>> {
    let mut tags = BTreeMap::new();
    let mut dynamic = false;
    for path in script_files::paths(layers, "common/country_tags/", Some(".txt"))? {
        add_definitions(&path.text(), &path.read(layers)?, &mut tags, &mut dynamic)?;
    }
    Ok(tags)
}

fn add_tag_index(path: &str, bytes: &[u8], index: &mut TagIndex) -> io::Result<()> {
    let document = parser::parse(bytes).map_err(|error| invalid(format!("{path}: {error}")))?;
    for item in &document.items {
        let Some(key) = item.key.as_deref() else {
            continue;
        };
        if item.keyword_is("dynamic_tags") {
            continue;
        }
        if key.len() != 3 {
            index
                .skipped
                .push(format!("{path}: {}", String::from_utf8_lossy(key)));
            continue;
        }
        let file = item.value.scalar_str().ok_or_else(|| {
            invalid(format!(
                "{path}: country tag {} names its file with an unsupported block",
                String::from_utf8_lossy(key)
            ))
        })?;
        index
            .files
            .entry(String::from_utf8_lossy(key).into_owned())
            .or_insert_with(|| format!("common/{}", file.trim_matches('"')));
    }
    Ok(())
}

fn add_definitions(
    path: &str,
    bytes: &[u8],
    tags: &mut BTreeMap<String, CountryTag>,
    dynamic: &mut bool,
) -> io::Result<()> {
    let document = parser::parse(bytes).map_err(|error| invalid(format!("{path}: {error}")))?;
    for item in &document.items {
        if item.keyword_is("dynamic_tags") {
            for definition in tags.values_mut() {
                definition.dynamic = false;
            }
            *dynamic = true;
            continue;
        }
        let tag = item
            .key_str()
            .map_err(|error| invalid(format!("{path}: country tag: {error}")))?;
        if tag.is_empty() {
            return Err(invalid(format!("{path}: empty country tag")));
        }
        let file = item.value.read_str().map_err(|error| {
            invalid(format!(
                "{path}: country tag {tag:?} has an unsupported country file: {error}"
            ))
        })?;
        tags.entry(tag.to_owned()).or_insert_with(|| CountryTag {
            file: format!("common/{file}"),
            dynamic: *dynamic,
        });
    }
    Ok(())
}
