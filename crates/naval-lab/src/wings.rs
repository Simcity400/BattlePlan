use crate::conditions::{Conditions, block, field, word};
use content_reader_layers::ResolvedLayers;
use content_reader_layers::script_files::ScriptPath;
use content_reader_parser::fields::invalid;
use content_reader_parser::fixed5::decimal_i32;
use content_reader_parser::parser::{self, Item};
use naval_loadout::history::{self, Date};
use std::io;

pub(crate) struct Flight {
    pub base: String,
    pub equipment: String,
    pub owner: String,
    pub design: Option<String>,
    pub planes: i32,
}

#[derive(Default)]
struct Found {
    file: Option<String>,
    unclear: bool,
}

fn dated(item: &Item) -> Option<Date> {
    let text = item.key_str().ok()?;
    let mut parts = text.split('.');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

fn document(layers: &ResolvedLayers, path: &ScriptPath) -> io::Result<Vec<Item>> {
    let (document, _) = parser::parse_unclosed(&path.read(layers)?).map_err(|error| invalid(format!("{path}: {error}")))?;
    Ok(document.items)
}

fn mentions(items: &[Item]) -> bool {
    items.iter().any(|item| item.keyword_is("set_air_oob") || mentions(block(item)))
}

fn follow(conditions: &Conditions, tag: &str, items: &[Item], found: &mut Found) {
    let mut passed = false;
    for item in items {
        if item.keyword_is("set_air_oob") {
            found.file = word(item);
            continue;
        }
        let (first, later, last) = (item.keyword_is("if"), item.keyword_is("else_if"), item.keyword_is("else"));
        if !(first || later || last) {
            continue;
        }
        if !first && passed {
            continue;
        }
        let limit = field(block(item), "limit").map(block).unwrap_or_default();
        match if last { Some(true) } else { conditions.holds(limit, Some(tag)) } {
            Some(true) => {
                passed = true;
                let inner: Vec<Item> = block(item).iter().filter(|held| !held.keyword_is("else") && !held.keyword_is("else_if")).cloned().collect();
                follow(conditions, tag, &inner, found);
            }
            Some(false) => {
                let inner: Vec<Item> = block(item).iter().filter(|held| held.keyword_is("else") || held.keyword_is("else_if")).cloned().collect();
                passed = false;
                follow(conditions, tag, &inner, found);
            }
            None => {
                passed = true;
                found.unclear |= mentions(block(item));
            }
        }
    }
}

pub(crate) fn read(layers: &ResolvedLayers, conditions: &Conditions, tag: &str, date: Date) -> io::Result<Result<Vec<Flight>, &'static str>> {
    let mut found = Found::default();
    let mut entries: Vec<(Option<Date>, Vec<Item>)> = Vec::new();
    for (_, path) in history::countries(layers)?.into_iter().filter(|(held, _)| held == tag) {
        let mut plain = Vec::new();
        for item in document(layers, &ScriptPath::from(path.as_str()))? {
            match dated(&item) {
                Some(held) if held <= date => entries.push((Some(held), block(&item).to_vec())),
                Some(_) => {}
                None => plain.push(item),
            }
        }
        entries.push((None, plain));
    }
    entries.sort_by_key(|(date, _)| *date);
    for (_, items) in &entries {
        follow(conditions, tag, items, &mut found);
    }
    if found.unclear {
        return Ok(Err("which air order of battle it starts with depends on more than its files say"));
    }
    let Some(file) = found.file else { return Ok(Err("its files name no air order of battle")) };
    let path = ScriptPath::from(format!("history/units/{file}.txt").as_str());
    if !layers.has_path(path.as_bytes())? {
        return Ok(Err("its air order of battle is not installed"));
    }
    let mut flights = Vec::new();
    for base in document(layers, &path)?.iter().filter(|item| item.keyword_is("air_wings")).flat_map(block) {
        let Some(name) = base.key.as_deref().map(|key| String::from_utf8_lossy(key).into_owned()) else { continue };
        for wing in block(base) {
            let (Some(equipment), fields) = (wing.key_str().ok(), block(wing)) else { continue };
            let planes = field(fields, "amount").and_then(|item| item.value.scalar()).map_or(0, decimal_i32);
            if planes > 0 {
                flights.push(Flight {
                    base: name.clone(),
                    equipment: equipment.to_ascii_lowercase(),
                    owner: field(fields, "owner").and_then(word).unwrap_or_else(|| tag.to_owned()),
                    design: field(fields, "version_name").and_then(word),
                    planes,
                });
            }
        }
    }
    Ok(Ok(flights))
}
