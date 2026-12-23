use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, Hour, In, Input, Seed, Stored};
use dataset::rows::reason;
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown};
use replay_data::rows::TableId;
use views::common::COUNTRY;
use views::lanes::{self, Code, LanesLook, Swatch, Tiles};
use views::{Beside, Choices, Choose, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Side, Slice, Stepping, Unset, View};
use widget_models::heat::Ramp;

use crate::territory_breakdown::TERRITORY_REGIONS;
use widget_data::model::{Cell, Column, RowKey, Valid};
use widget_data::{Bound, Fixed, Format, Text, TextValue, Value};
use widget_models::heat::LanesModel;

pub const CLEAR: i64 = 0;
pub(crate) const ARCTIC_WATER: i64 = 1;
pub(crate) const LIGHT_RAIN: i64 = 2;
pub const SNOW: i64 = 3;
pub(crate) const HEAVY_RAIN: i64 = 4;
pub(crate) const SANDSTORM: i64 = 5;
pub const BLIZZARD: i64 = 6;

pub(crate) const COL_CONDITION: &str = "condition";
pub const ABSENT: &str = "Weather was not recorded for this region at this hour";
pub(crate) const FLAGS_MISSING: &str = "The region's weather condition flags were not recorded at this hour";
pub(crate) const REGION_MISSING: &str = "This region is not in the recording's game content";

pub const REGION_NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The strategic region's localised name from the recording's strategic region definitions, or Region <id> as partial naming why").label("Region");
pub(crate) const UNUSED_PAINT: ColumnSpec = ColumnSpec::new("paint", CellKind::Paint, "Not used by this dataset: always empty, as a strategic region has no recorded colour").label("Colour");
pub(crate) const UNUSED_ART: ColumnSpec = ColumnSpec::new("art", CellKind::Art, "Not used by this dataset: always empty, as a strategic region has no recorded flag").label("Art");

pub(crate) const CONDITION: ColumnSpec = ColumnSpec::new(COL_CONDITION, CellKind::Value, "Dominant recorded weather condition in the strategic region (0 clear, 1 arctic water, 2 light rain, 3 snow, 4 heavy rain, 5 sandstorm, 6 blizzard)").label("Condition");

pub static WEATHER: Descriptor = Descriptor {
    name: "world.weather",
    version: 2,
    title: "Weather by strategic region",
    shape: Shape::Table,
    key: "One row per strategic region in WeatherRegions, keyed #<region id>, with its localised region name and dominant weather condition; its companion series is keyed by region id and holds the condition code",
    columns: &[REGION_NAME, UNUSED_PAINT, UNUSED_ART, CONDITION],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while WeatherRegions is not complete; a region missing any condition flag marks its condition not recorded; region 0, the game's empty region, is no row while the recorded strategic region definitions define no region 0; a region absent from recorded strategic region definitions or localisation shows Region <id> as partial naming why",
};

const WEATHER_FIELDS: [&str; 6] = ["light_rain", "heavy_rain", "snow", "blizzard", "sandstorm", "arctic_water"];

pub static DATASET: Dataset = Dataset {
    descriptor: &WEATHER,
    inputs: &[Input { table: TableId::WeatherRegions, columns: &WEATHER_FIELDS, keyed: false }],
    stored: Stored::Nothing,
    seed: Seed::HourBefore,
    series: true,
    open: |_, facts| Box::new(RegionalWeather::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions), facts.show_hidden)),
};

fn table_columns() -> Vec<Column> {
    vec![
        Column::new(dataset::NAME.key, "Region"),
        Column::new(dataset::PAINT.key, dataset::PAINT.label),
        Column::new(dataset::ART.key, dataset::ART.label),
        Column::new(CONDITION.key, CONDITION.label).format(Format::Integer),
    ]
}

fn partial_region_name(region: u32, why: &str) -> TextValue {
    match Text::new(format!("Region {region}")) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    }
}

pub(crate) fn no_region(region: u32, definitions: &Definitions) -> bool {
    region == 0 && matches!(definitions.strategic_region(0), Ok(None))
}

