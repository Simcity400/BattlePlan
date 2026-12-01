use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, PAINT, Shape, Shown, State, TAG};
use replay_data::rows::TableId;
use widget_core::model::{Cell, Paint, RowKey};
use widget_core::{Fixed, TextValue, Value};

use crate::factions::{FACTION, columns, key, link, text};

pub const POOL: ColumnSpec = ColumnSpec::new("pool", CellKind::Text, "Which pool the row belongs to: manpower (the manpower pool's total row and one row per contribution) or resources (one row per pooled resource)");
pub const MANPOWER: ColumnSpec = ColumnSpec::new("manpower", CellKind::Value, "Manpower in persons: on a member's row what it contributes to the pool, on the pool's total row the sum of every contribution, or why there is no pool (not unlocked, or whether it was unlocked not recorded)").label("Manpower contributed").unit("manpower");
pub const AMOUNT: ColumnSpec = ColumnSpec::new("amount", CellKind::Value, "The amount of the resource the faction pools; the recording holds hundred-thousandths").label("Pooled").decimals(5);

pub static FACTION_POOLS: Descriptor = Descriptor {
    name: "wars.faction-pools",
    version: 1,
    title: "Faction pooled strength",
    shape: Shape::Table,
    key: "faction#id/manpower for a faction's manpower pool, faction#id/manpower#n for its n-th contribution, faction#id/resource#n for the resource in its n-th slot; one set of rows for every faction the recording holds pools for at the hour",
    columns: &[FACTION, POOL, NAME, PAINT, ART, TAG, MANPOWER, AMOUNT],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A contributor or resource the recording cannot name is not recorded with why; a faction's manpower pool not unlocked is not applicable, and a faction with neither a contribution nor a recorded unlock has no manpower rows; the hour is refused, naming why, while FactionManpower, FactionResources or FactionUnlocks is not complete or who holds each tag is not known",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &FACTION_POOLS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::FactionManpower, columns: &["country", "value"], keyed: false },
        Input { table: TableId::FactionResources, columns: &["token", "raw"], keyed: false },
        Input { table: TableId::FactionUnlocks, columns: &["manpower"], keyed: false },
        Input { table: TableId::ResourceDefinitions, columns: &["token"], keyed: true },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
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

pub const MANPOWER_POOL: &str = "manpower";
pub const RESOURCE_POOL: &str = "resources";
pub const LOCKED: &str = "This faction has not unlocked its manpower pool at this hour";
const RESERVED: &str = "The contribution names the reserved country (id 0), which no slot holds";
const NO_DEFINITION: &str = "This resource slot has no recorded definition at this hour";
const DISAGREES: &str = "This resource slot's token disagrees with its recorded definition";
const NO_SPELLING: &str = "The resource's token has no recorded spelling";
const UNSCALED: &str = "The recorded amount does not fit a number the chart can show";

pub fn total_key(faction: &str) -> String {
    format!("{faction}/{MANPOWER_POOL}")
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
    held: &'a Holders,
}

#[derive(Clone, Copy)]
struct Fields {
    country: usize,
    value: usize,
    token: usize,
    raw: usize,
    unlocked: usize,
    definition: usize,
    literal: usize,
    canonical: usize,
}

pub struct FactionPools {
    shown: Shown<u128>,
    fields: Fields,
    names: Arc<Names>,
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
            definition: fold::column(TableId::ResourceDefinitions, "token"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            canonical: fold::column(TableId::CountryLinks, "canonical_slot"),
        };
        Self { shown: Shown::new(columns(&FACTION_POOLS)), fields, names: Arc::clone(&facts.names), refused: false }
    }

    fn member(&self, read: &Read<'_>, raw: u32) -> [Cell; 4] {
        if raw == 0 {
            return missing_who(RESERVED);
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

    fn resource(&self, read: &Read<'_>, ordinal: u32, token: Option<i64>) -> [Cell; 4] {
        let named = (|| -> Result<String, String> {
            for (table, id) in [(&read.definitions, TableId::ResourceDefinitions), (&read.tokens, TableId::LexicalTokens)] {
                if !table.complete() {
                    return Err(table.refusal(id));
                }
            }
            let definition = read.definitions.find(u128::from(ordinal)).ok_or(NO_DEFINITION)?;
            let token = token.filter(|&token| read.definitions.number(self.fields.definition, definition) == Some(token)).ok_or(DISAGREES)?;
            let spelled = u32::try_from(token).ok().and_then(|token| read.tokens.find(u128::from(token))).and_then(|at| read.tokens.text(self.fields.literal, at)).ok_or(NO_SPELLING)?;
            std::str::from_utf8(spelled).map(str::to_owned).map_err(|_| NO_SPELLING.to_owned())
        })();
        let paint = Cell::Paint(Paint::Series((ordinal % 256) as u8));
        match named {
            Ok(spelling) => {
                let name = self.names.text(&game_model::resources::name_key(&spelling));
                [Cell::Text(name), paint, Cell::Art(dataset::art::resource(&spelling, ordinal, spelling.as_str())), Cell::Empty]
            }
            Err(why) => [Cell::Text(TextValue::NotRecorded(reason(&why))), paint, Cell::Empty, Cell::Empty],
        }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }

    fn rows(&self, manpower: &In<'_>, resources: &In<'_>, unlocks: &In<'_>, read: &Read<'_>) -> BTreeMap<u128, (RowKey, Vec<Cell>)> {
        let f = self.fields;
        let mut rows = BTreeMap::new();
        let mut contributions: BTreeMap<u64, Vec<i64>> = BTreeMap::new();
        let unlocked: BTreeMap<u64, bool> = unlocks.rows().into_iter().map(|(row, faction)| (faction as u64, unlocks.number(f.unlocked, row).is_some_and(|open| open != 0))).collect();
        for (row, entry) in manpower.rows() {
            let (faction, ordinal) = ((entry >> 32) as u64, entry as u32);
            let value = manpower.number(f.value, row);
            contributions.entry(faction).or_default().extend(value);
            if unlocked.get(&faction) == Some(&false) {
                continue;
            }
            let faction_key = key(faction);
            let mut cells = vec![text(&faction_key), text(MANPOWER_POOL)];
            cells.extend(self.member(read, manpower.number(f.country, row).and_then(|raw| u32::try_from(raw).ok()).unwrap_or(0)));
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
        for (row, entry) in resources.rows() {
            let (faction, ordinal) = ((entry >> 32) as u64, entry as u32);
            let raw = resources.number(f.raw, row);
            if ordinal == 0 && raw == Some(0) {
                continue;
            }
            let faction_key = key(faction);
            let mut cells = vec![text(&faction_key), text(RESOURCE_POOL)];
            cells.extend(self.resource(read, ordinal, resources.number(f.token, row)));
            cells.extend([Cell::Empty, raw.map_or_else(|| Cell::Value(Value::NotRecorded(reason("This pooled amount was not recorded at this hour"))), amount)]);
            rows.insert(u128::from(faction) << 40 | 2 << 32 | u128::from(ordinal), (RowKey::new(format!("{faction_key}/resource#{ordinal}")), cells));
        }
        rows
    }
}

impl Fold for FactionPools {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let (manpower, resources, unlocks) = (at.input(MANPOWER_AT), at.input(RESOURCES_AT), at.input(UNLOCKS_AT));
        let read = Read { links: at.input(LINKS_AT), definitions: at.input(DEFINITIONS_AT), tokens: at.input(TOKENS_AT), held };
        let pools = [(&manpower, TableId::FactionManpower), (&resources, TableId::FactionResources), (&unlocks, TableId::FactionUnlocks)];
        if let Some((table, id)) = pools.iter().find(|(table, _)| !table.complete()) {
            if !self.refused || pools.iter().any(|(table, _)| table.moved) {
                self.refuse(&format!("Faction pools are not known at this hour: {}", table.refusal(*id)));
            }
            return;
        }
        if let Some(why) = held.holding().refused() {
            let why = format!("Faction pools are not known at this hour: {why}");
            if self.shown.shown().missing.as_deref() != Some(why.as_str()) {
                self.refuse(&why);
            }
            return;
        }
        let quiet = pools.iter().chain([(&read.links, TableId::CountryLinks), (&read.definitions, TableId::ResourceDefinitions), (&read.tokens, TableId::LexicalTokens)].iter()).all(|(table, _)| table.quiet() && !table.moved);
        if quiet && !self.refused && !held.whole() && !held.renamed() && held.changed().is_empty() {
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        let rows = self.rows(&manpower, &resources, &unlocks, &read);
        let gone: Vec<u128> = self.shown.ids().filter(|id| !rows.contains_key(id)).collect();
        for id in gone {
            self.shown.remove(id);
        }
        for (id, (key, cells)) in rows {
            self.shown.set(id, key, cells);
        }
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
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
