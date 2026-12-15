use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Instance, ParamSpec, Shape, handover};
use game_model::factories::{Group, Unknown, available, built, top_bar};
use replay_data::rows::TableId;

use crate::factions::link;

pub const ABSENT: &str = "The faction has no member at this hour";
pub const NOT_WHOLE: &str = "A member's factory count does not fit a whole number the game shows";
pub const OVERFLOW: &str = "The faction's total does not fit a number the chart can show";
pub const TERRITORY_MISSING: &str = "The faction's territory was not recorded at this hour: a member's territory, or who belongs to the faction, was not recorded";

pub const FACTORIES: ColumnSpec = ColumnSpec::new("factories", CellKind::Value, "With measure factories, the faction's members' factories under the chosen count, summed over its members at the hour: count free gives each member's built factories less damaged ones and those given away, and for civilian factories less those withheld for consumer goods, contracts, special projects, licences and trade; count built gives every built factory, damaged ones included; count topBar deducts outgoing military and civilian transfers and civilian trade and licence exports from the built total; with measure territory, the faction's territory under the chosen territory measure and rule, as FactionTotals sums it over its members")
    .label("Available Factories")
    .unit("Factories");

pub const MEASURE_PARAM: ParamSpec = ParamSpec {
    name: "measure",
    choices: &["factories", "territory"],
    default: "factories",
    meaning: "What to sum over the faction's members: available factories or territory",
};

pub const COUNT_PARAM: ParamSpec = ParamSpec {
    name: "count",
    choices: &["free", "built", "topBar"],
    default: "free",
    meaning: "With measure factories, which factory count to sum: available (free), built, or the top bar's",
};

pub const TERRITORY_MEASURE_PARAM: ParamSpec = ParamSpec {
    name: "territoryMeasure",
    choices: &["states", "provinces", "victoryPoints", "area"],
    default: "states",
    meaning: "With measure territory, which territorial measure to sum: states, provinces, victory points or map area",
};

pub const RULE_PARAM: ParamSpec = ParamSpec {
    name: "rule",
    choices: &["controlled", "owned"],
    default: "controlled",
    meaning: "With measure territory, which territorial rule to count: controlled or owned",
};

pub static FACTION_STRENGTH: Descriptor = Descriptor {
    name: dataset::factions::STRENGTH,
    version: 3,
    title: "Faction strength",
    shape: Shape::Series,
    key: "The faction's recorded id, named by the faction#id row in wars.faction-names",
    columns: &[FACTORIES],
    cadence: Cadence::Hourly,
    content: false,
    params: &[MEASURE_PARAM, COUNT_PARAM, TERRITORY_MEASURE_PARAM, RULE_PARAM],
    missing: "A faction one of whose members the recording cannot place (no country link or holder) or whose factories are not recorded is not recorded, naming the member; with measure territory, a faction FactionTotals does not give the total for is not recorded, naming why; a faction without members is absent; the hour is dark while FactionMembers, CountryLinks or CountryFactories (with measure territory, FactionTotals) is not complete or who holds each tag is not known",
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
    Free,
    Built,
    TopBar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Measure {
    pub field: Option<&'static str>,
    pub count: Count,
    pub label: &'static str,
    pub unit: &'static str,
}

pub const fn measure(measure: &str, count: &str, territory: &str, rule: &str) -> Measure {
    let owned = matches!(rule.as_bytes(), b"owned");
    let (count, factories) = match count.as_bytes() {
        b"built" => (Count::Built, "Built Factories"),
        b"topBar" => (Count::TopBar, "Top Bar Factories"),
        _ => (Count::Free, "Available Factories"),
    };
    let (field, label, unit) = match (measure.as_bytes(), territory.as_bytes(), owned) {
        (b"territory", b"provinces", false) => ("controlled_provinces", "Provinces Controlled", "Provinces"),
        (b"territory", b"provinces", true) => ("owned_provinces", "Provinces Owned", "Provinces"),
        (b"territory", b"victoryPoints", false) => ("controlled_victory_points", "Victory Points Controlled", "VP"),
        (b"territory", b"victoryPoints", true) => ("owned_victory_points", "Victory Points Owned", "VP"),
        (b"territory", b"area", false) => ("controlled_area", "Map Area Controlled", "Map Cells"),
        (b"territory", b"area", true) => ("owned_area", "Map Area Owned", "Map Cells"),
        (b"territory", _, false) => ("controlled_states", "States Controlled", "States"),
        (b"territory", _, true) => ("owned_states", "States Owned", "States"),
        _ => return Measure { field: None, count, label: factories, unit: "Factories" },
    };
    Measure { field: Some(field), count, label, unit }
}

const TERRITORY_FIELDS: [&str; 8] = [
    "controlled_states", "owned_states", "controlled_provinces", "owned_provinces",
    "controlled_victory_points", "owned_victory_points", "controlled_area", "owned_area",
];

const FIELDS: [&str; 19] = [
    "military_total_raw", "military_damaged_raw", "military_to_overlord", "military_to_others",
    "naval_total_raw", "naval_damaged_raw", "naval_to_overlord", "naval_to_others",
    "civilian_total_raw", "civilian_damaged_raw", "civilian_to_overlord", "civilian_to_others",
    "consumer_goods", "contract_payments", "special_projects", "license_imports", "trade_imports",
    "civilian_license_exports", "civilian_trade_exports",
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &FACTION_STRENGTH,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::FactionMembers, columns: &["faction"], keyed: false },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
        Input { table: TableId::CountryFactories, columns: &FIELDS, keyed: true },
        Input { table: TableId::FactionTotals, columns: &TERRITORY_FIELDS, keyed: false },
    ],
    kind: Kind::Series,
    seed: Seed::HourBefore,
    open: |instance, _| Box::new(FactionStrength::of(instance)),
};