pub(crate) fn unshown_region(region: u32, definitions: &Definitions, show_hidden: bool) -> bool {
    no_region(region, definitions) || (!show_hidden && matches!(definitions.strategic_region_empty(region), Ok(true)))
}

pub(crate) fn region_name(region: u32, names: &Names, definitions: &Definitions) -> TextValue {
    match definitions.strategic_region(region) {
        Ok(Some(def)) => match names.text(&def.name_key) {
            TextValue::Known(text) => TextValue::Known(text),
            TextValue::Pending(reason) => TextValue::Pending(reason),
            TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) => partial_region_name(region, reason.as_str()),
        },
        Ok(None) => partial_region_name(region, REGION_MISSING),
        Err(why) => partial_region_name(region, &why),
    }
}

pub(crate) fn condition_code(light_rain: Option<i64>, heavy_rain: Option<i64>, snow: Option<i64>, blizzard: Option<i64>, sandstorm: Option<i64>, arctic_water: Option<i64>) -> Option<i64> {
    let (Some(lr), Some(hr), Some(sn), Some(bl), Some(ss), Some(aw)) = (light_rain, heavy_rain, snow, blizzard, sandstorm, arctic_water) else {
        return None;
    };
    Some(if bl != 0 {
        BLIZZARD
    } else if ss != 0 {
        SANDSTORM
    } else if hr != 0 {
        HEAVY_RAIN
    } else if sn != 0 {
        SNOW
    } else if lr != 0 {
        LIGHT_RAIN
    } else if aw != 0 {
        ARCTIC_WATER
    } else {
        CLEAR
    })
}

struct Fields {
    light_rain: usize,
    heavy_rain: usize,
    snow: usize,
    blizzard: usize,
    sandstorm: usize,
    arctic_water: usize,
}

impl Fields {
    fn new() -> Self {
        Self {
            light_rain: fold::column(TableId::WeatherRegions, "light_rain"),
            heavy_rain: fold::column(TableId::WeatherRegions, "heavy_rain"),
            snow: fold::column(TableId::WeatherRegions, "snow"),
            blizzard: fold::column(TableId::WeatherRegions, "blizzard"),
            sandstorm: fold::column(TableId::WeatherRegions, "sandstorm"),
            arctic_water: fold::column(TableId::WeatherRegions, "arctic_water"),
        }
    }
}

struct RegionalWeather {
    fields: Fields,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    show_hidden: bool,
    region_names: HashMap<u32, TextValue>,
    shown: Shown<u32>,
    series: SeriesOut,
    refused: bool,
    series_only: bool,
}

impl RegionalWeather {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>, show_hidden: bool) -> Self {
        Self {
            fields: Fields::new(),
            names,
            definitions,
            show_hidden,
            region_names: HashMap::new(),
            shown: Shown::new(table_columns()),
            series: SeriesOut::new(ABSENT),
            refused: false,
            series_only: false,
        }
    }

    fn region_name(&mut self, region: u32) -> TextValue {
        if let Some(cached) = self.region_names.get(&region) {
            return cached.clone();
        }
        let resolved = region_name(region, &self.names, &self.definitions);
        if !matches!(resolved, TextValue::Pending(_)) {
            self.region_names.insert(region, resolved.clone());
        }
        resolved
    }

    fn update_region(&mut self, regions: &In<'_>, row: u32, key: u128) {
        let id = key as u32;
        if unshown_region(id, &self.definitions, self.show_hidden) {
            if !self.series_only {
                self.shown.remove(id);
            }
            self.series.gone(u64::from(id));
            return;
        }
        let code = condition_code(
            regions.number(self.fields.light_rain, row),
            regions.number(self.fields.heavy_rain, row),
            regions.number(self.fields.snow, row),
            regions.number(self.fields.blizzard, row),
            regions.number(self.fields.sandstorm, row),
            regions.number(self.fields.arctic_water, row),
        );
        if self.series_only {
            match code {
                Some(c) => self.series.set(u64::from(id), Reading::Value(c)),
                None => self.series.set(u64::from(id), Reading::Missing(Arc::from(FLAGS_MISSING))),
            }
            return;
        }
        let name = self.region_name(id);
        let value = match code {
            Some(c) => {
                self.series.set(u64::from(id), Reading::Value(c));
                Value::known(Fixed::from(c))
            }
            None => {
                self.series.set(u64::from(id), Reading::Missing(Arc::from(FLAGS_MISSING)));
                Value::NotRecorded(reason(FLAGS_MISSING))
            }
        };
        self.shown.set(id, RowKey::new(format!("#{id}")), vec![Cell::Text(name), Cell::Empty, Cell::Empty, Cell::Value(value)]);
    }
}

