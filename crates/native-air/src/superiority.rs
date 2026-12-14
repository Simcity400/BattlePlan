use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, Hour, In, Input, Seed, Stored};
use dataset::level::RECORDED;
use dataset::rows::{Population, count, label, reason};
use dataset::sided::{self, Measure};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use game_model::air_superiority::view_share;
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, NumberFormat, TextValue, Value};

use crate::missions::region_name;

pub const COL_VIEWER: &str = "viewer";
pub const COL_REGION: &str = "region";
pub const COL_NAME: &str = "name";
pub const COL_FRIENDLY: &str = "friendly";
pub const COL_ENEMY: &str = "enemy";
pub const COL_SHARE: &str = "share";

pub const ABSENT: &str = "Air superiority was not recorded for this country in this region at this hour";
pub const NEGATIVE_SCORE: &str = "The recorded air superiority score is negative, so it is not shown as a score";
pub const SCORE_MISSING: &str = "The air superiority score was not recorded at this hour";
pub const SHARED_SLOT: &str = "This country has more than one air superiority score in this region at this hour, so which is its own is not known";
pub const UNSCALED: &str = "This air superiority score is too large to show";
const NO_ACTIVITY: &str = "No air activity";
const UNPLACED_WHY: &str = "Some air superiority scores could not be placed on a country at this hour";

pub static SUPERIORITY: Descriptor = Descriptor {
    name: "air.superiority",
    version: 3,
    title: "Air superiority by region",
    shape: Shape::Table,
    key: "The country's canonical holder slot and the strategic region's recorded id (slot>region), one row per region where the country's friendly or enemy air superiority score is not zero; the companion series is keyed by (slot << 32) | (measure << 29) | region (dataset::sided; region ids below 2^29, as the game indexes its region table by id) and holds, for measure 0, the friendly share in basis points (0..=10000), for 1 the friendly score and for 2 the enemy score in hundred-thousandths",
    columns: &[
        ColumnSpec::new(COL_VIEWER, CellKind::Value, "The country's canonical holder slot (matching #slot in world.countries)").label("Country"),
        ColumnSpec::new(COL_REGION, CellKind::Value, "The strategic region's recorded id").label("Region ID"),
        ColumnSpec::new(COL_NAME, CellKind::Text, "The strategic region's localised name from the recording's strategic region definitions, or Region <id> as partial with why").label("Region"),
        ColumnSpec::new(COL_FRIENDLY, CellKind::Value, "The air superiority score of the country and its friends in the region, as the game reads it for this country (hundred-thousandths)").label("Friendly Score").unit("Air Score").decimals(5),
        ColumnSpec::new(COL_ENEMY, CellKind::Value, "The air superiority score of the country's enemies in the region, as the game reads it for this country (hundred-thousandths)").label("Enemy Score").unit("Air Score").decimals(5),
        ColumnSpec::new(COL_SHARE, CellKind::Value, "The friendly share of total air superiority in the region in percent (0..=100%), rounded half up in basis points").label("Friendly Share").unit("%").decimals(2),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while RaidAirScores or CountryLinks is not complete; a negative score is not recorded by name; a region where more than one link id of one country holds scores marks both scores and share not recorded by name; scores of a country id with no CountryLinks row are counted as unplaced; region names fall back to Region <id> as partial with why",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &SUPERIORITY,
    inputs: &[
        Input { table: TableId::RaidAirScores, columns: &["friendly", "enemy"], keyed: false },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: true,
    open: |_, facts| Box::new(AirSuperiority::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions))),
};

const SCORES_AT: usize = 0;
const LINKS_AT: usize = 1;

pub const fn row_id(slot: u32, region: u32) -> u64 {
    ((slot as u64) << 32) | (region as u64)
}

pub const fn split_row_id(id: u64) -> (u32, u32) {
    ((id >> 32) as u32, id as u32)
}

