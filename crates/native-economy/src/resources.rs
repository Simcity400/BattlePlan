use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, PAINT, Shape, Shown, State};
use game_model::resources::{ResourceRow, Screen, screen};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, NumberFormat, Value};

use crate::resource_defs::ResourceDefs;

pub const COL_SLOT: &str = "slot";
pub const COL_RESOURCE: &str = "resource";
pub const COL_PRODUCED: &str = "produced";
pub const COL_IMPORTED: &str = "imported";
pub const COL_EXPORTED: &str = "exported";
pub const COL_PROJECTS: &str = "special-projects";
pub const COL_PRODUCTION: &str = "production";
pub const COL_NET: &str = "net";
pub const FIGURES: [(&str, &str); 6] = [
    (COL_PRODUCED, "Produced"),
    (COL_IMPORTED, "Imported"),
    (COL_EXPORTED, "Exported"),
    (COL_PROJECTS, "Special Projects"),
    (COL_PRODUCTION, "Production"),
    (COL_NET, "Net"),
];

const OPERAND_MISSING: &str = "A recorded resource balance operand was not recorded at this hour";

pub static RESOURCES: Descriptor = Descriptor {
    name: "economy.resources",
    version: 1,
    title: "Resource balance",
    shape: Shape::Table,
    key: "r:<id> for a recorded resource's metadata row (name, paint, icon), or <slot>/<id> for one country slot's daily balance of that resource",
    columns: &[
        ColumnSpec::new(COL_SLOT, CellKind::Value, "The country's canonical holder slot on a balance row, matching the #slot suffix in world.countries; empty on a resource metadata row").label("Country"),
        ColumnSpec::new(COL_RESOURCE, CellKind::Value, "The resource's recorded numeric id (ResourceDefinitions.id)").label("Resource"),
        ColumnSpec::new(NAME.key, CellKind::Text, "The resource's localised name from the recording's own content on a metadata row, or not recorded with why; empty on a balance row").label("Name"),
        ColumnSpec::new(PAINT.key, CellKind::Paint, "The resource's series paint derived from its recorded id on a metadata row; empty on a balance row").label("Paint"),
        ColumnSpec::new(ART.key, CellKind::Art, "The resource's icon handle on a metadata row, resolved from the current installation when drawn; empty when unspelled or on a balance row").label("Icon"),
        ColumnSpec::new(COL_PRODUCED, CellKind::Value, "Whole units a day the game's trade screen shows as produced: CountryResources.produced rounded half away from zero, plus the resource's rounded adjustment while the country's adjustments over every resource add up above zero").label("Produced").unit("Units Per Day"),
        ColumnSpec::new(COL_IMPORTED, CellKind::Value, "Whole units a day imported: CountryResources.imported rounded half away from zero, as the trade screen shows it").label("Imported").unit("Units Per Day"),
        ColumnSpec::new(COL_EXPORTED, CellKind::Value, "Signed whole units a day exported, as the trade screen shows it: minus CountryResources.to_export rounded half away from zero, plus the resource's rounded adjustment while the country's adjustments over every resource add up below zero").label("Exported").unit("Units Per Day"),
        ColumnSpec::new(COL_PROJECTS, CellKind::Value, "Signed whole units a day the trade screen shows for special projects: CountryResources.special_total minus used, rounded half away from zero").label("Special Projects").unit("Units Per Day"),
        ColumnSpec::new(COL_PRODUCTION, CellKind::Value, "Signed whole units a day production lines take, as the trade screen shows it: CountryResources.production_demand rounded half away from zero").label("Production").unit("Units Per Day"),
        ColumnSpec::new(COL_NET, CellKind::Value, "Signed whole units a day the game shows as the resource's balance: special_total plus production_demand rounded half away from zero as one figure, so it can differ by rounding from the sum of the other figures, as on the game's own screen").label("Net").unit("Units Per Day"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, ResourceDefinitions or CountryResources is not complete; a resource without a recorded spelling or localisation keeps its reason; a figure whose recorded operands are absent is not recorded, never zero, and Produced and Exported are not recorded while any of the country's adjustments is absent; rows for an unheld country id or an undefined resource are withheld and counted",
};

const RESOURCE_FIELDS: [&str; 7] = ["produced", "adjustment", "imported", "used", "special_total", "production_demand", "to_export"];

const INPUTS: [Input; 5] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::ResourceDefinitions, columns: &["token"], keyed: false },
    Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    Input { table: TableId::CountryResources, columns: &RESOURCE_FIELDS, keyed: false },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &RESOURCES,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| fold::lent(Resources::new(facts), facts, DATASET.inputs),
};

const DEFS_AT: usize = 2;
const TOKENS_AT: usize = 3;
const RES_AT: usize = 4;

type RawReading = [Option<i64>; 7];