const MEMBERS_AT: usize = 2;
const LINKS_AT: usize = 3;
const FACTORIES_AT: usize = 4;
const TOTALS_AT: usize = 5;

pub fn member_count(count: Count, figures: [Option<i64>; FIELDS.len()]) -> Result<i64, Unknown> {
    let group = |at: usize| Group { total_raw: figures[at], damaged_raw: figures[at + 1], to_overlord: figures[at + 2], to_others: figures[at + 3] };
    let groups = [group(0), group(4), group(8)];
    let summed = |values: [Result<i64, Unknown>; 3]| {
        values.into_iter().try_fold(0i64, |sum, value| sum.checked_add(value?).ok_or(Unknown::NotWhole))
    };
    match count {
        Count::Free => available(groups, [figures[12], figures[13], figures[14], figures[15], figures[16]]),
        Count::Built => summed(groups.map(built)),
        Count::TopBar => summed(top_bar(groups, [figures[17], figures[18]])),
    }
}

pub struct FactionStrength {
    out: SeriesOut,
    holding: Holding,
    faction: usize,
    canonical: usize,
    fields: [usize; FIELDS.len()],
    count: Count,
    territory: Option<usize>,
}

impl Default for FactionStrength {
    fn default() -> Self {
        Self::new()
    }
}

impl FactionStrength {
    pub fn new() -> Self {
        Self {
            out: SeriesOut::new(ABSENT),
            holding: Holding::default(),
            faction: fold::column(TableId::FactionMembers, "faction"),
            canonical: fold::column(TableId::CountryLinks, "canonical_slot"),
            fields: FIELDS.map(|field| fold::column(TableId::CountryFactories, field)),
            count: Count::Free,
            territory: None,
        }
    }

    pub fn of(instance: &Instance) -> Self {
        let param = |spec: &ParamSpec| instance.params.get(spec.name).unwrap_or(spec.default);
        let chosen = measure(param(&MEASURE_PARAM), param(&COUNT_PARAM), param(&TERRITORY_MEASURE_PARAM), param(&RULE_PARAM));
        Self { count: chosen.count, territory: chosen.field.map(|field| fold::column(TableId::FactionTotals, field)), ..Self::new() }
    }

