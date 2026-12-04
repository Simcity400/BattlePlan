use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::definitions::{self, Definitions, Lexicon};
use dataset::handover::{self, Kept};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::Facts;
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, State, TAG};
use replay_data::rows::TableId;
use widget_core::model::{Cell, Codec, CodecError, Column, Reader, RowKey, Table, Writer};
use widget_core::{Bound, Fixed, Format, Text, TextValue, Value};

pub const FACTION: ColumnSpec = ColumnSpec::new("faction", CellKind::Text, "The key of the faction the country belongs to at the hour (faction#id, the recorded faction's id); the faction datasets file each faction's rows under this key");
pub const FACTION_NAME: ColumnSpec = ColumnSpec::new("faction-name", CellKind::Text, "The faction's name: the name the game stored for it, or else the name its template in the recording's content gives; a faction neither names is shown as Faction and its recorded id, partial, with why").label("Faction");
pub const SINCE: ColumnSpec = ColumnSpec::new("since", CellKind::Value, "On a faction's historical name-run row (faction#id/at/n), the game hour the name was first seen; empty on the faction's latest-name row").label("Since");

pub static FACTIONS: Descriptor = Descriptor {
    name: "wars.factions",
    version: 2,
    title: "Faction members",
    shape: Shape::Table,
    key: "The member country's TAG#slot; one row for every country a faction holds at the hour",
    columns: &[NAME, PAINT, ART, TAG, FACTION, FACTION_NAME],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A member whose country link or holder the recording does not give is not shown and is counted, and the table says so; the hour is refused, naming why, while FactionMembers, CountryLinks or Factions is not complete or who holds each tag is not known",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &FACTIONS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::FactionMembers, columns: &["faction"], keyed: false },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
        Input { table: TableId::Factions, columns: &["name", "template_token"], keyed: true },
        definitions::LEXICON,
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Factions::with(Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const MEMBERS_AT: usize = 2;
const LINKS_AT: usize = 3;
const FACTIONS_AT: usize = 4;
const LEXICON_AT: usize = 5;
const NO_ROW: &str = "Factions holds no row for this faction at this hour, so it is shown by its id";
const NOT_TEXT: &str = "The faction's recorded name is not text";
const NO_NAME: &str = "The game stored no name and no template for this faction";
const EMPTY_TEMPLATE: &str = "The faction's template in the recording's content gives it no name";

pub fn key(faction: u64) -> String {
    format!("faction#{faction}")
}

pub fn faction_name(faction: u64, stored: Option<&[u8]>, template: Option<Result<Option<String>, String>>) -> TextValue {
    let shown = |why: &str| match Text::new(format!("Faction {faction}")) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    };
    if let Some(name) = stored.filter(|name| !name.is_empty()) {
        return std::str::from_utf8(name).ok().and_then(|name| Text::new(name).ok()).map_or_else(|| shown(NOT_TEXT), TextValue::Known);
    }
    match template {
        None => shown(NO_ROW),
        Some(Ok(None)) => shown(NO_NAME),
        Some(Ok(Some(name))) => Text::new(name).map_or_else(|_| shown(EMPTY_TEMPLATE), TextValue::Known),
        Some(Err(why)) => shown(&why),
    }
}

pub fn text(key: &str) -> Cell {
    Text::new(key).map_or(Cell::Empty, |text| Cell::Text(TextValue::Known(text)))
}

pub fn unplaced(count: usize) -> Population {
    let refused = match count {
        0 => None,
        1 => Some(reason("1 faction member is not shown: the recording gives no country link or holder for it at this hour")),
        n => Some(reason(&format!("{n} faction members are not shown: the recording gives no country link or holder for them at this hour"))),
    };
    Population { refused, unplaced: 0, breakdown: None }
}

pub fn columns(descriptor: &Descriptor) -> Vec<Column> {
    descriptor.columns.iter().map(|c| Column::new(c.key, c.label)).collect()
}

pub fn link(links: &In<'_>, canonical: usize, raw: u32) -> Option<u32> {
    let row = links.find(u128::from(raw)).filter(|_| raw != 0)?;
    links.number(canonical, row).and_then(|slot| u32::try_from(slot).ok())
}

pub struct Factions {
    shown: Shown<u32>,
    definitions: Arc<Definitions>,
    lexicon: Lexicon,
    named: HashMap<u64, TextValue>,
    faction: usize,
    canonical: usize,
    name: usize,
    template: usize,
    refused: bool,
}

impl Factions {
    pub fn with(definitions: Arc<Definitions>) -> Self {
        Self {
            shown: Shown::new(columns(&FACTIONS)),
            definitions,
            lexicon: Lexicon::default(),
            named: HashMap::new(),
            faction: fold::column(TableId::FactionMembers, "faction"),
            canonical: fold::column(TableId::CountryLinks, "canonical_slot"),
            name: fold::column(TableId::Factions, "name"),
            template: fold::column(TableId::Factions, "template_token"),
            refused: false,
        }
    }

    fn named(&mut self, factions: &In<'_>, tokens: &In<'_>, faction: u64) -> TextValue {
        if let Some(name) = self.named.get(&faction) {
            return name.clone();
        }
        let row = factions.find(u128::from(faction));
        let stored = row.and_then(|at| factions.text(self.name, at));
        let template = row.map(|at| match factions.number(self.template, at).and_then(|token| u32::try_from(token).ok()) {
            None => Ok(None),
            Some(token) => match self.lexicon.spelling(tokens, token) {
                Ok(Some(spelling)) => match self.definitions.faction_template(spelling, &mut self.lexicon, tokens) {
                    Ok(Some(name)) => Ok(Some(name)),
                    Ok(None) => Err(format!("Faction template {spelling} is not in the recording's content, so it is shown by its id")),
                    Err(why) => Err(why),
                },
                Ok(None) => Err(format!("Faction template token {token} has no recorded spelling, so it is shown by its id")),
                Err(why) => Err(why),
            },
        });
        let name = faction_name(faction, stored, template);
        self.named.insert(faction, name.clone());
        name
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }
}

impl Fold for Factions {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let (members, links, factions, tokens) = (at.input(MEMBERS_AT), at.input(LINKS_AT), at.input(FACTIONS_AT), at.input(LEXICON_AT));
        self.lexicon.hour(&tokens);
        if !factions.quiet() || factions.moved || !tokens.quiet() || tokens.moved {
            self.named.clear();
        }
        let inputs = [(&members, TableId::FactionMembers), (&links, TableId::CountryLinks), (&factions, TableId::Factions)];
        if let Some((table, id)) = inputs.iter().find(|(table, _)| !table.complete()) {
            if !self.refused || inputs.iter().any(|(table, _)| table.moved) {
                self.refuse(&format!("Faction memberships are not known at this hour: {}", table.refusal(*id)));
            }
            return;
        }
        if let Some(why) = held.holding().refused() {
            let why = format!("Faction memberships are not known at this hour: {why}");
            if self.shown.shown().missing.as_deref() != Some(why.as_str()) {
                self.refuse(&why);
            }
            return;
        }
        let quiet = inputs.iter().all(|(table, _)| table.quiet() && !table.moved) && tokens.quiet() && !tokens.moved && !held.whole() && !held.renamed() && held.changed().is_empty();
        if quiet && !self.refused {
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        let mut rows: BTreeMap<u32, (RowKey, Vec<Cell>)> = BTreeMap::new();
        let mut lost = 0usize;
        for (row, raw) in members.rows() {
            let Some(faction) = members.number(self.faction, row).map(|id| id as u64).filter(|&id| id != 0) else { continue };
            let Some(country) = link(&links, self.canonical, raw as u32).and_then(|slot| Some((slot, held.country(slot)?))) else {
                lost += 1;
                continue;
            };
            let (slot, country) = country;
            let name = self.named(&factions, &tokens, faction);
            let mut cells: Vec<Cell> = country.cells.to_vec();
            cells.extend([text(&key(faction)), Cell::Text(name)]);
            rows.insert(slot, (country.key.clone(), cells));
        }
        let gone: Vec<u32> = self.shown.ids().filter(|slot| !rows.contains_key(slot)).collect();
        for slot in gone {
            self.shown.remove(slot);
        }
        for (slot, (key, cells)) in rows {
            self.shown.set(slot, key, cells);
        }
        self.shown.populate(unplaced(lost));
    }

    fn gap(&mut self, why: &str) {
        self.lexicon.forget();
        self.named.clear();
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

pub struct Membership<'s> {
    pub faction: String,
    pub name: TextValue,
    state: &'s State,
}

impl Membership<'_> {
    pub fn rows(&self) -> impl Iterator<Item = usize> + '_ {
        let t = &self.state.table;
        let column = t.column(FACTION.key);
        (0..t.len()).filter(move |&row| matches!(column.map(|c| t.cell(row, c)), Some(Cell::Text(TextValue::Known(k))) if k.as_str() == self.faction))
    }
}

