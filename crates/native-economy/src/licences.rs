use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::designs::{self, Designs};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use replay_data::rows::TableId;
use views::pairs::{FROM, TO};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};

use crate::lend_lease_balance::slot_of;
use crate::trade::{CivilianSpeed, Output, civilian_output};

pub const COL_DESIGN: &str = "design";
pub const COL_ART: &str = "art";
pub const COL_LICENCES: &str = "licences";
pub const COL_REQUIRED: &str = "required";
pub const COL_PAID: &str = "paid";
pub const COL_PAID_IC: &str = "paid-ic";
pub const COL_PRODUCTION: &str = "production";
pub const COL_UNLINKED: &str = "unlinked";
pub const UNREAD: &str = "Licences between these countries were not read at this hour";
pub const NO_LICENCE: &str = "Licensed Lines Matching No Licence";
pub const SEVERAL_LICENCES: &str = "Licensed Lines Matching Several Licences";
pub const DECIMALS: u8 = 5;

const LINES_UNREAD: &str = "Which production lines run on a licence was not read at this hour";

pub static LICENCES: Descriptor = Descriptor {
    name: "economy.licences",
    version: 1,
    title: "Production licences between countries",
    shape: Shape::Table,
    key: "from>to>design: the licensing country's canonical slot, the licensee's and the licensed design's variant handle, one row for each design licensed between a pair at the hour; ?>to>design for licensed production the licensee runs on a design no single licence it holds names",
    columns: &[
        ColumnSpec::new(FROM, CellKind::Value, "The licensing country's canonical slot through CountryLinks, matching the #slot suffix in world.countries; empty on a row of licensed production tied to no single licence").label("Licensed From"),
        ColumnSpec::new(TO, CellKind::Value, "The licensee's canonical slot through CountryLinks, matching the #slot suffix in world.countries").label("Licensed To"),
        ColumnSpec::new(COL_DESIGN, CellKind::Text, "The licensed design (the licence's PARENT variant) named as the game names it at the hour, or the line's design on a row tied to no single licence").label("Design"),
        ColumnSpec::new(COL_ART, CellKind::Art, "The licensed design's picture, as the design catalogue gives it").label("Art"),
        ColumnSpec::new(COL_LICENCES, CellKind::Value, "Production licences the licensee holds from the licensing country for this design").label("Licences").unit("Licences"),
        ColumnSpec::new(COL_REQUIRED, CellKind::Value, "Civilian factories the licensee owes for these licences (CEquipmentProductionLicense REQUIRED_CIC)").label("Owed").unit("Civilian Factories"),
        ColumnSpec::new(COL_PAID, CellKind::Value, "Civilian factories the licensee pays for these licences at the hour (LENDED_CIC: CLicensedProductionConsumer assigns each owned licence the lesser of what it owes and the factories left)").label("Licence Payments").unit("Civilian Factories"),
        ColumnSpec::new(COL_PAID_IC, CellKind::Value, "Industrial capacity the paid factories give up each day: the paid factories times the licensee's civilian factory output at the hour, priced as economy.trade prices an importer's factories").label("Licence Payments").unit("IC Per Day").decimals(DECIMALS),
        ColumnSpec::new(COL_PRODUCTION, CellKind::Value, "Industrial capacity per day the licensee's licensed production lines spend on the design (ProductionLines speed_raw in hundred-thousandths), each licensed line (ProductionLineModifiers.licensed) tied to the one licence the licensee holds whose PARENT or EQUIPMENT names the line's variant").label("Licensed Production").unit("IC Per Day").decimals(DECIMALS),
        ColumnSpec::new(COL_UNLINKED, CellKind::Text, "On a row of licensed production tied to no single licence, why: no licence the licensee holds names the line's design, or several do; empty otherwise").label("Not Linked"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, CountryLinks or ProductionLicenseRecords is not complete; a licence naming a country with no identity is left out and counted in the population refusal; a country licensing itself is left out. Licensed production reads not recorded, naming why, while ProductionLines or ProductionLineModifiers is not complete, and at least what was read where a line's licensing was not recorded; licence payments in IC read not recorded, naming why, where the licensee's civilian factory output is not known",
};

const FIRST: usize = HOLDER_TABLES.len();
const LINKS: usize = FIRST + designs::LINKS;
const RECORDS: usize = FIRST + designs::INPUTS.len();
const LINES: usize = RECORDS + 1;
const LINE_MODS: usize = RECORDS + 2;
const MODIFIERS: usize = RECORDS + 3;

const RECORD_FIELDS: [&str; 5] = ["giver", "lended_cic", "required_cic", "parent", "equipment"];
const LINE_FIELDS: [&str; 3] = ["country", "variant", "speed_raw"];

const INPUTS: [Input; 18] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    designs::INPUTS[0],
    designs::INPUTS[1],
    designs::INPUTS[2],
    designs::INPUTS[3],
    designs::INPUTS[4],
    designs::INPUTS[5],
    designs::INPUTS[6],
    designs::INPUTS[7],
    designs::INPUTS[8],
    designs::INPUTS[9],
    designs::INPUTS[10],
    designs::INPUTS[11],
    Input { table: TableId::ProductionLicenseRecords, columns: &RECORD_FIELDS, keyed: false },
    Input { table: TableId::ProductionLines, columns: &LINE_FIELDS, keyed: false },
    Input { table: TableId::ProductionLineModifiers, columns: &["licensed"], keyed: true },
    Input { table: TableId::CountryProductionModifiers, columns: &["power_raw", "trees"], keyed: true },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &LICENCES,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| fold::lent(Licences::new(facts), facts, DATASET.inputs),
};

pub static LICENCE_TOTALS: Descriptor = Descriptor {
    name: "economy.licence-totals",
    version: 1,
    title: "Licensed production and licence payments in IC over time",
    shape: Shape::Table,
    key: "from>to>design for every design the branch has licensed between a pair, as economy.licences keys it, and ?>to>design for licensed production tied to no single licence",
    columns: &[
        ColumnSpec::new(FROM, CellKind::Value, "The licensing country's canonical slot; empty for licensed production tied to no single licence").label("Licensed From"),
        ColumnSpec::new(TO, CellKind::Value, "The licensee's canonical slot").label("Licensed To"),
        ColumnSpec::new(COL_DESIGN, CellKind::Text, "The licensed design, named from its kept design key").label("Design"),
        ColumnSpec::new(COL_ART, CellKind::Art, "The licensed design's picture, from its kept design key").label("Art"),
        ColumnSpec::new(COL_UNLINKED, CellKind::Text, "On a row of licensed production tied to no single licence, why, as economy.licences last gave it; empty otherwise").label("Not Linked"),
        ColumnSpec::new(crate::totals::SINCE, CellKind::Value, "The hour the row's rates last changed; the totals below are counted up to it").label("Since"),
        ColumnSpec::new(COL_PAID_IC, CellKind::Value, "Licence payments in IC per day since that hour, as economy.licences gives them").label("Licence Payments").unit("IC Per Day").decimals(DECIMALS),
        ColumnSpec::new(COL_PRODUCTION, CellKind::Value, "Licensed production in IC per day since that hour, as economy.licences gives it").label("Licensed Production").unit("IC Per Day").decimals(DECIMALS),
        ColumnSpec::new("banked:paid-ic", CellKind::Value, "Licence payments in IC up to the since hour, counted as licensed production is").label("Licence Payments").unit("IC"),
        ColumnSpec::new("banked:production", CellKind::Value, "Licensed production in IC from the branch's first hour up to the since hour, across loads, in twenty-fourths of hundred-thousandths of an IC; at least, naming why, after a gap, a load that missed hours or an hour whose rate was not recorded").label("Licensed Production").unit("IC"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The sums run from the branch's first hour, across loads; an hour economy.licences refuses, a gap or hours missed at a load count nothing and leave every later total at least what was counted, naming why; a licence that ends keeps its total",
};

pub static TOTALS_DATASET: Dataset = Dataset {
    descriptor: &LICENCE_TOTALS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(crate::totals::Totals::new(Box::new(Licences::new(facts)), crate::totals::Spec { measured: |key| key == COL_PRODUCTION || key == COL_PAID_IC, named: &[COL_DESIGN, COL_ART, COL_UNLINKED], descriptor: &LICENCE_TOTALS }), facts, TOTALS_DATASET.inputs),
};

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let design = designs::design_of_key(&facts.names, &facts.definitions, key?)?;
    Some(Named::Cells(vec![design.name_cell(), design.art_cell()]))
}

pub fn amount_format() -> Format {
    Format::Number(NumberFormat::new(DECIMALS))
}

fn columns() -> Vec<Column> {
    vec![
        Column::new(FROM, "Licensed From").format(Format::Integer),
        Column::new(TO, "Licensed To").format(Format::Integer),
        Column::new(COL_DESIGN, "Design"),
        Column::new(COL_ART, "Art"),
        Column::new(COL_LICENCES, "Licences").format(Format::Integer),
        Column::new(COL_REQUIRED, "Owed").format(Format::Integer),
        Column::new(COL_PAID, "Licence Payments").format(Format::Integer),
        Column::new(COL_PAID_IC, "Licence Payments").format(amount_format()),
        Column::new(COL_PRODUCTION, "Licensed Production").format(amount_format()),
        Column::new(COL_UNLINKED, "Not Linked"),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Id {
    Licensed { to: u32, from: u32, design: u64 },
    Unlinked { to: u32, design: u64 },
}

struct Licence {
    owner: u32,
    from: u32,
    to: u32,
    parent: u64,
    equipment: Vec<u64>,
}

#[derive(Default)]
struct Pair {
    licences: i64,
    required: i64,
    paid: i64,
    paid_ic: Option<Result<i128, Arc<str>>>,
    production: i128,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    None,
    Several,
}

#[derive(Default)]
struct Linked {
    pairs: BTreeMap<(u32, u32, u64), Pair>,
    unlinked: BTreeMap<(u32, u64), (i128, Option<Why>)>,
    unread_lines: Option<Arc<str>>,
    partial: BTreeMap<u32, Arc<str>>,
    unplaced: u32,
}

pub struct Licences {
    shown: Shown<Id>,
    shown_ids: BTreeSet<Id>,
    keyed: Keyed,
    designs: Designs,
    speed: Result<CivilianSpeed, Arc<str>>,
    mod_licensed: HashMap<u128, Option<bool>>,
    mod_licensed_loaded: bool,
    raw_outputs: HashMap<u32, Output>,
    raw_outputs_loaded: bool,
    link: usize,
    giver: usize,
    lended: usize,
    required: usize,
    parent: usize,
    equipment: usize,
    line_country: usize,
    line_variant: usize,
    line_speed: usize,
    licensed: usize,
    power: usize,
    trees: usize,
    refused: Option<String>,
}

fn ic(raw: i128) -> Value {
    Fixed::new(raw, DECIMALS).map_or_else(|_| Value::NotRecorded(reason("The licensed production is out of range")), |f| if raw == 0 { Value::Zero } else { Value::known(f) })
}

fn whole(n: i64) -> Cell {
    count(Some(n), None, None)
}

fn add(sum: &mut Option<Result<i128, Arc<str>>>, part: Result<i128, Arc<str>>) {
    *sum = Some(match (sum.take(), part) {
        (None, part) => part,
        (Some(Ok(a)), Ok(b)) => a.checked_add(b).ok_or_else(|| Arc::from("The licence payments are out of range")),
        (Some(Err(why)), _) | (_, Err(why)) => Err(why),
    });
}

impl Licences {
    pub fn new(facts: &Facts) -> Self {
        let c = fold::column;
        Self {
            shown: Shown::new(columns()),
            shown_ids: BTreeSet::new(),
            keyed: Keyed::default(),
            designs: Designs::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions), FIRST),
            speed: CivilianSpeed::read(&facts.definitions).map_err(Arc::from),
            mod_licensed: HashMap::new(),
            mod_licensed_loaded: false,
            raw_outputs: HashMap::new(),
            raw_outputs_loaded: false,
            link: c(TableId::CountryLinks, "canonical_slot"),
            giver: c(TableId::ProductionLicenseRecords, "giver"),
            lended: c(TableId::ProductionLicenseRecords, "lended_cic"),
            required: c(TableId::ProductionLicenseRecords, "required_cic"),
            parent: c(TableId::ProductionLicenseRecords, "parent"),
            equipment: c(TableId::ProductionLicenseRecords, "equipment"),
            line_country: c(TableId::ProductionLines, "country"),
            line_variant: c(TableId::ProductionLines, "variant"),
            line_speed: c(TableId::ProductionLines, "speed_raw"),
            licensed: c(TableId::ProductionLineModifiers, "licensed"),
            power: c(TableId::CountryProductionModifiers, "power_raw"),
            trees: c(TableId::CountryProductionModifiers, "trees"),
            refused: None,
        }
    }

    fn refuse(&mut self, why: String) {
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.shown_ids.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why.as_str())));
        self.designs.forget();
        self.keyed.clear();
        self.mod_licensed.clear();
        self.mod_licensed_loaded = false;
        self.raw_outputs.clear();
        self.raw_outputs_loaded = false;
        self.refused = Some(why);
    }

    fn sync_line_mods(&mut self, mods: &In<'_>) -> bool {
        if !mods.complete() {
            let was = self.mod_licensed_loaded;
            self.mod_licensed.clear();
            self.mod_licensed_loaded = false;
            return was;
        }
        if !self.mod_licensed_loaded || mods.whole || mods.moved {
            self.mod_licensed.clear();
            for (slot, key) in mods.rows() {
                let flag = mods.number(self.licensed, slot).map(|v| v != 0);
                self.mod_licensed.insert(key, flag);
            }
            self.mod_licensed_loaded = true;
            return true;
        }
        if mods.quiet() {
            return false;
        }
        let mut relevant = false;
        for &(_, key) in mods.deleted() {
            if let Some(prev) = self.mod_licensed.remove(&key)
                && prev != Some(false)
            {
                relevant = true;
            }
        }
        for (slot, key) in mods.touched() {
            let flag = mods.number(self.licensed, slot).map(|v| v != 0);
            let prev = self.mod_licensed.insert(key, flag);
            if prev != Some(flag) && (prev != Some(Some(false)) || flag != Some(false)) {
                relevant = true;
            }
        }
        relevant
    }

    fn sync_outputs(&mut self, mods: &In<'_>) {
        if !mods.complete() {
            self.raw_outputs.clear();
            self.raw_outputs_loaded = false;
            return;
        }
        if !self.raw_outputs_loaded || mods.whole || mods.moved {
            self.raw_outputs.clear();
            self.raw_outputs_loaded = true;
            return;
        }
        if mods.quiet() {
            return;
        }
        for &(_, key) in mods.deleted() {
            self.raw_outputs.remove(&(key as u32));
        }
        for (_, key) in mods.touched() {
            self.raw_outputs.remove(&(key as u32));
        }
    }

    fn output(&mut self, mods: &In<'_>, owner: u32) -> Output {
        if !mods.complete() {
            return Err(Arc::from(mods.refusal(TableId::CountryProductionModifiers)));
        }
        if let Some(cached) = self.raw_outputs.get(&owner) {
            return cached.clone();
        }
        let res = match mods.find(u128::from(owner)) {
            Some(slot) => civilian_output(&self.speed, mods, slot, (self.power, self.trees), "licensee"),
            None => Err(Arc::from("CountryProductionModifiers holds no row for the licensee at this hour, so its civilian factory output is not known")),
        };
        self.raw_outputs.insert(owner, res.clone());
        res
    }

    fn licences(&mut self, at: &Hour<'_>, out: &mut Linked) -> Vec<Licence> {
        let (records, links, mods) = (at.input(RECORDS), at.input(LINKS), at.input(MODIFIERS));
        let mut held = Vec::new();
        for (row, key) in records.rows() {
            let owner = (key >> 32) as u32;
            let giver = records.number(self.giver, row).and_then(|raw| u32::try_from(raw).ok()).and_then(|raw| slot_of(&links, self.link, raw));
            let (Some(from), Some(to)) = (giver, slot_of(&links, self.link, owner)) else {
                out.unplaced += 1;
                continue;
            };
            if from == to {
                continue;
            }
            let parent = records.number(self.parent, row).map_or(0, |raw| raw as u64);
            let equipment = records.u64s(self.equipment, row).and_then(Result::ok).unwrap_or_default();
            let lended = records.number(self.lended, row).unwrap_or(0);
            let pair = out.pairs.entry((to, from, parent)).or_default();
            pair.licences += 1;
            pair.required += records.number(self.required, row).unwrap_or(0);
            pair.paid += lended;
            if lended == 0 {
                add(&mut pair.paid_ic, Ok(0));
            } else {
                let output = self.output(&mods, owner);
                add(&mut pair.paid_ic, output.map(|o| i128::from(lended) * i128::from(o)));
            }
            held.push(Licence { owner, from, to, parent, equipment });
        }
        held
    }

    fn link_lines(&self, at: &Hour<'_>, held: &[Licence], out: &mut Linked) {
        let (lines, mods, links) = (at.input(LINES), at.input(LINE_MODS), at.input(LINKS));
        if !lines.complete() {
            out.unread_lines = Some(Arc::from(lines.refusal(TableId::ProductionLines)));
            return;
        }
        if !mods.complete() {
            out.unread_lines = Some(Arc::from(mods.refusal(TableId::ProductionLineModifiers)));
            return;
        }
        let mut owned: BTreeMap<u32, Vec<&Licence>> = BTreeMap::new();
        for licence in held {
            owned.entry(licence.owner).or_default().push(licence);
        }
        for (row, key) in lines.rows() {
            let Some(country) = lines.number(self.line_country, row).and_then(|raw| u32::try_from(raw).ok()) else { continue };
            let Some(to) = slot_of(&links, self.link, country) else {
                out.unplaced += 1;
                continue;
            };
            let licensed = match mods.find(key) {
                Some(slot) => mods.number(self.licensed, slot).map(|flag| flag != 0),
                None => None,
            };
            let Some(licensed) = licensed else {
                out.partial.entry(to).or_insert_with(|| Arc::from(LINES_UNREAD));
                continue;
            };
            if !licensed {
                continue;
            }
            let variant = lines.number(self.line_variant, row).map_or(0, |raw| raw as u64);
            let speed = i128::from(lines.number(self.line_speed, row).unwrap_or(0));
            let matched: Vec<&&Licence> = owned.get(&country).map(|list| list.iter().filter(|l| l.parent == variant || l.equipment.contains(&variant)).collect()).unwrap_or_default();
            match matched.as_slice() {
                [one] => out.pairs.entry((one.to, one.from, one.parent)).or_default().production += speed,
                many => {
                    let why = if many.is_empty() { Why::None } else { Why::Several };
                    let entry = out.unlinked.entry((to, variant)).or_insert((0, None));
                    entry.0 += speed;
                    entry.1 = Some(match entry.1 {
                        Some(Why::Several) => Why::Several,
                        _ => why,
                    });
                }
            }
        }
    }

    fn production(&self, raw: i128, to: u32, out: &Linked) -> Value {
        if let Some(why) = &out.unread_lines {
            return Value::NotRecorded(reason(why));
        }
        match (ic(raw), out.partial.get(&to)) {
            (Value::Known(v), Some(why)) => Value::partial(v.get(), reason(why), Bound::AtLeast),
            (Value::Zero, Some(why)) => Value::partial(Fixed::ZERO, reason(why), Bound::AtLeast),
            (value, _) => value,
        }
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let mut linked = Linked::default();
        let held = self.licences(at, &mut linked);
        self.link_lines(at, &held, &mut linked);
        let mut next_ids: BTreeSet<Id> = BTreeSet::new();
        let mut keys: Vec<(RowKey, NameKey)> = Vec::new();
        for (&(to, from, design), pair) in &linked.pairs {
            if pair.licences == 0 {
                continue;
            }
            let (named, name_key) = self.designs.design_keyed(at, holders, design);
            let row_key = RowKey::new(format!("{from}>{to}>{design}"));
            let paid_ic = match &pair.paid_ic {
                Some(Ok(raw)) => ic(*raw),
                Some(Err(why)) => Value::NotRecorded(reason(why)),
                None => Value::Zero,
            };
            let cells = vec![
                whole(i64::from(from)),
                whole(i64::from(to)),
                named.name_cell(),
                named.art_cell(),
                whole(pair.licences),
                whole(pair.required),
                whole(pair.paid),
                Cell::Value(paid_ic),
                Cell::Value(self.production(pair.production, to, &linked)),
                Cell::Empty,
            ];
            let id = Id::Licensed { to, from, design };
            keys.push((row_key.clone(), name_key));
            self.shown.set(id, row_key, cells);
            next_ids.insert(id);
        }
        for (&(to, design), &(raw, why)) in &linked.unlinked {
            let (named, name_key) = self.designs.design_keyed(at, holders, design);
            let row_key = RowKey::new(format!("?>{to}>{design}"));
            let said = match why {
                Some(Why::Several) => SEVERAL_LICENCES,
                _ => NO_LICENCE,
            };
            let cells = vec![
                Cell::Empty,
                whole(i64::from(to)),
                named.name_cell(),
                named.art_cell(),
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                Cell::Value(self.production(raw, to, &linked)),
                Cell::Text(Text::new(said).map_or_else(|_| TextValue::NotRecorded(reason(said)), TextValue::Known)),
            ];
            let id = Id::Unlinked { to, design };
            keys.push((row_key.clone(), name_key));
            self.shown.set(id, row_key, cells);
            next_ids.insert(id);
        }
        for id in self.shown_ids.difference(&next_ids) {
            self.shown.remove(*id);
        }
        self.shown_ids = next_ids;
        let kept: std::collections::BTreeSet<&str> = keys.iter().map(|(row, _)| row.as_str()).collect();
        self.keyed.retain(|row| kept.contains(row));
        for (row, key) in keys {
            self.keyed.set(&row, key);
        }
        let unplaced = linked.unplaced;
        let refused = (unplaced > 0).then(|| reason(&format!("{unplaced} licences or licensed lines name a country the recording cannot link at this hour; they are left out")));
        self.shown.populate(Population { refused, unplaced, breakdown: None });
    }
}

