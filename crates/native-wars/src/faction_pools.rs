use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::definitions::{Definitions, NOT_OPENED};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::resources::{ResourceDefs, ResolvedResource};
use dataset::rows::{Population, count, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, PAINT, Shape, Shown, State, TAG};
use replay_data::rows::TableId;
use widget_core::model::{Cell, Paint, RowKey};
use widget_core::{Bound, Fixed, Text, TextValue, Value};

use crate::factions::{FACTION, columns, key, link, text};

pub const POOL: ColumnSpec = ColumnSpec::new("pool", CellKind::Text, "Which pool the row belongs to: manpower (the manpower pool's total row and one row per contribution), resources (one row per pooled resource), research (the research pool's scientist base row and one row per sharing member) or doctrine (one row per shared doctrine)");
pub const MANPOWER: ColumnSpec = ColumnSpec::new("manpower", CellKind::Value, "Manpower in persons: on a member's row what it contributes to the pool, on the pool's total row the sum of every contribution, or why there is no pool (not unlocked, or whether it was unlocked not recorded)").label("Manpower contributed").unit("manpower");
pub const AMOUNT: ColumnSpec = ColumnSpec::new("amount", CellKind::Value, "The amount of the resource the faction pools, or the research pool's scientist base (or per-pool refusal on status rows); the recording holds hundred-thousandths").label("Pooled").decimals(5);

pub static FACTION_POOLS: Descriptor = Descriptor {
    name: "wars.faction-pools",
    version: 2,
    title: "Faction pooled strength",
    shape: Shape::Table,
    key: "faction#id/manpower for a faction's manpower pool, faction#id/manpower#n for its n-th contribution, faction#id/resource#n for the resource in its n-th slot, faction#id/research for a faction's research pool, faction#id/research#n for its n-th sharing member, faction#id/doctrine#n for its n-th shared doctrine; pool/manpower, pool/resources, pool/unlocks, pool/research and pool/doctrine carry per-pool refusals when their table is not complete",
    columns: &[FACTION, POOL, NAME, PAINT, ART, TAG, MANPOWER, AMOUNT],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "Each pool (manpower, resources, research, doctrine) is read independently: while a pool's own table is not complete, its pool/* status row carries the refusal while complete pools still show; a contributor, resource or doctrine the recording cannot name (or whose name holds an unexpanded scripted expression) is not recorded with why",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &FACTION_POOLS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::FactionManpower, columns: &["country", "value"], keyed: false },
        Input { table: TableId::FactionResources, columns: &["token", "raw"], keyed: false },
        Input { table: TableId::FactionUnlocks, columns: &["manpower", "research"], keyed: false },
        Input { table: TableId::ResourceDefinitions, columns: &["token"], keyed: true },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
        Input { table: TableId::FactionResearch, columns: &["scientist_base_raw", "countries"], keyed: false },
        Input { table: TableId::FactionDoctrine, columns: &["token"], keyed: false },
        Input { table: TableId::ReservedCountryNaming, columns: &["tag"], keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(FactionPools::new(facts), facts, DATASET.inputs),
};

const MANPOWER_AT: usize = 2;
const RESOURCES_AT: usize = 3;
const UNLOCKS_AT: usize = 4;
const DEFINITIONS_AT: usize = 5;
const TOKENS_AT: usize = 6;
const LINKS_AT: usize = 7;
const RESEARCH_AT: usize = 8;
const DOCTRINE_AT: usize = 9;
const RESERVED_AT: usize = 10;

const STATUS_MANPOWER_ID: u128 = (1u128 << 127) | 1;
const STATUS_RESOURCES_ID: u128 = (1u128 << 127) | 2;
const STATUS_RESEARCH_ID: u128 = (1u128 << 127) | 3;
const STATUS_UNLOCKS_ID: u128 = (1u128 << 127) | 4;
const STATUS_DOCTRINE_ID: u128 = (1u128 << 127) | 5;