pub fn of_country<'s>(members: &'s State, tag: &str) -> Result<Option<Membership<'s>>, String> {
    if let Some(why) = &members.missing {
        return Err(why.to_string());
    }
    let t = &members.table;
    let Some(row) = dataset::rows::holder(t, tag)? else {
        return match &members.population.refused {
            Some(why) => Err(format!("Whether {tag} is in a faction is not known at this hour: {}", why.as_str())),
            None => Ok(None),
        };
    };
    let cell = |key: &str| t.column(key).map(|c| t.cell(row, c));
    let Some(Cell::Text(TextValue::Known(faction))) = cell(FACTION.key) else {
        return Err("The faction members dataset holds no faction for this country".to_owned());
    };
    let name = match cell(FACTION_NAME.key) {
        Some(Cell::Text(name)) => name.clone(),
        _ => TextValue::NotRecorded(reason(NO_ROW)),
    };
    Ok(Some(Membership { faction: faction.as_str().to_owned(), name, state: members }))
}

pub fn labels(members: &State) -> Arc<State> {
    let t = &members.table;
    let mut out = Table::new(vec![Column::new(NAME.key, NAME.label)]);
    if let Some(why) = &members.missing {
        return Arc::new(State::with_missing(out, Arc::clone(why)));
    }
    let (faction, name) = (t.column(FACTION.key), t.column(FACTION_NAME.key));
    let mut seen: BTreeMap<String, Cell> = BTreeMap::new();
    for row in 0..t.len() {
        if let (Some(Cell::Text(TextValue::Known(key))), Some(name)) = (faction.map(|c| t.cell(row, c)), name.map(|c| t.cell(row, c))) {
            seen.entry(key.as_str().to_owned()).or_insert_with(|| name.clone());
        }
    }
    for (key, name) in seen {
        let _ = out.push(RowKey::new(key), vec![name]);
    }
    Arc::new(State::new(out))
}