impl Fold for Licences {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        let changed = self.designs.changes(at, held);
        let (links, records) = (at.input(LINKS), at.input(RECORDS));
        let why = holders
            .holding()
            .refused()
            .map(str::to_owned)
            .or_else(|| (!records.complete()).then(|| format!("Licences are not recorded at this hour: {}", records.refusal(TableId::ProductionLicenseRecords))))
            .or_else(|| (!links.complete()).then(|| format!("Which country each licence names is not known at this hour: {}", links.refusal(TableId::CountryLinks))));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        let line_mods = at.input(LINE_MODS);
        let mods = at.input(MODIFIERS);
        let lines = at.input(LINES);
        let mod_relevant = self.sync_line_mods(&line_mods);
        self.sync_outputs(&mods);
        let lines_relevant = if !lines.complete() || !line_mods.complete() || lines.whole || lines.moved {
            !lines.quiet() || lines.whole || lines.moved
        } else if lines.quiet() {
            false
        } else {
            lines.deleted().iter().any(|&(_, k)| self.mod_licensed.get(&k) != Some(&Some(false)))
                || lines.touched().into_iter().any(|(_, k)| self.mod_licensed.get(&k) != Some(&Some(false)))
        };
        let other_stirred = [RECORDS, MODIFIERS, LINKS].iter().any(|&i| {
            let input = at.input(i);
            !input.quiet() || input.whole || input.moved
        });
        let stirred = other_stirred || mod_relevant || lines_relevant;
        let was_refused = self.refused.take().is_some();
        if was_refused {
            self.shown.refuse(None);
        } else if !(at.fresh || held || stirred || changed.all || !changed.variants.is_empty()) {
            return;
        }
        self.rebuild(at);
    }

    fn gap(&mut self, why: &str) {
        self.refused = None;
        self.refuse(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.keyed.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.keyed.settle();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.keyed.settle();
        self.shown.settle()
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> Arc<State> {
        self.shown.state()
    }
}