pub const MANPOWER_POOL: &str = "manpower";
pub const RESOURCE_POOL: &str = "resources";
pub const RESEARCH_POOL: &str = "research";
pub const DOCTRINE_POOL: &str = "doctrine";
pub const MANPOWER_STATUS_KEY: &str = "pool/manpower";
pub const RESOURCES_STATUS_KEY: &str = "pool/resources";
pub const UNLOCKS_STATUS_KEY: &str = "pool/unlocks";
pub const RESEARCH_STATUS_KEY: &str = "pool/research";
pub const DOCTRINE_STATUS_KEY: &str = "pool/doctrine";
pub const LOCKED: &str = "This faction has not unlocked its manpower pool at this hour";
pub const RESEARCH_LOCKED: &str = "This faction has not unlocked its research sharing pool at this hour";
pub const NO_RESEARCH_ROW: &str = "Faction research sharing has no row at this hour";
const NO_RESERVED: &str = "Country zero has no unique reserved name";
const RESERVED_NOT_UTF8: &str = "The reserved country's tag is not UTF-8";
const NO_DEFINITION: &str = "This resource slot has no recorded definition at this hour";
const DISAGREES: &str = "This resource slot's token disagrees with its recorded definition";
const NO_DOCTRINE_SPELLING: &str = "The doctrine's token has no recorded spelling";
const UNSCALED: &str = "The recorded amount does not fit a number the chart can show";

pub(crate) fn reject_scripted(value: TextValue, what: &str) -> TextValue {
    let Some(s) = value.text().map(Text::as_str) else { return value };
    let Some(open) = s.find('[') else { return value };
    let end = s[open..].find(']').map_or(s.len(), |at| open + at + 1);
    TextValue::NotRecorded(reason(&format!(
        "{what} holds the scripted expression {:?}, which the game evaluates for the faction and viewer at the hour",
        &s[open..end]
    )))
}

pub fn total_key(faction: &str) -> String {
    format!("{faction}/{MANPOWER_POOL}")
}

pub fn research_key(faction: &str) -> String {
    format!("{faction}/{RESEARCH_POOL}")
}

pub fn manpower_total(locked: bool, contributions: &[i64]) -> Value {
    if locked {
        return Value::NotApplicable(reason(LOCKED));
    }
    Fixed::new(contributions.iter().copied().map(i128::from).sum::<i128>(), 0).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known)
}

fn amount(raw: i64) -> Cell {
    Cell::Value(Fixed::new(i128::from(raw), AMOUNT.decimals).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known))
}

fn missing_who(why: &str) -> [Cell; 4] {
    [Cell::Text(TextValue::NotRecorded(reason(why))), Cell::Empty, Cell::Empty, Cell::Text(TextValue::NotRecorded(reason(why)))]
}

struct Read<'a> {
    links: In<'a>,
    definitions: In<'a>,
    tokens: In<'a>,
    reserved: In<'a>,
    held: &'a Holders,
}

#[derive(Clone, Copy)]
struct Fields {
    country: usize,
    value: usize,
    token: usize,
    raw: usize,
    unlocked: usize,
    research_unlocked: usize,
    definition: usize,
    literal: usize,
    canonical: usize,
    scientist_base: usize,
    research_countries: usize,
    doctrine_token: usize,
    reserved_tag: usize,
}

pub struct FactionPools {
    shown: Shown<u128>,
    fields: Fields,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    resource_defs: ResourceDefs,
    seen: bool,
    refused: bool,
}

