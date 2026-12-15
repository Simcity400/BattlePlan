use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, Hour, In, Input, Seed, Stored};
use dataset::rows::reason;
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{ProvinceTemperature, Recorded, TableId, TemperatureFacts, TemperaturePass};
use replay_data::temperature::{Content, Memo, Plan, Planned, ProvinceRows};
use views::common::COUNTRY;
use views::lanes::{self, LanesLook, Tiles};
use views::{Beside, Choices, Choose, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Slice, Stepping, View};
use widget_data::model::{Cell, Column, RowKey, Valid};
use widget_data::{Fixed, Format, NumberFormat, TextValue, Value};
use widget_models::heat::{LanesModel, Scale};

use crate::weather::{REGION_NAME, UNUSED_ART, UNUSED_PAINT, region_name, unshown_region};

pub const COL_TEMPERATURE: &str = "temperature";
pub const DECIMALS: u8 = 5;
const UNIT: &str = "°C";

pub const TEMPERATURE: ColumnSpec = ColumnSpec::new(COL_TEMPERATURE, CellKind::Value, "The mean temperature of the strategic region's provinces at the hour, every province weighted equally and the sum divided with truncation, in degrees Celsius, from the recording's province temperatures and the weather content it recorded, or, for a recording made before that, the weather files of its game facts").label("Temperature").unit(UNIT).decimals(DECIMALS);

pub static WEATHER_TEMPERATURE: Descriptor = Descriptor {
    name: "world.weather-temperature",
    version: 1,
    title: "Temperature by strategic region",
    shape: Shape::Table,
    key: "One row per strategic region with provinces in the recording's weather content, keyed #<region id>, with its localised region name and mean temperature; its companion series is keyed by region id and holds the mean in hundred-thousandths of a degree",
    columns: &[REGION_NAME, UNUSED_PAINT, UNUSED_ART, TEMPERATURE],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while WeatherProvinces is not complete, the recording's temperature pass does not certify the hour, or neither TemperatureContent nor the weather files in the recording's game facts give the weather content; region 0 and empty regions are no row unless hidden regions are shown",
};

const FIELDS: [&str; 5] = ["temperature.temperature", "temperature.drift", "temperature.staged", "temperature.working", "temperature_pass"];
const CONTENT: [&str; 1] = ["content"];

pub static DATASET: Dataset = Dataset {
    descriptor: &WEATHER_TEMPERATURE,
    inputs: &[Input { table: TableId::WeatherProvinces, columns: &FIELDS, keyed: true }, Input { table: TableId::TemperatureContent, columns: &CONTENT, keyed: true }],
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: true,
    open: |_, facts| Box::new(RegionTemperatures::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions), facts.show_hidden)),
};

fn table_columns() -> Vec<Column> {
    vec![
        Column::new(dataset::NAME.key, "Region"),
        Column::new(dataset::PAINT.key, dataset::PAINT.label),
        Column::new(dataset::ART.key, dataset::ART.label),
        Column::new(TEMPERATURE.key, TEMPERATURE.label).format(Format::Number(NumberFormat::new(1))),
    ]
}

pub fn region_mean(members: &[u32], temperatures: &[i64]) -> Option<i64> {
    if members.is_empty() {
        return None;
    }
    let sum = members.iter().try_fold(0_i128, |sum, &province| temperatures.get(province as usize).map(|&value| sum + i128::from(value)))?;
    i64::try_from(sum / members.len() as i128).ok()
}

struct Provinces<'a> {
    input: &'a In<'a>,
    len: usize,
    columns: &'a [usize; 5],
}

impl ProvinceRows for Provinces<'_> {
    fn len(&self) -> usize {
        self.len
    }

    fn row(&self, at: usize) -> Result<Option<(u32, ProvinceTemperature)>, String> {
        let Ok(id) = u32::try_from(at) else { return Ok(None) };
        let Some(slot) = self.input.find(u128::from(id)) else { return Ok(None) };
        let word = |column: usize| self.input.number(self.columns[column], slot).map_or(Recorded::NotRecorded, Recorded::Value);
        Ok(Some((id, ProvinceTemperature { temperature: word(0), drift: word(1), staged: word(2), working: word(3) })))
    }

    fn find(&self, id: u32) -> Option<usize> {
        self.input.find(u128::from(id)).map(|_| id as usize)
    }

    fn pass(&self) -> Result<Option<Cow<'_, Recorded<Option<TemperaturePass>>>>, String> {
        let Some(slot) = self.input.find(0) else { return Ok(None) };
        Ok(Some(Cow::Owned(match self.input.opaque::<Option<TemperaturePass>>(self.columns[4], slot) {
            Some(Ok(pass)) => Recorded::Value(pass),
            Some(Err(error)) => return Err(error.to_string()),
            None => Recorded::NotRecorded,
        })))
    }
}