pub fn table_columns() -> Vec<Column> {
    SUPERIORITY
        .columns
        .iter()
        .map(|c| match c.key {
            COL_NAME => Column::new(c.key, c.label),
            COL_SHARE => Column::new(c.key, c.label).format(Format::RecordedPercent(widget_data::format::DEFAULT_PERCENT_DECIMALS)),
            COL_FRIENDLY | COL_ENEMY => Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(2))),
            _ => Column::new(c.key, c.label).format(Format::Integer),
        })
        .collect()
}

type Score = (Option<i64>, Option<i64>);

fn active((friendly, enemy): Score) -> bool {
    friendly != Some(0) || enemy != Some(0)
}

fn score_cell(value: Option<i64>) -> Cell {
    Cell::Value(match value {
        Some(raw) if raw < 0 => Value::NotRecorded(reason(NEGATIVE_SCORE)),
        Some(raw) => Fixed::from_i64(raw, 5).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
        None => Value::NotRecorded(reason(SCORE_MISSING)),
    })
}

fn score_reading(value: Option<i64>) -> Reading {
    match value {
        Some(raw) if raw < 0 => Reading::Missing(Arc::from(NEGATIVE_SCORE)),
        Some(raw) => Reading::Value(raw),
        None => Reading::Missing(Arc::from(SCORE_MISSING)),
    }
}

fn main_of(key: u64) -> u64 {
    let (slot, region, _) = sided::split(key);
    row_id(slot, region)
}