impl FactionPools {
    pub fn new(facts: &Facts) -> Self {
        let fields = Fields {
            country: fold::column(TableId::FactionManpower, "country"),
            value: fold::column(TableId::FactionManpower, "value"),
            token: fold::column(TableId::FactionResources, "token"),
            raw: fold::column(TableId::FactionResources, "raw"),
            unlocked: fold::column(TableId::FactionUnlocks, "manpower"),
            research_unlocked: fold::column(TableId::FactionUnlocks, "research"),
            definition: fold::column(TableId::ResourceDefinitions, "token"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            canonical: fold::column(TableId::CountryLinks, "canonical_slot"),
            scientist_base: fold::column(TableId::FactionResearch, "scientist_base_raw"),
            research_countries: fold::column(TableId::FactionResearch, "countries"),
            doctrine_token: fold::column(TableId::FactionDoctrine, "token"),
            reserved_tag: fold::column(TableId::ReservedCountryNaming, "tag"),
        };
        Self {
            shown: Shown::new(columns(&FACTION_POOLS)),
            fields,
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            resource_defs: ResourceDefs::new(),
            seen: false,
            refused: false,
        }
    }

    fn member(&self, read: &Read<'_>, raw: u32) -> [Cell; 4] {
        if raw == 0 {
            if !read.reserved.complete() {
                return missing_who(&read.reserved.refusal(TableId::ReservedCountryNaming));
            }
            let rows = read.reserved.rows();
            if rows.len() != 1 {
                return missing_who(NO_RESERVED);
            }
            let Some(bytes) = read.reserved.text(self.fields.reserved_tag, rows[0].0) else {
                return missing_who(NO_RESERVED);
            };
            let Ok(tag) = std::str::from_utf8(bytes) else {
                return missing_who(RESERVED_NOT_UTF8);
            };
            if tag.is_empty() {
                return missing_who(NO_RESERVED);
            }
            let display = match self.names.get(tag) {
                Ok(Some(localised)) => Text::new(localised).map_or_else(|_| TextValue::NotRecorded(reason(NO_RESERVED)), TextValue::Known),
                _ => Text::new(tag).map_or_else(|_| TextValue::NotRecorded(reason(NO_RESERVED)), TextValue::Known),
            };
            return [Cell::Text(display), Cell::Paint(Paint::Series(0)), Cell::Art(dataset::art::flag([tag], tag)), text(tag)];
        }
        if let Some(why) = read.held.holding().refused() {
            return missing_who(why);
        }
        if !read.links.complete() {
            return missing_who(&read.links.refusal(TableId::CountryLinks));
        }
        let Some(slot) = link(&read.links, self.fields.canonical, raw) else {
            return missing_who(&format!("Country {raw} has no link at this hour"));
        };
        match read.held.country(slot) {
            Some(country) => country.cells.clone(),
            None => missing_who(&format!("No country holds slot {slot} at this hour")),
        }
    }

    fn resource(&self, read: &Read<'_>, resolved: &BTreeMap<u32, ResolvedResource>, ordinal: u32, token: Option<i64>) -> [Cell; 4] {
        let paint = Cell::Paint(Paint::Series((ordinal % 256) as u8));
        if !read.definitions.complete() {
            return [Cell::Text(TextValue::NotRecorded(reason(&read.definitions.refusal(TableId::ResourceDefinitions)))), paint, Cell::Empty, Cell::Empty];
        }
        let Some(definition) = read.definitions.find(u128::from(ordinal)) else {
            return [Cell::Text(TextValue::NotRecorded(reason(NO_DEFINITION))), paint, Cell::Empty, Cell::Empty];
        };
        if token.filter(|&tok| read.definitions.number(self.fields.definition, definition) == Some(tok)).is_none() {
            return [Cell::Text(TextValue::NotRecorded(reason(DISAGREES))), paint, Cell::Empty, Cell::Empty];
        }
        match resolved.get(&ordinal) {
            Some(entry) => {
                let art = entry.art().map_or(Cell::Empty, Cell::Art);
                [Cell::Text(entry.name.clone()), Cell::Paint(entry.paint()), art, Cell::Empty]
            }
            None => [Cell::Text(TextValue::NotRecorded(reason(&self.resource_defs.missing_reason(ordinal)))), paint, Cell::Empty, Cell::Empty],
        }
    }

    fn doctrine(&self, read: &Read<'_>, token: Option<i64>) -> [Cell; 4] {
        let named = (|| -> Result<String, String> {
            if !read.tokens.complete() {
                return Err(read.tokens.refusal(TableId::LexicalTokens));
            }
            let spelled = token
                .and_then(|t| u32::try_from(t).ok())
                .and_then(|t| read.tokens.find(u128::from(t)))
                .and_then(|at| read.tokens.text(self.fields.literal, at))
                .ok_or(NO_DOCTRINE_SPELLING)?;
            std::str::from_utf8(spelled).map(str::to_owned).map_err(|_| NO_DOCTRINE_SPELLING.to_owned())
        })();
        match named {
            Ok(spelling) => {
                let (name, art) = match self.definitions.doctrine_folder(&spelling) {
                    Ok(Some(info)) => {
                        let name = match info.name_key {
                            Ok(Some(key)) => self.names.text(&key),
                            Ok(None) => self.names.text(&spelling),
                            Err(why) => Text::new(spelling.as_str()).map_or_else(
                                |_| TextValue::NotRecorded(reason(&why)),
                                |text| TextValue::Partial { text, reason: reason(&why), bound: Bound::Partial },
                            ),
                        };
                        let art = match info.icon {
                            Ok(Some(sprite)) => {
                                let short: String = name.text().map_or(spelling.as_str(), Text::as_str).chars().take(12).collect();
                                Cell::Art(dataset::art::sprite(&sprite, short))
                            }
                            Ok(None) | Err(_) => Cell::Empty,
                        };
                        (name, art)
                    }
                    Ok(None) => (self.names.text(&spelling), Cell::Empty),
                    Err(why) if why == NOT_OPENED => (self.names.text(&spelling), Cell::Empty),
                    Err(why) => (
                        Text::new(spelling.as_str()).map_or_else(
                            |_| TextValue::NotRecorded(reason(&why)),
                            |text| TextValue::Partial { text, reason: reason(&why), bound: Bound::Partial },
                        ),
                        Cell::Empty,
                    ),
                };
                let name = reject_scripted(name, &format!("Doctrine {spelling}"));
                [Cell::Text(name), Cell::Empty, art, Cell::Empty]
            }
            Err(why) => [Cell::Text(TextValue::NotRecorded(reason(&why))), Cell::Empty, Cell::Empty, Cell::Empty],
        }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.seen = false;
        self.refused = true;
    }

    fn rows(
        &self,
        manpower: &In<'_>,
        resources: &In<'_>,
        unlocks: &In<'_>,
        research: &In<'_>,
        doctrine: &In<'_>,
        read: &Read<'_>,
    ) -> BTreeMap<u128, (RowKey, Vec<Cell>)> {
        let f = self.fields;
        let mut rows = BTreeMap::new();
        let unlocks_complete = unlocks.complete();
        if !unlocks_complete {
            let why = format!("Faction pool unlocks are not known at this hour: {}", unlocks.refusal(TableId::FactionUnlocks));
            rows.insert(
                STATUS_UNLOCKS_ID,
                (
                    RowKey::new(UNLOCKS_STATUS_KEY),
                    vec![Cell::Empty, text(MANPOWER_POOL), Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Value(Value::NotRecorded(reason(&why))), Cell::Value(Value::NotRecorded(reason(&why)))],
                ),
            );
        }
        if !manpower.complete() {
            let why = format!("Faction manpower pool is not known at this hour: {}", manpower.refusal(TableId::FactionManpower));
            rows.insert(
                STATUS_MANPOWER_ID,
                (
                    RowKey::new(MANPOWER_STATUS_KEY),
                    vec![Cell::Empty, text(MANPOWER_POOL), Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Value(Value::NotRecorded(reason(&why))), Cell::Value(Value::NotRecorded(reason(&why)))],
                ),
            );
        } else {
            let mut contributions: BTreeMap<u64, Vec<i64>> = BTreeMap::new();
            let unlocked: BTreeMap<u64, bool> = if unlocks_complete {
                unlocks.rows().into_iter().map(|(row, faction)| (faction as u64, unlocks.number(f.unlocked, row).is_some_and(|open| open != 0))).collect()
            } else {
                BTreeMap::new()
            };
            for (row, entry) in manpower.rows() {
                let (faction, ordinal) = ((entry >> 32) as u64, entry as u32);
                let value = manpower.number(f.value, row);
                contributions.entry(faction).or_default().extend(value);
                if unlocked.get(&faction) == Some(&false) {
                    continue;
                }
                let faction_key = key(faction);
                let mut cells = vec![text(&faction_key), text(MANPOWER_POOL)];
                let member_cells = match manpower.number(f.country, row).and_then(|raw| u32::try_from(raw).ok()) {
                    Some(raw) => self.member(read, raw),
                    None => missing_who("This contributor was not recorded at this hour"),
                };
                cells.extend(member_cells);
                cells.extend([count(value, Some("This contribution was not recorded at this hour"), None), Cell::Empty]);
                rows.insert(u128::from(faction) << 40 | 1 << 32 | u128::from(ordinal), (RowKey::new(format!("{faction_key}/{MANPOWER_POOL}#{ordinal}")), cells));
            }
            let factions: BTreeSet<u64> = unlocked.keys().chain(contributions.keys()).copied().collect();
            for faction in factions {
                let faction_key = key(faction);
                let total = manpower_total(unlocked.get(&faction) == Some(&false), contributions.get(&faction).map_or(&[][..], Vec::as_slice));
                let mut cells = vec![text(&faction_key), text(MANPOWER_POOL)];
                cells.extend([Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Value(total), Cell::Empty]);
                rows.insert(u128::from(faction) << 40, (RowKey::new(total_key(&faction_key)), cells));
            }
        }
        if !resources.complete() {
            let why = format!("Faction resources pool is not known at this hour: {}", resources.refusal(TableId::FactionResources));
            rows.insert(
                STATUS_RESOURCES_ID,
                (
                    RowKey::new(RESOURCES_STATUS_KEY),
                    vec![Cell::Empty, text(RESOURCE_POOL), Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Value(Value::NotRecorded(reason(&why)))],
                ),
            );
        } else {
            let resolved = self.resource_defs.resolved(&read.tokens, &self.names);
            for (row, entry) in resources.rows() {
                let (faction, ordinal) = ((entry >> 32) as u64, entry as u32);
                let raw = resources.number(f.raw, row);
                if ordinal == 0 && raw == Some(0) {
                    continue;
                }
                let faction_key = key(faction);
                let mut cells = vec![text(&faction_key), text(RESOURCE_POOL)];
                cells.extend(self.resource(read, &resolved, ordinal, resources.number(f.token, row)));
                cells.extend([Cell::Empty, raw.map_or_else(|| Cell::Value(Value::NotRecorded(reason("This pooled amount was not recorded at this hour"))), amount)]);
                rows.insert(u128::from(faction) << 40 | 2 << 32 | u128::from(ordinal), (RowKey::new(format!("{faction_key}/resource#{ordinal}")), cells));
            }
        }
        if !research.complete() {
            let why = format!("Faction research pool is not known at this hour: {}", research.refusal(TableId::FactionResearch));
            rows.insert(
                STATUS_RESEARCH_ID,
                (
                    RowKey::new(RESEARCH_STATUS_KEY),
                    vec![Cell::Empty, text(RESEARCH_POOL), Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Value(Value::NotRecorded(reason(&why)))],
                ),
            );
        } else {
            let research_unlocked: BTreeMap<u64, bool> = if unlocks_complete {
                unlocks.rows().into_iter().map(|(row, faction)| (faction as u64, unlocks.number(f.research_unlocked, row).is_some_and(|open| open != 0))).collect()
            } else {
                BTreeMap::new()
            };
            let mut headers: BTreeMap<u64, u32> = BTreeMap::new();
            for (row, entry) in research.rows() {
                if entry as u32 == 0 {
                    headers.insert((entry >> 32) as u64, row);
                }
            }
            let research_factions: BTreeSet<u64> = research_unlocked.keys().chain(headers.keys()).copied().collect();
            for faction in research_factions {
                let faction_key = key(faction);
                if research_unlocked.get(&faction) == Some(&false) {
                    let mut cells = vec![text(&faction_key), text(RESEARCH_POOL)];
                    cells.extend([Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Value(Value::NotApplicable(reason(RESEARCH_LOCKED)))]);
                    rows.insert(u128::from(faction) << 40 | 3 << 32, (RowKey::new(research_key(&faction_key)), cells));
                    continue;
                }
                let Some(&row) = headers.get(&faction) else {
                    let mut cells = vec![text(&faction_key), text(RESEARCH_POOL)];
                    cells.extend([Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Value(Value::NotRecorded(reason(NO_RESEARCH_ROW)))]);
                    rows.insert(u128::from(faction) << 40 | 3 << 32, (RowKey::new(research_key(&faction_key)), cells));
                    continue;
                };
                let base = research.number(f.scientist_base, row).map_or_else(|| Cell::Value(Value::NotRecorded(reason("This faction's scientist base was not recorded at this hour"))), amount);
                let mut cells = vec![text(&faction_key), text(RESEARCH_POOL)];
                cells.extend([Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, base]);
                rows.insert(u128::from(faction) << 40 | 3 << 32, (RowKey::new(research_key(&faction_key)), cells));
                match research.u32s(f.research_countries, row) {
                    Some(Ok(countries)) => {
                        for (idx, raw) in countries.into_iter().enumerate() {
                            let idx = u32::try_from(idx).unwrap_or(u32::MAX);
                            let mut cells = vec![text(&faction_key), text(RESEARCH_POOL)];
                            cells.extend(self.member(read, raw));
                            cells.extend([Cell::Empty, Cell::Empty]);
                            rows.insert(u128::from(faction) << 40 | 4 << 32 | u128::from(idx), (RowKey::new(format!("{faction_key}/{RESEARCH_POOL}#{idx}")), cells));
                        }
                    }
                    Some(Err(err)) => {
                        let mut cells = vec![text(&faction_key), text(RESEARCH_POOL)];
                        cells.extend(missing_who(&format!("Research sharing member list could not be decoded: {err}")));
                        cells.extend([Cell::Empty, Cell::Empty]);
                        rows.insert(u128::from(faction) << 40 | 4 << 32, (RowKey::new(format!("{faction_key}/{RESEARCH_POOL}#0")), cells));
                    }
                    None => {}
                }
            }
        }
        if !doctrine.complete() {
            let why = format!("Faction doctrine pool is not known at this hour: {}", doctrine.refusal(TableId::FactionDoctrine));
            rows.insert(
                STATUS_DOCTRINE_ID,
                (
                    RowKey::new(DOCTRINE_STATUS_KEY),
                    vec![Cell::Empty, text(DOCTRINE_POOL), Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Value(Value::NotRecorded(reason(&why)))],
                ),
            );
        } else {
            for (row, entry) in doctrine.rows() {
                let (faction, ordinal) = ((entry >> 32) as u64, entry as u32);
                let faction_key = key(faction);
                let mut cells = vec![text(&faction_key), text(DOCTRINE_POOL)];
                cells.extend(self.doctrine(read, doctrine.number(f.doctrine_token, row)));
                cells.extend([Cell::Empty, Cell::Empty]);
                rows.insert(u128::from(faction) << 40 | 5 << 32 | u128::from(ordinal), (RowKey::new(format!("{faction_key}/{DOCTRINE_POOL}#{ordinal}")), cells));
            }
        }
        rows
    }
}

impl Fold for FactionPools {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let (manpower, resources, unlocks) = (at.input(MANPOWER_AT), at.input(RESOURCES_AT), at.input(UNLOCKS_AT));
        let (research, doctrine) = (at.input(RESEARCH_AT), at.input(DOCTRINE_AT));
        let read = Read {
            links: at.input(LINKS_AT),
            definitions: at.input(DEFINITIONS_AT),
            tokens: at.input(TOKENS_AT),
            reserved: at.input(RESERVED_AT),
            held,
        };
        let defs_changed = self.resource_defs.update(&read.definitions, &read.tokens);
        let quiet = !defs_changed
            && [
                &manpower,
                &resources,
                &unlocks,
                &research,
                &doctrine,
                &read.links,
                &read.definitions,
                &read.tokens,
                &read.reserved,
            ]
            .iter()
            .all(|table| table.quiet() && !table.moved);
        if quiet && self.seen && !self.refused && !held.whole() && !held.renamed() && held.changed().is_empty() {
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        let rows = self.rows(&manpower, &resources, &unlocks, &research, &doctrine, &read);
        let gone: Vec<u128> = self.shown.ids().filter(|id| !rows.contains_key(id)).collect();
        for id in gone {
            self.shown.remove(id);
        }
        for (id, (key, cells)) in rows {
            self.shown.set(id, key, cells);
        }
        self.seen = true;
    }

    fn gap(&mut self, why: &str) {
        self.resource_defs.forget();
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }
}
