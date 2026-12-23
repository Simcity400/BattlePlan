use crate::conditions::{Conditions, block, definitions, field, word, words};
use content_reader_layers::ResolvedLayers;
use content_reader_parser::parser::Item;
use naval_loadout::content::Content;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;

const CHAIN: usize = 64;

#[derive(Default)]
pub(crate) struct Research {
    pub folder: String,
    pub after: BTreeSet<String>,
    pub unlocks: Vec<String>,
    pub project: bool,
    pub year: Option<i32>,
    open: bool,
    granted: bool,
}

pub(crate) struct Tree {
    pub technologies: BTreeMap<String, Research>,
    sources: BTreeMap<String, Vec<String>>,
}

fn key(item: &Item) -> Option<String> {
    item.keyword().map(|key| String::from_utf8_lossy(&key.folded()).into_owned())
}

fn needs(items: &[Item], into: &mut BTreeSet<String>) {
    for item in items.iter().filter(|item| !item.keyword_is("not")) {
        if item.keyword_is("has_tech") {
            into.extend(word(item).map(|key| key.to_ascii_lowercase()));
        } else if item.keyword_is("is_special_project_completed") {
            into.extend(word(item).map(|key| key.trim_start_matches("sp:").to_ascii_lowercase()));
        } else {
            needs(block(item), into);
        }
    }
}

fn unlocked(conditions: &Conditions, items: &[Item], into: &mut Vec<String>) {
    for item in items {
        if item.keyword_is("enable_equipments") || item.keyword_is("enable_equipment_modules") {
            let limit = field(block(item), "limit").map(block).unwrap_or_default();
            if conditions.holds(limit, None) != Some(false) {
                into.extend(words(block(item)).map(|word| word.to_ascii_lowercase()));
            }
        } else {
            unlocked(conditions, block(item), into);
        }
    }
}

impl Tree {
    pub fn shared(layers: &ResolvedLayers, content: &Content) -> io::Result<Arc<Self>> {
        layers.retained_product("naval lab research", 1, b"", |layers| Self::read(layers, content, &*Conditions::shared(layers)?))
    }