enum ShareState {
    Absent,
    Known(i32),
    Missing(&'static str),
}

fn share_of(readings: &[Score]) -> ShareState {
    match readings {
        [] => ShareState::Absent,
        [(friendly, enemy)] => match (*friendly, *enemy) {
            (Some(f), Some(e)) if f < 0 || e < 0 => ShareState::Missing(NEGATIVE_SCORE),
            (Some(f), Some(e)) => match view_share(f, e) {
                Some(bps) => ShareState::Known(bps),
                None => ShareState::Absent,
            },
            _ => ShareState::Missing(SCORE_MISSING),
        },
        _ => ShareState::Missing(SHARED_SLOT),
    }
}

fn share_cell(state: &ShareState) -> Cell {
    Cell::Value(match *state {
        ShareState::Absent => Value::NotApplicable(label(NO_ACTIVITY)),
        ShareState::Known(bps) => Fixed::from_i64(i64::from(bps), 2).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
        ShareState::Missing(why) => Value::NotRecorded(reason(why)),
    })
}

pub struct AirSuperiority {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    region_names: HashMap<u32, TextValue>,
    shown: Shown<u64>,
    series: SeriesOut,
    friendly: usize,
    enemy: usize,
    link_slot: usize,
    scores: BTreeMap<(u32, u32), Score>,
    links: HashMap<u32, u32>,
    groups: BTreeMap<u64, BTreeSet<u32>>,
    unlinked: BTreeSet<(u32, u32)>,
    stale: bool,
    refused: bool,
}

impl AirSuperiority {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            names,
            definitions,
            region_names: HashMap::new(),
            shown: Shown::new(table_columns()),
            series: SeriesOut::new(ABSENT),
            friendly: fold::column(TableId::RaidAirScores, "friendly"),
            enemy: fold::column(TableId::RaidAirScores, "enemy"),
            link_slot: fold::column(TableId::CountryLinks, "canonical_slot"),
            scores: BTreeMap::new(),
            links: HashMap::new(),
            groups: BTreeMap::new(),
            unlinked: BTreeSet::new(),
            stale: true,
            refused: false,
        }
    }

    fn region_name_for(&mut self, region: u32) -> TextValue {
        if let Some(cached) = self.region_names.get(&region) {
            return cached.clone();
        }
        let resolved = region_name(region, &self.names, &self.definitions);
        self.region_names.insert(region, resolved.clone());
        resolved
    }

    fn read(&self, input: &In<'_>, slot: u32) -> Score {
        (input.number(self.friendly, slot), input.number(self.enemy, slot))
    }

    fn place(&mut self, key: (u32, u32)) -> Option<u64> {
        match self.links.get(&key.0) {
            Some(&slot) => {
                let id = row_id(slot, key.1);
                self.groups.entry(id).or_default().insert(key.0);
                Some(id)
            }
            None => {
                self.unlinked.insert(key);
                None
            }
        }
    }

    fn unplace(&mut self, key: (u32, u32)) -> Option<u64> {
        if self.unlinked.remove(&key) {
            return None;
        }
        let id = row_id(*self.links.get(&key.0)?, key.1);
        if let Some(raws) = self.groups.get_mut(&id) {
            raws.remove(&key.0);
            if raws.is_empty() {
                self.groups.remove(&id);
            }
        }
        Some(id)
    }

    fn regroup(&mut self) {
        self.groups.clear();
        self.unlinked.clear();
        let keys: Vec<(u32, u32)> = self.scores.keys().copied().collect();
        for key in keys {
            self.place(key);
        }
    }

    fn read_links(&self, input: &In<'_>) -> HashMap<u32, u32> {
        let mut links = HashMap::with_capacity(self.links.len());
        for (slot, key) in input.rows() {
            if let Some(canonical) = input.number(self.link_slot, slot).and_then(|v| u32::try_from(v).ok()) {
                links.insert(key as u32, canonical);
            }
        }
        links
    }

    fn update_links(&mut self, input: &In<'_>) -> bool {
        if self.stale || input.whole || input.moved {
            let next = self.read_links(input);
            let changed = next != self.links;
            self.links = next;
            return changed;
        }
        let mut changed = false;
        for &(_, key) in input.deleted() {
            changed |= self.links.remove(&(key as u32)).is_some();
        }
        for (slot, key) in input.touched() {
            let id = key as u32;
            match input.number(self.link_slot, slot).and_then(|v| u32::try_from(v).ok()) {
                Some(canonical) => changed |= self.links.insert(id, canonical) != Some(canonical),
                None => changed |= self.links.remove(&id).is_some(),
            }
        }
        changed
    }

    fn active_readings(&self, id: u64) -> Vec<Score> {
        let (_, region) = split_row_id(id);
        self.groups
            .get(&id)
            .into_iter()
            .flatten()
            .filter_map(|&raw| self.scores.get(&(raw, region)).copied())
            .filter(|&score| active(score))
            .collect()
    }

    fn emit(&mut self, id: u64) {
        let (slot, region) = split_row_id(id);
        let readings = self.active_readings(id);
        let share = share_of(&readings);
        let (friendly, enemy) = match readings.as_slice() {
            [] => {
                self.shown.remove(id);
                return;
            }
            [(friendly, enemy)] => (score_cell(*friendly), score_cell(*enemy)),
            _ => {
                let shared = Cell::Value(Value::NotRecorded(reason(SHARED_SLOT)));
                (shared.clone(), shared)
            }
        };
        let name = Cell::Text(self.region_name_for(region));
        let cells = vec![
            count(Some(i64::from(slot)), None, None),
            count(Some(i64::from(region)), None, None),
            name,
            friendly,
            enemy,
            share_cell(&share),
        ];
        self.shown.set(id, RowKey::new(format!("{slot}>{region}")), cells);
    }

    fn write_series_key(&mut self, id: u64) {
        if id == RECORDED {
            return;
        }
        let (slot, region) = split_row_id(id);
        let (Some(main), Some(friendly), Some(enemy)) = (sided::key(slot, region, Measure::Main), sided::key(slot, region, Measure::Friendly), sided::key(slot, region, Measure::Enemy)) else { return };
        let readings = self.active_readings(id);
        match share_of(&readings) {
            ShareState::Absent => self.series.gone(main),
            ShareState::Known(bps) => self.series.set(main, Reading::Value(i64::from(bps))),
            ShareState::Missing(why) => self.series.set(main, Reading::Missing(Arc::from(why))),
        }
        match readings.as_slice() {
            [] => {
                self.series.gone(friendly);
                self.series.gone(enemy);
            }
            [(f, e)] => {
                self.series.set(friendly, score_reading(*f));
                self.series.set(enemy, score_reading(*e));
            }
            _ => {
                self.series.set(friendly, Reading::Missing(Arc::from(SHARED_SLOT)));
                self.series.set(enemy, Reading::Missing(Arc::from(SHARED_SLOT)));
            }
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.refused && self.shown.missing() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }
}