    fn territory(&mut self, at: &Hour<'_>, column: usize) {
        let totals = at.input(TOTALS_AT);
        if !totals.complete() {
            self.out.dark(Dark::Blind(Arc::from(totals.refusal())));
            return;
        }
        let lit = self.out.lit();
        if !lit && totals.quiet() && !totals.moved {
            return;
        }
        let rows = totals.rows();
        let present: BTreeSet<u64> = rows.iter().map(|&(_, key)| key as u64).collect();
        let gone: Vec<u64> = self.out.keys().filter(|key| !present.contains(key)).collect();
        for key in gone {
            self.out.gone(key);
        }
        for (row, key) in rows {
            self.out.set(key as u64, match totals.number(column, row) {
                Some(value) => Reading::Value(value),
                None => Reading::Missing(Arc::from(TERRITORY_MISSING)),
            });
        }
    }

    fn member(&self, links: &In<'_>, factories: &In<'_>, raw: u32) -> Result<i64, String> {
        let slot = link(links, self.canonical, raw).ok_or_else(|| format!("A member (country {raw}) is not linked to a recorded country at this hour"))?;
        let tag = match self.holding.holder(slot) {
            Some(fold::Holder::One { tag, .. }) => tag.to_owned(),
            Some(fold::Holder::Many(tags)) => tags.join(" and "),
            None => return Err(format!("A member (slot {slot}) is not present at this hour")),
        };
        let row = self.holding.ids_of_slot(slot).find_map(|id| factories.find(u128::from(id))).ok_or_else(|| format!("A member's value ({tag}) is not recorded at this hour"))?;
        member_count(self.count, self.fields.map(|field| factories.number(field, row))).map_err(|unknown| match unknown {
            Unknown::NotRecorded => format!("A member's value ({tag}) is not recorded at this hour"),
            Unknown::NotWhole => NOT_WHOLE.to_owned(),
        })
    }

    fn totals(&self, members: &In<'_>, links: &In<'_>, factories: &In<'_>) -> BTreeMap<u64, Result<i64, String>> {
        let mut totals: BTreeMap<u64, Result<i64, String>> = BTreeMap::new();
        for (row, raw) in members.rows() {
            let Some(faction) = members.number(self.faction, row).map(|id| id as u64).filter(|&id| id != 0) else { continue };
            let total = totals.entry(faction).or_insert(Ok(0));
            let Ok(sum) = total else { continue };
            *total = self.member(links, factories, raw as u32).and_then(|value| sum.checked_add(value).ok_or_else(|| OVERFLOW.to_owned()));
        }
        totals
    }
}

impl Stream for FactionStrength {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        if let Some(column) = self.territory {
            self.territory(at, column);
            return;
        }
        let holders = (at.input(0), at.input(1));
        self.holding.update(&holders.0, &holders.1);
        let (members, links, factories) = (at.input(MEMBERS_AT), at.input(LINKS_AT), at.input(FACTORIES_AT));
        let inputs = [&members, &links, &factories];
        if let Some(table) = inputs.iter().find(|table| !table.complete()) {
            self.out.dark(Dark::Blind(Arc::from(table.refusal())));
            return;
        }
        if let Some(why) = self.holding.refused() {
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        let lit = self.out.lit();
        let quiet = inputs.iter().all(|table| table.quiet() && !table.moved) && holders.0.quiet() && !holders.0.whole;
        if quiet && !lit {
            return;
        }
        let totals = self.totals(&members, &links, &factories);
        let present: BTreeSet<u64> = totals.keys().copied().collect();
        let gone: Vec<u64> = self.out.keys().filter(|key| !present.contains(key)).collect();
        for key in gone {
            self.out.gone(key);
        }
        for (faction, total) in totals {
            self.out.set(faction, match total {
                Ok(value) => Reading::Value(value),
                Err(why) => Reading::Missing(Arc::from(why)),
            });
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.holding = Holding::default();
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::SERIES, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SERIES])?;
        self.out.import(handover::SERIES, records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::SERIES, out)
    }

    fn next_wake(&self) -> Option<i32> {
        None
    }
}