impl Fold for RegionalWeather {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        let regions = at.input(0);
        if !regions.complete() {
            let why = regions.refusal();
            self.shown.clear();
            self.series.dark(Dark::Blind(Arc::from(why.as_str())));
            self.shown.refuse(Some(why));
            self.refused = true;
            return;
        }
        let lit = self.series.lit();
        let rebuild = lit || self.refused || regions.whole;
        self.shown.refuse(None);
        self.refused = false;
        if rebuild {
            let listed = regions.rows();
            let present: BTreeSet<u32> = listed.iter().map(|&(_, k)| k as u32).collect();
            let gone_table: Vec<u32> = self.shown.ids().filter(|id| !present.contains(id)).collect();
            for id in gone_table {
                self.shown.remove(id);
            }
            let gone_series: Vec<u64> = self.series.keys().filter(|&k| u32::try_from(k).ok().is_none_or(|id| !present.contains(&id))).collect();
            for k in gone_series {
                self.series.gone(k);
            }
            for (row, key) in listed {
                self.update_region(&regions, row, key);
            }
            return;
        }
        for &(_, key) in regions.deleted() {
            let id = key as u32;
            self.shown.remove(id);
            self.series.gone(u64::from(id));
        }
        for (row, key) in regions.touched() {
            self.update_region(&regions, row, key);
        }
    }

    fn gap(&mut self, why: &str) {
        self.shown.clear();
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        self.gap(why);
        self.series.begin(hour);
        self.series.dark(Dark::Gap(Arc::from(why)));
    }

    fn series(&mut self) -> Option<&mut SeriesOut> {
        Some(&mut self.series)
    }

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }

    fn series_only(&mut self) {
        self.series_only = true;
    }

    fn next_wake(&self) -> Option<i32> {
        if self.refused { Some(i32::MIN) } else { None }
    }
}

const NEUTRAL: u16 = 500;
const PALE_BLUE: u16 = 350;
const DEEP_BLUE: u16 = 850;

pub const CODES: &[Code] = &[
    Code { value: CLEAR, key: "clear", label: "Clear", swatch: Swatch::Ramp(Ramp::Diverging, NEUTRAL) },
    Code { value: ARCTIC_WATER, key: "arctic_water", label: "Arctic Water", swatch: Swatch::Series(16) },
    Code { value: LIGHT_RAIN, key: "light_rain", label: "Light Rain", swatch: Swatch::Ramp(Ramp::Sequential, PALE_BLUE) },
    Code { value: SNOW, key: "snow", label: "Snow", swatch: Swatch::Series(14) },
    Code { value: HEAVY_RAIN, key: "heavy_rain", label: "Heavy Rain", swatch: Swatch::Ramp(Ramp::Sequential, DEEP_BLUE) },
    Code { value: SANDSTORM, key: "sandstorm", label: "Sandstorm", swatch: Swatch::Series(3) },
    Code { value: BLIZZARD, key: "blizzard", label: "Blizzard", swatch: Swatch::Series(7) },
];

pub(crate) fn region_lane(region: u64) -> String {
    format!("#{region}")
}

pub const LOOK: LanesLook = LanesLook { tiles: Tiles::Category(CODES), decimals: 0, names: &WEATHER, lane: region_lane };

const READS: &[Read] = &[Read { dataset: &WEATHER, params: &[] }, Read { dataset: &WEATHER, params: &[] }, Read { dataset: &TERRITORY_REGIONS, params: &[] }];
pub(crate) const ORDER: OptionSpec = lanes::order(&REGION_CHOICES);