impl Fold for AirSuperiority {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        let scores = at.input(SCORES_AT);
        let links = at.input(LINKS_AT);

        let why = if !scores.complete() {
            Some(scores.refused("Air superiority is"))
        } else if !links.complete() {
            Some(widget_data::missing::Missing::from("Air superiority scores cannot be placed on countries at this hour"))
        } else {
            None
        };
        if let Some(why) = why {
            self.scores.clear();
            self.links.clear();
            self.groups.clear();
            self.unlinked.clear();
            self.stale = true;
            self.series.dark(Dark::Blind(Arc::from(why.as_str())));
            self.refuse(why);
            return;
        }

        let links_changed = self.update_links(&links);
        let mut all = self.stale || self.refused || scores.whole || scores.moved || links_changed;
        let mut touched: BTreeSet<u64> = BTreeSet::new();
        let mut unlinked_moved = false;
        if self.stale || scores.whole || scores.moved {
            self.scores = scores.rows().into_iter().map(|(slot, key)| (((key >> 32) as u32, key as u32), self.read(&scores, slot))).collect();
            self.regroup();
        } else {
            if links_changed {
                self.regroup();
            }
            for &(_, key) in scores.deleted() {
                let key = ((key >> 32) as u32, key as u32);
                if self.scores.remove(&key).is_some() {
                    match self.unplace(key) {
                        Some(id) => {
                            touched.insert(id);
                        }
                        None => unlinked_moved = true,
                    }
                }
            }
            for (slot, key) in scores.touched() {
                let key = ((key >> 32) as u32, key as u32);
                let next = self.read(&scores, slot);
                let placed = match self.scores.insert(key, next) {
                    Some(previous) if previous == next => continue,
                    Some(_) => self.links.get(&key.0).map(|&canonical| row_id(canonical, key.1)),
                    None => self.place(key),
                };
                match placed {
                    Some(id) => {
                        touched.insert(id);
                    }
                    None => unlinked_moved = true,
                }
            }
        }
        self.stale = false;

        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            all = true;
        }

        let lit = self.series.lit();
        if all {
            touched.extend(self.shown.ids());
            touched.extend(self.groups.keys().copied());
        } else if touched.is_empty() && !unlinked_moved && !lit {
            return;
        }
        for &id in &touched {
            self.emit(id);
        }
        if lit || all {
            let live: BTreeSet<u64> = self.groups.keys().copied().filter(|&k| k != RECORDED).collect();
            let stale: Vec<u64> = self.series.keys().filter(|&k| !live.contains(&main_of(k))).collect();
            for key in stale {
                self.series.gone(key);
            }
            for key in live {
                self.write_series_key(key);
            }
        } else {
            for id in touched {
                self.write_series_key(id);
            }
        }
        let unplaced = self.unlinked.iter().filter(|key| self.scores.get(key).is_some_and(|&score| active(score))).count();
        let unplaced = u32::try_from(unplaced).unwrap_or(u32::MAX);
        self.shown.populate(Population { refused: (unplaced > 0).then(|| reason(UNPLACED_WHY)), unplaced, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        let names = Arc::clone(&self.names);
        let definitions = Arc::clone(&self.definitions);
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = Self::new(names, definitions);
        shown.clear();
        shown.populate(Population::default());
        shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.shown = shown;
        self.refused = true;
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        let mut series = std::mem::replace(&mut self.series, SeriesOut::new(ABSENT));
        self.gap(why);
        series.begin(hour);
        series.dark(Dark::Gap(Arc::from(why)));
        self.series = series;
    }

    fn series(&mut self) -> Option<&mut SeriesOut> {
        Some(&mut self.series)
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
}