fn table_columns() -> Vec<Column> {
    let mut columns = vec![
        Column::new(COL_SLOT, "Country").format(Format::Integer),
        Column::new(COL_RESOURCE, "Resource").format(Format::Integer),
        Column::new(NAME.key, "Name"),
        Column::new(PAINT.key, "Paint"),
        Column::new(ART.key, "Icon"),
    ];
    columns.extend(FIGURES.iter().map(|&(key, label)| Column::new(key, label).format(Format::Number(NumberFormat::new(0).signed()))));
    columns
}

fn meta_key(id: u32) -> u64 {
    (u64::from(u32::MAX) << 32) | u64::from(id)
}

fn balance_key(slot: u32, id: u32) -> u64 {
    (u64::from(slot) << 32) | u64::from(id)
}

fn adjustment_total(map: &BTreeMap<u32, RawReading>) -> Option<i128> {
    map.values().try_fold(0i128, |sum, raw| Some(sum + i128::from(raw[1]?)))
}

fn figures(raw: RawReading, adjustments: Option<i128>) -> [Value; 6] {
    let [produced, adjustment, imported, used, special_total, production_demand, to_export] = raw;
    let shown = screen(
        ResourceRow {
            produced: produced.unwrap_or(0),
            adjustment: adjustment.unwrap_or(0),
            imported: imported.unwrap_or(0),
            used: used.unwrap_or(0),
            special_total: special_total.unwrap_or(0),
            production_demand: production_demand.unwrap_or(0),
            to_export: to_export.unwrap_or(0),
        },
        adjustments.unwrap_or(0),
    );
    let adjusted = adjustment.is_some() && adjustments.is_some();
    let whole = |recorded: bool, figure: fn(&Screen) -> i64| {
        if recorded { Value::known(Fixed::integer(i128::from(figure(&shown)))) } else { Value::NotRecorded(reason(OPERAND_MISSING)) }
    };
    [
        whole(produced.is_some() && adjusted, |s| s.produced),
        whole(imported.is_some(), |s| s.imported),
        whole(to_export.is_some() && adjusted, |s| s.exported),
        whole(used.is_some() && special_total.is_some(), |s| s.special_projects),
        whole(production_demand.is_some(), |s| s.production),
        whole(special_total.is_some() && production_demand.is_some(), |s| s.net),
    ]
}

fn balance_cells(slot: u32, id: u32, raw: RawReading, adjustments: Option<i128>) -> Vec<Cell> {
    let mut cells = vec![count(Some(i64::from(slot)), None, None), count(Some(i64::from(id)), None, None), Cell::Empty, Cell::Empty, Cell::Empty];
    cells.extend(figures(raw, adjustments).map(Cell::Value));
    cells
}

pub struct Resources {
    shown: Shown<u64>,
    names: Arc<Names>,
    fields: [usize; 7],
    defs: ResourceDefs,
    by_country: BTreeMap<u32, BTreeMap<u32, RawReading>>,
    res_complete: bool,
    keys: BTreeSet<u64>,
    refused: Option<String>,
    seen_holding: u64,
}

impl Resources {
    pub fn new(facts: &Facts) -> Self {
        Self {
            shown: Shown::new(table_columns()),
            names: Arc::clone(&facts.names),
            fields: RESOURCE_FIELDS.map(|name| fold::column(TableId::CountryResources, name)),
            defs: ResourceDefs::new(),
            by_country: BTreeMap::new(),
            res_complete: false,
            keys: BTreeSet::new(),
            refused: None,
            seen_holding: u64::MAX,
        }
    }

    fn read(&self, res_in: &In<'_>, slot: u32) -> RawReading {
        self.fields.map(|col| res_in.number(col, slot))
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.keys.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = Some(why.to_string());
    }

    fn update_resources(&mut self, res_in: &In<'_>, touched_countries: &mut BTreeSet<u32>) -> (bool, bool) {
        if !res_in.complete() {
            let changed = self.res_complete;
            self.by_country.clear();
            self.res_complete = false;
            return (changed, false);
        }
        if res_in.whole || res_in.moved || !self.res_complete {
            self.by_country.clear();
            for (slot, key) in res_in.rows() {
                let country = (key >> 32) as u32;
                let res_id = key as u32;
                let reading = self.read(res_in, slot);
                self.by_country.entry(country).or_default().insert(res_id, reading);
            }
            self.res_complete = true;
            return (true, true);
        }
        if res_in.quiet() {
            return (false, false);
        }
        let mut changed = false;
        for &(_, key) in res_in.deleted() {
            let country = (key >> 32) as u32;
            let res_id = key as u32;
            if let Some(map) = self.by_country.get_mut(&country)
                && map.remove(&res_id).is_some()
            {
                if map.is_empty() {
                    self.by_country.remove(&country);
                }
                touched_countries.insert(country);
                changed = true;
            }
        }
        for (slot, key) in res_in.touched() {
            let country = (key >> 32) as u32;
            let res_id = key as u32;
            let reading = self.read(res_in, slot);
            let prev = self.by_country.entry(country).or_default().insert(res_id, reading);
            if prev != Some(reading) {
                touched_countries.insert(country);
                changed = true;
            }
        }
        (changed, false)
    }