pub static REGION_CHOICES: Choices = Choices { dataset: &WEATHER, key: "", label: dataset::NAME.key, art: None, group: None, choose: "Choose Regions", find: "Find A Region", every: None, unset: Unset::Every };
pub const REGIONS: OptionSpec = OptionSpec { name: "regions", label: "Regions", kind: OptionKind::Rows(&REGION_CHOICES) };
pub const LAST_MONTH: OptionSpec = OptionSpec { kind: OptionKind::Choice { choices: views::chart::WINDOWS, default: views::chart::MONTH }, ..views::chart::WINDOW };
const OPTIONS: &[OptionSpec] = &[COUNTRY, REGIONS, ORDER, views::chart::HIDDEN, LAST_MONTH, views::chart::LEGEND];
pub const CHOOSE_PROMPT: &str = "Choose A Country";
const NO_TERRITORY: &str = "This view reads no territory by strategic region (world.territory-regions), so it cannot find a country's home regions.";
const UNKNOWN_REGION: u64 = 0;
const STATE_THOUSANDTHS: f64 = 1_000.0;

pub(crate) fn picked(options: &Options) -> Vec<String> {
    options.rows(REGIONS.name).iter().map(|key| key.strip_prefix('#').unwrap_or(key).to_owned()).collect()
}

pub(crate) fn home(options: &Options, beside: &Beside<'_>) -> Result<Vec<lanes::Seen>, views::Blocked> {
    let Some(tag) = options.country(COUNTRY.name) else { return Err(views::common::choose_country()) };
    let state = match beside.of(&TERRITORY_REGIONS) {
        Some(Side::Read(state)) if state.missing.is_none() => state,
        Some(Side::Read(state)) => return Err(views::not_recorded(state.missing.as_deref().unwrap_or_default().to_owned())),
        Some(Side::Without(why)) => return Err(views::not_recorded(why)),
        None => return Err(views::not_recorded(NO_TERRITORY)),
    };
    let held = format!("{tag}#");
    let value = state.table.column(dataset::parts::VALUE);
    let mut out: Vec<lanes::Seen> = Vec::new();
    for (i, row) in state.table.rows().iter().enumerate() {
        let mut parts = row.key.as_str().split('/');
        let (Some(_), Some(country), Some(region), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else { continue };
        let Some(region) = region.parse::<u64>().ok().filter(|r| *r != UNKNOWN_REGION) else { continue };
        if country != tag && !country.starts_with(&held) {
            continue;
        }
        let states = value.and_then(|c| state.table.cell(i, c).value()).and_then(Value::measured).map_or(0, |f| (f.approx_f64() * STATE_THOUSANDTHS) as i32);
        match out.iter_mut().find(|s| s.key == region.to_string()) {
            Some(seen) => seen.latest += states,
            None => out.push(lanes::Seen { key: region.to_string(), active: true, latest: states }),
        }
    }
    Ok(out)
}

pub(crate) fn shown(options: &Options, beside: &Beside<'_>) -> Result<Vec<u64>, views::Blocked> {
    let picked = picked(options);
    let defaults = if picked.is_empty() { home(options, beside)? } else { Vec::new() };
    Ok(lanes::arrange(&lanes::manual(options), &picked, defaults).iter().filter_map(|key| key.parse::<u64>().ok()).collect())
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<LanesModel>, views::Blocked> {
    let only = shown(options, beside)?;
    lanes::lanes(&LOOK, beside, slice, hour, Some(&only), views::chart::legend_at(options), &views::chart::hidden(options))
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<LanesModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let only = shown(options, beside)?;
    lanes::step_beside(&LOOK, beside, slice, model, gains, hour, Some(&only))
}

pub static DEFAULT: View = View {
    kind: "weather-by-region",
    view: "default",
    title: "Weather By Region",
    label: "Conditions",
    family: Family::HeatLanes,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE_PROMPT }),
    program: Program::HeatLanes(Stepping { project, step, trailing: views::chart::trailing }),
};