    fn read(layers: &ResolvedLayers, content: &Content, conditions: &Conditions) -> io::Result<Self> {
        let closed: BTreeSet<String> = definitions(layers, "common/technology_tags/")?
            .iter()
            .filter(|root| root.keyword_is("technology_folders"))
            .flat_map(block)
            .filter(|folder| {
                let available = field(block(folder), "available").map(block).unwrap_or_default();
                conditions.holds(available, None) == Some(false)
            })
            .filter_map(key)
            .collect();
        let mut technologies: BTreeMap<String, Research> = BTreeMap::new();
        let mut leads: Vec<(String, String)> = Vec::new();
        let roots = definitions(layers, "common/technologies/")?;
        for item in roots.iter().filter(|root| root.keyword_is("technologies")).flat_map(block) {
            let Some(token) = key(item).filter(|token| !technologies.contains_key(token)) else { continue };
            let mut research = Research { open: true, year: content.years.get(&token).copied(), ..Research::default() };
            let mut folders: Vec<String> = Vec::new();
            for held in block(item) {
                if held.keyword_is("folder") {
                    folders.extend(field(block(held), "name").and_then(word));
                } else if held.keyword_is("path") {
                    leads.extend(field(block(held), "leads_to_tech").and_then(word).map(|to| (token.clone(), to.to_ascii_lowercase())));
                } else if held.keyword_is("sub_technologies") {
                    leads.extend(words(block(held)).map(|to| (token.clone(), to.to_ascii_lowercase())));
                } else if held.keyword_is("dependencies") {
                    research.after.extend(block(held).iter().filter_map(key));
                } else if held.keyword_is("allow") {
                    research.granted = conditions.holds(block(held), None) == Some(false);
                } else if held.keyword_is("allow_branch") {
                    research.open &= conditions.holds(block(held), None) != Some(false);
                }
            }
            let shown = folders.iter().find(|folder| !closed.contains(&folder.to_ascii_lowercase()));
            research.open &= folders.is_empty() || shown.is_some();
            research.folder = shown.or(folders.first()).cloned().unwrap_or_default();
            unlocked(conditions, block(item), &mut research.unlocks);
            technologies.insert(token, research);
        }
        for item in &definitions(layers, "common/special_projects/projects/")? {
            let Some(token) = key(item).filter(|token| !technologies.contains_key(token)) else { continue };
            let mut project = Research { open: true, project: true, ..Research::default() };
            for held in block(item).iter().filter(|held| ["allowed", "available", "visible"].iter().any(|name| held.keyword_is(name))) {
                project.open &= conditions.holds(block(held), None) != Some(false);
                needs(block(held), &mut project.after);
            }
            let parents = field(block(item), "special_project_parent").map(block).unwrap_or_default();
            project.after.extend(words(parents).map(|parent| parent.to_ascii_lowercase()));
            unlocked(conditions, block(item), &mut project.unlocks);
            technologies.insert(token, project);
        }
        let mut parents: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (from, to) in leads {
            let folder = technologies[&from].folder.clone();
            if let Some(research) = technologies.get_mut(&to) {
                if research.folder.is_empty() {
                    research.folder = folder;
                }
                research.after.insert(from.clone());
                parents.entry(to).or_default().push(from);
            }
        }
        for _ in 0..technologies.len() {
            let shut: Vec<String> = parents
                .iter()
                .filter(|(key, from)| technologies[*key].open && from.iter().all(|from| !technologies[from].open))
                .map(|(key, _)| key.clone())
                .collect();
            if shut.is_empty() {
                break;
            }
            for key in shut {
                if let Some(research) = technologies.get_mut(&key) {
                    research.open = false;
                }
            }
        }
        let mut sources: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (key, research) in &technologies {
            for unlocked in &research.unlocks {
                sources.entry(unlocked.clone()).or_default().push(key.clone());
            }
        }
        let mut tree = Self { technologies, sources };
        let years: Vec<(String, Option<i32>)> = tree
            .technologies
            .iter()
            .filter(|(_, research)| research.project)
            .map(|(key, _)| (key.clone(), tree.earliest(key, CHAIN)))
            .collect();
        for (key, year) in years {
            if let Some(research) = tree.technologies.get_mut(&key) {
                research.year = year;
            }
        }
        Ok(tree)
    }

    fn earliest(&self, key: &str, depth: usize) -> Option<i32> {
        let research = self.technologies.get(key).filter(|research| research.open)?;
        if !research.project {
            return research.year;
        }
        let depth = depth.checked_sub(1)?;
        research.after.iter().filter_map(|key| self.earliest(key, depth)).max()
    }

    pub fn open(&self, unlocked: &str) -> bool {
        self.sources.get(unlocked).is_some_and(|sources| sources.iter().any(|source| self.technologies[source].open))
    }

    pub fn reached(&self, gear: &str, held: &BTreeSet<String>) -> bool {
        self.sources.get(gear).into_iter().flatten().any(|source| {
            let research = &self.technologies[source];
            research.open && (!research.granted || held.contains(source))
        })
    }

    pub fn unlocked(&self, gear: &str) -> bool {
        self.sources.contains_key(gear)
    }

    pub(crate) fn researchable(&self, technology: &str) -> bool {
        self.technologies.get(technology).is_some_and(|research| research.open)
    }

    pub fn source(&self, unlocked: &str) -> (Option<String>, Option<i32>) {
        let source = self
            .sources
            .get(unlocked)
            .into_iter()
            .flatten()
            .filter(|key| self.technologies[*key].open)
            .min_by_key(|key| {
                let held = &self.technologies[*key];
                (held.project, held.granted, held.year.unwrap_or(i32::MAX), key.as_str())
            });
        (source.cloned(), source.and_then(|key| self.technologies[key].year))
    }
}