fn recorded_content(held: &In<'_>, column: usize) -> Result<Arc<Content>, String> {
    let slot = held.find(0).ok_or(crate::weather::ABSENT)?;
    match held.opaque::<TemperatureFacts>(column, slot) {
        Some(Ok(facts)) => Ok(Arc::new(facts.content())),
        Some(Err(error)) => Err(error.to_string()),
        None => Err(crate::weather::ABSENT.to_owned()),
    }
}

struct Weather {
    content: Arc<Content>,
    plan: Plan,
    members: BTreeMap<u32, Vec<u32>>,
}

struct RegionTemperatures {
    columns: [usize; 5],
    content_column: usize,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    show_hidden: bool,
    weather: Option<Result<Weather, widget_data::missing::Missing>>,
    memo: Memo,
    branch: u64,
    region_names: HashMap<u32, TextValue>,
    shown: Shown<u32>,
    series: SeriesOut,
}

impl RegionTemperatures {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>, show_hidden: bool) -> Self {
        Self {
            columns: FIELDS.map(|field| fold::column(TableId::WeatherProvinces, field)),
            content_column: fold::column(TableId::TemperatureContent, CONTENT[0]),
            names,
            definitions,
            show_hidden,
            weather: None,
            memo: Memo::default(),
            branch: 0,
            region_names: HashMap::new(),
            shown: Shown::new(table_columns()),
            series: SeriesOut::new(crate::weather::ABSENT),
        }
    }

    fn weather(&mut self, held: &In<'_>) -> Result<&Weather, widget_data::missing::Missing> {
        let (column, definitions) = (self.content_column, &self.definitions);
        self.weather
            .get_or_insert_with(|| {
                let content = if held.complete() {
                    recorded_content(held, column)?
                } else if held.unrecorded() {
                    definitions.temperature_content().map_err(|_| held.refusal())?
                } else {
                    return Err(held.refusal());
                };
                let mut members: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
                for (province, held) in content.provinces.iter().enumerate() {
                    if let (Some(region), Ok(province)) = (held.region, u32::try_from(province)) {
                        members.entry(region).or_default().push(province);
                    }
                }
                Ok(Weather { plan: Plan::new(&content), content, members })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: widget_data::missing::Missing = why.into();
        self.shown.clear();
        self.series.dark(Dark::Blind(Arc::from(&why)));
        self.shown.refuse(Some(why));
        self.branch = self.branch.wrapping_add(1);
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
}

impl Fold for RegionTemperatures {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        let (provinces, held) = (at.input(0), at.input(1));
        if held.whole || held.moved || !held.touched().is_empty() {
            self.weather = None;
        }
        if !provinces.complete() {
            self.refuse(provinces.refusal());
            return;
        }
        if at.fresh || self.weather.is_none() {
            self.branch = self.branch.wrapping_add(1);
        }
        let changed: Option<Vec<u128>> = (!provinces.whole).then(|| provinces.touched().into_iter().map(|(_, key)| key).collect());
        let len = provinces.rows().len();
        let (branch, hour, columns) = (self.branch, at.hour, self.columns);
        if let Err(why) = self.weather(&held).map(|_| ()) {
            self.refuse(why);
            return;
        }
        let means: Result<Vec<(u32, Option<i64>)>, String> = (|| {
            let Some(Ok(weather)) = &self.weather else { return Err(crate::weather::ABSENT.to_owned()) };
            let (content, plan) = (&weather.content, &weather.plan);
            let rows = Provinces { input: &provinces, len, columns: &columns };
            let states = self.memo.states_changed(branch, hour, &rows, Ok(&Planned::new(content, plan)), changed.as_deref())?;
            if states.len() != content.provinces.len() {
                return Err(format!("the weather content has {} provinces, the recording {}", content.provinces.len(), states.len()));
            }
            let temperatures: Vec<i64> = states.iter().map(|state| state.temperature).collect();
            Ok(weather.members.iter().map(|(&region, members)| (region, region_mean(members, &temperatures))).collect())
        })();
        let means = match means {
            Ok(means) => means,
            Err(why) => {
                self.refuse(why);
                return;
            }
        };
        self.shown.refuse(None);
        let _ = self.series.lit();
        let present: BTreeSet<u32> = means.iter().map(|&(region, _)| region).filter(|&region| !unshown_region(region, &self.definitions, self.show_hidden)).collect();
        for id in self.shown.ids().filter(|id| !present.contains(id)).collect::<Vec<_>>() {
            self.shown.remove(id);
        }
        for key in self.series.keys().filter(|&key| u32::try_from(key).ok().is_none_or(|id| !present.contains(&id))).collect::<Vec<_>>() {
            self.series.gone(key);
        }
        for (region, mean) in means {
            if !present.contains(&region) {
                continue;
            }
            let value = match mean.and_then(|raw| Fixed::new(i128::from(raw), DECIMALS).ok().map(|fixed| (raw, fixed))) {
                Some((raw, fixed)) => {
                    self.series.set(u64::from(region), Reading::Value(raw));
                    Value::known(fixed)
                }
                None => {
                    self.series.set(u64::from(region), Reading::Missing(Arc::from(crate::weather::ABSENT)));
                    Value::NotRecorded(reason(crate::weather::ABSENT))
                }
            };
            let name = self.region_name(region);
            self.shown.set(region, RowKey::new(format!("#{region}")), vec![Cell::Text(name), Cell::Empty, Cell::Empty, Cell::Value(value)]);
        }
    }

    fn gap(&mut self, why: &str) {
        self.shown.clear();
        self.shown.refuse(Some(why.into()));
        self.branch = self.branch.wrapping_add(1);
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        self.gap(why);
        self.series.begin(hour);
        self.series.dark(Dark::Gap(Arc::from(why)));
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

    fn state(&self) -> Arc<State> {
        self.shown.state()
    }
}

fn scale() -> Scale {
    Scale::diverging(Format::Number(NumberFormat::new(1).signed())).around(Fixed::ZERO).unit(UNIT).reversed()
}

pub const LOOK: LanesLook = LanesLook { tiles: Tiles::Level(scale), decimals: DECIMALS, names: &WEATHER_TEMPERATURE, lane: crate::weather::region_lane };

const READS: &[Read] = &[Read { dataset: &WEATHER_TEMPERATURE, params: &[] }, Read { dataset: &WEATHER_TEMPERATURE, params: &[] }, Read { dataset: &crate::territory_breakdown::TERRITORY_REGIONS, params: &[] }];

pub static REGION_CHOICES: Choices = Choices { dataset: &WEATHER_TEMPERATURE, ..crate::weather::REGION_CHOICES };
const REGIONS: OptionSpec = OptionSpec { kind: OptionKind::Rows(&REGION_CHOICES), ..crate::weather::REGIONS };
const OPTIONS: &[OptionSpec] = &[COUNTRY, REGIONS, lanes::order(&REGION_CHOICES), views::chart::HIDDEN, crate::weather::LAST_MONTH, views::chart::LEGEND];

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<LanesModel>, views::Blocked> {
    let only = crate::weather::shown(options, beside)?;
    lanes::lanes(&LOOK, beside, slice, hour, Some(&only), views::chart::legend_at(options), &views::chart::hidden(options))
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<LanesModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let only = crate::weather::shown(options, beside)?;
    lanes::step_beside(&LOOK, beside, slice, model, gains, hour, Some(&only))
}

pub static TEMPERATURE_LANES: View = View {
    kind: "weather-by-region",
    view: "temperature",
    title: "Weather By Region",
    group: "Air",
    label: "Temperature",
    family: Family::HeatLanes,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: crate::weather::CHOOSE_PROMPT }),
    program: Program::HeatLanes(Stepping { project, step, trailing: views::chart::trailing }),
};

#[cfg(test)]
mod tests;