    fn population(&self, holding: &dataset::fold::Holding) -> Population {
        let mut undefined: u32 = 0;
        let mut unheld: u32 = 0;
        for (&country, map) in &self.by_country {
            if holding.slots_of_id(country).next().is_none() {
                unheld = unheld.saturating_add(u32::try_from(map.len()).unwrap_or(u32::MAX));
                continue;
            }
            for &res_id in map.keys() {
                if !self.defs.contains(res_id) {
                    undefined = undefined.saturating_add(1);
                }
            }
        }
        let unplaced = undefined.saturating_add(unheld);
        let refused = if undefined > 0 {
            Some(reason(&format!("{undefined} recorded rows name a resource the recorded definitions do not; they are left out")))
        } else {
            holding.unresolved().map(|why| reason(&why))
        };
        Population { refused, unplaced, breakdown: None }
    }
}

impl Fold for Resources {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let holders_changed = holding.version() != self.seen_holding || held.whole();
        self.seen_holding = holding.version();

        let defs_in = at.input(DEFS_AT);
        let tokens_in = at.input(TOKENS_AT);
        let res_in = at.input(RES_AT);

        let defs_changed = self.defs.update(&defs_in, &tokens_in);
        let mut touched_countries = BTreeSet::new();
        let (res_changed, res_whole) = self.update_resources(&res_in, &mut touched_countries);

        let why = holding
            .refused()
            .cloned()
            .or_else(|| (!defs_in.complete()).then(|| defs_in.refused("Resources are")))
            .or_else(|| (!res_in.complete()).then(|| res_in.refused("Resources are")));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }

        let was_refused = self.refused.is_some();
        if was_refused {
            self.shown.refuse(None);
            self.refused = None;
        } else if !holders_changed && !defs_changed && !res_changed {
            return;
        }

        if holders_changed || defs_changed || res_whole || was_refused {
            let resolved = self.defs.resolved(&tokens_in, &self.names);
            let mut next_keys: BTreeSet<u64> = BTreeSet::new();

            for (&id, res) in &resolved {
                let key = meta_key(id);
                next_keys.insert(key);
                let mut cells = vec![
                    Cell::Empty,
                    count(Some(i64::from(id)), None, None),
                    Cell::Text(res.name.clone()),
                    Cell::Paint(res.paint()),
                    res.art().map_or(Cell::Empty, Cell::Art),
                ];
                cells.extend(FIGURES.map(|_| Cell::Empty));
                self.shown.set(key, RowKey::new(format!("r:{id}")), cells);
            }

            let mut slots: Vec<u32> = held.slots().collect();
            slots.sort_unstable();
            for slot in slots {
                let Some(map) = holding.ids_of_slot(slot).find_map(|id| self.by_country.get(&id)) else { continue };
                let adjustments = adjustment_total(map);
                for (&res_id, &raw) in map {
                    if !resolved.contains_key(&res_id) {
                        continue;
                    }
                    let key = balance_key(slot, res_id);
                    next_keys.insert(key);
                    self.shown.set(key, RowKey::new(format!("{slot}/{res_id}")), balance_cells(slot, res_id, raw, adjustments));
                }
            }

            for &old in self.keys.difference(&next_keys) {
                self.shown.remove(old);
            }
            self.keys = next_keys;
        } else {
            let mut dirty_slots: BTreeSet<u32> = BTreeSet::new();
            for country in touched_countries {
                dirty_slots.extend(holding.slots_of_id(country));
            }
            let defined_ids: Vec<u32> = self.keys.iter().filter(|&&k| (k >> 32) as u32 == u32::MAX).map(|&k| k as u32).collect();
            for slot in dirty_slots {
                let active = holding.ids_of_slot(slot).find_map(|id| self.by_country.get(&id));
                let adjustments = active.and_then(adjustment_total);
                for &res_id in &defined_ids {
                    let key = balance_key(slot, res_id);
                    if let Some(&raw) = active.and_then(|map| map.get(&res_id)) {
                        self.shown.set(key, RowKey::new(format!("{slot}/{res_id}")), balance_cells(slot, res_id, raw, adjustments));
                        self.keys.insert(key);
                    } else if self.keys.remove(&key) {
                        self.shown.remove(key);
                    }
                }
            }
        }

        self.shown.populate(self.population(holding));
    }

    fn gap(&mut self, why: &str) {
        self.defs.forget();
        self.by_country.clear();
        self.res_complete = false;
        self.seen_holding = u64::MAX;
        self.refused = None;
        self.refuse(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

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

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }

    fn pure_snapshot(&self) -> bool {
        true
    }

    fn direct_snapshot(&self) -> bool {
        true
    }
}