pub static FACTION_NAMES: Descriptor = Descriptor {
    name: "wars.faction-names",
    version: 1,
    title: "Faction names",
    shape: Shape::Table,
    key: "faction#id for every faction seen since the branch began (holding its latest name even after dissolution), and faction#id/at/n for its n-th distinct historical name run",
    columns: &[NAME, FACTION, SINCE],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A faction seen while Factions was complete keeps its latest name and every historical name run seen since the branch began; a faction whose name or template cannot be resolved is shown by its id, marked as not named, with why; hours where Factions is not complete keep previously known names unchanged",
};

pub static NAMES_DATASET: Dataset = Dataset {
    descriptor: &FACTION_NAMES,
    inputs: &[
        Input { table: TableId::Factions, columns: &["name", "template_token"], keyed: true },
        definitions::LEXICON,
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| Box::new(FactionNames::with(Arc::clone(&facts.definitions))),
};

fn names_columns() -> Vec<Column> {
    FACTION_NAMES
        .columns
        .iter()
        .map(|c| match c.key {
            k if k == SINCE.key => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

pub struct FactionNames {
    shown: Shown<(u64, u32)>,
    definitions: Arc<Definitions>,
    lexicon: Lexicon,
    runs: Kept<u64, Vec<(i32, TextValue)>>,
    name_col: usize,
    template_col: usize,
    keyed: Keyed,
}

const RUNS: u8 = handover::OWN;

fn put_runs(runs: &Vec<(i32, TextValue)>, w: &mut Writer) {
    w.list(runs, |w, (since, name)| {
        w.i64(i64::from(*since));
        name.encode(w);
    });
}

fn runs_of(r: &mut Reader<'_>) -> Result<Vec<(i32, TextValue)>, CodecError> {
    r.list(|r| Ok((i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?, TextValue::decode(r)?)))
}

impl FactionNames {
    pub fn with(definitions: Arc<Definitions>) -> Self {
        Self {
            shown: Shown::new(names_columns()),
            definitions,
            lexicon: Lexicon::default(),
            runs: Kept::new(),
            name_col: fold::column(TableId::Factions, "name"),
            template_col: fold::column(TableId::Factions, "template_token"),
            keyed: Keyed::default(),
        }
    }

    fn resolve(&mut self, factions: &In<'_>, tokens: &In<'_>, faction: u64, row: u32) -> (TextValue, NameKey) {
        let stored = factions.text(self.name_col, row);
        let mut key = vec![NameKey::Bytes(stored.unwrap_or_default().into())];
        let template = match factions.number(self.template_col, row).and_then(|token| u32::try_from(token).ok()) {
            None => {
                key.push(NameKey::Code(NO_TEMPLATE));
                Ok(None)
            }
            Some(token) => match self.lexicon.spelling(tokens, token) {
                Ok(Some(spelling)) => {
                    key.extend([NameKey::Code(TEMPLATE), NameKey::Spelling(Arc::from(spelling))]);
                    let (definitions, lexicon) = (&self.definitions, &mut self.lexicon);
                    template_name(definitions, spelling, &mut |name: &[u8]| {
                        let found = lexicon.token_of(tokens, name);
                        key.push(NameKey::Bytes(name.into()));
                        key.push(match &found {
                            Ok(Some(token)) => NameKey::Id(u64::from(*token)),
                            Ok(None) => NameKey::Code(NO_TOKEN),
                            Err(why) => NameKey::Recorded(Arc::from(why.as_str())),
                        });
                        found
                    })
                }
                Ok(None) => {
                    key.extend([NameKey::Code(UNSPELLED), NameKey::Id(u64::from(token))]);
                    Err(unspelled(token))
                }
                Err(why) => {
                    key.extend([NameKey::Code(UNREAD), NameKey::Recorded(Arc::from(why.as_str()))]);
                    Err(why)
                }
            },
        };
        (faction_name(faction, stored, Some(template)), NameKey::List(key))
    }
}

const NO_TEMPLATE: u8 = 0;
const TEMPLATE: u8 = 1;
const UNSPELLED: u8 = 2;
const UNREAD: u8 = 3;
const NO_TOKEN: u8 = 4;

fn unspelled(token: u32) -> String {
    format!("Faction template token {token} has no recorded spelling, so it is shown by its id")
}

fn template_name(definitions: &Definitions, spelling: &str, token_of: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<String>, String> {
    match definitions.faction_template_with(spelling, token_of) {
        Ok(Some(name)) => Ok(Some(name)),
        Ok(None) => Err(format!("Faction template {spelling} is not in the recording's content, so it is shown by its id")),
        Err(why) => Err(why),
    }
}

fn replayed<'k>(lookups: &'k [NameKey]) -> impl FnMut(&[u8]) -> Result<Option<u32>, String> + 'k {
    let mut at = 0;
    move |name: &[u8]| {
        let found = match lookups.get(at..at + 2) {
            Some([NameKey::Bytes(asked), answer]) if **asked == *name => answer,
            _ => return Err(format!("The faction template asked for {} where the recording kept another lookup", String::from_utf8_lossy(name))),
        };
        at += 2;
        match found {
            NameKey::Id(token) => u32::try_from(*token).map(Some).map_err(|_| "A kept lexical token is out of range".to_owned()),
            NameKey::Recorded(why) => Err(why.to_string()),
            _ => Ok(None),
        }
    }
}

pub fn named(facts: &Facts, row: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let faction: u64 = row.strip_prefix("faction#")?.split('/').next()?.parse().ok()?;
    let key = key?.list();
    let stored = key.first()?.bytes_of()?;
    let template = match &key[1..] {
        [NameKey::Code(NO_TEMPLATE)] => Ok(None),
        [NameKey::Code(TEMPLATE), NameKey::Spelling(spelling), lookups @ ..] => template_name(&facts.definitions, spelling, &mut replayed(lookups)),
        [NameKey::Code(UNSPELLED), NameKey::Id(token)] => Err(unspelled(u32::try_from(*token).ok()?)),
        [NameKey::Code(UNREAD), NameKey::Recorded(why)] => Err(why.to_string()),
        _ => return None,
    };
    Some(Named::Cells(vec![Cell::Text(faction_name(faction, Some(stored), Some(template)))]))
}

impl Fold for FactionNames {
    fn hour(&mut self, at: &Hour<'_>) {
        let (factions, tokens) = (at.input(0), at.input(1));
        self.lexicon.hour(&tokens);
        if !factions.complete() {
            return;
        }
        if !at.fresh && factions.quiet() && !factions.moved && tokens.quiet() && !tokens.moved {
            return;
        }
        for (row, raw_id) in factions.rows() {
            let faction = raw_id as u64;
            if faction == 0 {
                continue;
            }
            let stored = factions.text(self.name_col, row);
            if stored.is_none_or(|b| b.is_empty()) && !tokens.complete() && self.runs.contains_key(&faction) {
                continue;
            }
            let (name, name_key) = self.resolve(&factions, &tokens, faction, row);
            if self.runs.get(&faction).and_then(|history| history.last()).map(|(_, prev)| prev) == Some(&name) {
                continue;
            }
            let history = self.runs.get_or_insert_with(faction, Vec::new);
            let ordinal = u32::try_from(history.len()).unwrap_or(u32::MAX);
            history.push((at.hour, name.clone()));
            let fk = key(faction);
            let (latest, run) = (RowKey::new(fk.clone()), RowKey::new(format!("{fk}/at/{ordinal}")));
            self.keyed.set(&latest, name_key.clone());
            self.keyed.set(&run, name_key);
            self.shown.set((faction, 0), latest, vec![Cell::Text(name.clone()), text(&fk), Cell::Empty]);
            self.shown.set((faction, ordinal.saturating_add(1)), run, vec![Cell::Text(name), text(&fk), Cell::Value(Value::known(Fixed::from(at.hour)))]);
        }
    }

    fn gap(&mut self, _why: &str) {
        self.lexicon.forget();
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.runs.settle();
        self.keyed.settle();
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.runs.settle();
        self.keyed.settle();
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

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.shown.export(handover::SHOWN, out) && self.runs.export(RUNS, out, put_runs) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, RUNS, handover::KEYS])?;
        self.shown.import(handover::SHOWN, records)?;
        self.runs.import(RUNS, records, runs_of)?;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let shown = self.shown.changed(handover::SHOWN, out);
        let runs = self.runs.changed(RUNS, out, put_runs);
        let keyed = self.keyed.changed(out);
        shown && runs && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}

pub fn name_runs(names: &State) -> BTreeMap<u64, Vec<(i32, TextValue)>> {
    let mut raw: BTreeMap<u64, Vec<(i32, u32, TextValue)>> = BTreeMap::new();
    if names.missing.is_some() {
        return BTreeMap::new();
    }
    let t = &names.table;
    let (Some(name_col), Some(since_col)) = (t.column(NAME.key), t.column(SINCE.key)) else {
        return BTreeMap::new();
    };
    for row in t.rows() {
        let Some((prefix, ord_str)) = row.key.as_str().split_once("/at/") else { continue };
        let Some(id) = prefix.strip_prefix("faction#").and_then(|s| s.parse::<u64>().ok()) else { continue };
        let Some(ordinal) = ord_str.parse::<u32>().ok() else { continue };
        let Some(since) = row.cells[since_col].value().and_then(Value::measured).and_then(|f| i32::try_from(f.trunc()).ok()) else { continue };
        let Some(name) = row.cells[name_col].text().cloned() else { continue };
        raw.entry(id).or_default().push((since, ordinal, name));
    }
    raw.into_iter()
        .map(|(id, mut list)| {
            list.sort_by_key(|(since, ord, _)| (*since, *ord));
            (id, list.into_iter().map(|(since, _, name)| (since, name)).collect())
        })
        .collect()
}
