use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, Hour, In, Input, Seed, Stored};
use dataset::rows::reason;
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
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
pub const ARCTIC_WATER: i64 = 1;
pub const LIGHT_RAIN: i64 = 2;
pub const SNOW: i64 = 3;
pub const HEAVY_RAIN: i64 = 4;
pub const SANDSTORM: i64 = 5;
pub const BLIZZARD: i64 = 6;

pub const COL_CONDITION: &str = "condition";
pub const ABSENT: &str = "Weather was not recorded for this region at this hour";
pub const FLAGS_MISSING: &str = "The region's weather condition flags were not recorded at this hour";
pub const REGION_MISSING: &str = "This region is not in the recording's game content";

pub const REGION_NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The strategic region's localised name from the recording's strategic region definitions, or Region <id> as partial naming why").label("Region");
pub const UNUSED_PAINT: ColumnSpec = ColumnSpec::new("paint", CellKind::Paint, "Not used by this dataset: always empty, as a strategic region has no recorded colour").label("Colour");
pub const UNUSED_ART: ColumnSpec = ColumnSpec::new("art", CellKind::Art, "Not used by this dataset: always empty, as a strategic region has no recorded flag").label("Art");

pub const CONDITION: ColumnSpec = ColumnSpec::new(COL_CONDITION, CellKind::Value, "Dominant recorded weather condition in the strategic region (0 clear, 1 arctic water, 2 light rain, 3 snow, 4 heavy rain, 5 sandstorm, 6 blizzard)").label("Condition");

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
    stored: Stored::Chain,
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

pub fn unshown_region(region: u32, definitions: &Definitions, show_hidden: bool) -> bool {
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

pub fn condition_code(light_rain: Option<i64>, heavy_rain: Option<i64>, snow: Option<i64>, blizzard: Option<i64>, sandstorm: Option<i64>, arctic_water: Option<i64>) -> Option<i64> {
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
            self.shown.remove(id);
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
            let why: Arc<str> = Arc::from(regions.refusal());
            self.shown.clear();
            self.shown.refuse(Some(widget_data::missing::Missing::from(&why)));
            self.series.dark(Dark::Blind(why));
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
    group: "Air",
    label: "Conditions",
    family: Family::HeatLanes,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE_PROMPT }),
    program: Program::HeatLanes(Stepping { project, step, trailing: views::chart::trailing }),
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, StrategicRegion, TokenOf};
    use dataset::level::Held;
    use dataset::testing::{Campaign, recording, snapshot};
    use dataset::{Facts, Instance, Names, Registration};
    use replay_data::rows::{TableId, WeatherRegionRow};
    use timeline::Span;
    use views::{Base, Beside, Family, Gain, OptionValue, Side, Slice, Window};
    use widget_data::model::{Cell, RowKey};
    use widget_data::TextValue;
    use widget_models::heat::Tile;

    use super::*;

    struct TestRegions;

    impl DefinitionSource for TestRegions {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> {
            Ok(None)
        }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> {
            Ok(None)
        }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> {
            Ok(None)
        }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> {
            Ok(None)
        }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> {
            Ok(None)
        }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> {
            Ok(None)
        }
        fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
            Ok(match id {
                10 => Some(StrategicRegion { name_key: "STRAT_ZQ_HIGHLANDS".to_owned(), sea: Ok(false), naval_terrain: None }),
                20 => Some(StrategicRegion { name_key: "STRAT_ZQ_DRIFTSEA".to_owned(), sea: Ok(true), naval_terrain: None }),
                40 => Some(StrategicRegion { name_key: "STRATEGICREGION_40".to_owned(), sea: Ok(false), naval_terrain: None }),
                _ => None,
            })
        }
        fn strategic_region_empty(&self, id: u32) -> Result<bool, String> {
            Ok(id == 40)
        }
        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"test-weather-regions-v1");
        }
    }

    fn facts() -> Facts {
        let mut names = Names::default();
        names.insert("STRAT_ZQ_HIGHLANDS", "Korval Highlands");
        names.insert("STRAT_ZQ_DRIFTSEA", "Mirell Drift Sea");
        Facts { names: Arc::new(names), definitions: Arc::new(Definitions::with_source(Arc::new(TestRegions))), ..Facts::default() }
    }

    fn region_row(id: u32, light_rain: u8, heavy_rain: u8, snow: u8, blizzard: u8, sandstorm: u8, arctic_water: u8) -> WeatherRegionRow {
        WeatherRegionRow { id, light_rain, heavy_rain, snow, blizzard, sandstorm, arctic_water, ..Default::default() }
    }

    fn campaign(with_defs: bool) -> Campaign {
        let recording = recording(1, |synthetic, h| {
            if h == 8 {
                return;
            }
            let mut rows = vec![
                if h < 4 {
                    region_row(10, 0, 0, 0, 0, 0, 0)
                } else if h < 7 {
                    region_row(10, 1, 1, 0, 0, 0, 0)
                } else {
                    region_row(10, 1, 0, 1, 1, 0, 0)
                },
                if h < 5 {
                    region_row(20, 0, 0, 0, 0, 0, 1)
                } else {
                    region_row(20, 0, 0, 0, 0, 1, 0)
                },
            ];
            if h < 12 {
                rows.push(region_row(30, 0, 0, 1, 0, 0, 0));
            }
            rows.push(region_row(0, 0, 0, 0, 0, 0, 0));
            rows.push(region_row(40, 0, 0, 0, 0, 0, 0));
            snapshot(synthetic, TableId::WeatherRegions, &rows);
        });
        let stretches = vec![(0, 0, 13), (0, 16, 20)];
        Campaign { facts: if with_defs { facts() } else { Facts::default() }, recording, stretches, span: Span::new(0, 20).unwrap(), witnessed: BTreeMap::new() }
    }

    fn instance() -> Instance {
        WEATHER.instance(WEATHER.defaults())
    }

    #[test]
    fn weather_dataset_records_condition_priority_region_names_fallbacks_refusals_and_gaps() {
        let camp = campaign(true);
        let reg = Registration::Chain(&DATASET);
        let inst = instance();
        let states = dataset_fixtures::states(&camp, reg, &inst);
        let series = dataset_fixtures::series(&camp, reg, &inst);

        let at0 = &states[&0];
        assert_eq!(at0.missing, None);
        let name_col = at0.table.column(dataset::NAME.key).unwrap();
        let cond_col = at0.table.column(COL_CONDITION).unwrap();
        let r10 = at0.table.position(&RowKey::from("#10")).unwrap();
        let r20 = at0.table.position(&RowKey::from("#20")).unwrap();
        let r30 = at0.table.position(&RowKey::from("#30")).unwrap();
        assert_eq!(at0.table.cell(r10, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Korval Highlands"));
        assert_eq!(at0.table.cell(r20, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Mirell Drift Sea"));
        assert!(matches!(at0.table.cell(r30, name_col), Cell::Text(TextValue::Partial { text, reason, .. }) if text.as_str() == "Region 30" && reason.as_str() == REGION_MISSING));
        assert_eq!(at0.table.cell(r10, cond_col).value().and_then(Value::measured), Some(Fixed::from(CLEAR)));
        assert_eq!(at0.table.cell(r20, cond_col).value().and_then(Value::measured), Some(Fixed::from(ARCTIC_WATER)));
        assert_eq!(at0.table.cell(r30, cond_col).value().and_then(Value::measured), Some(Fixed::from(SNOW)));
        assert!(at0.table.position(&RowKey::from("#0")).is_none(), "region 0, which no recorded strategic region defines, is the game's empty region and no row");
        assert_eq!(series.at(0, 0), Held::Absent);

        assert_eq!(series.at(0, 10), Held::Value(CLEAR));
        assert_eq!(series.at(5, 10), Held::Value(HEAVY_RAIN), "heavy rain takes priority over light rain");
        assert_eq!(series.at(5, 20), Held::Value(SANDSTORM));
        assert_eq!(series.at(7, 10), Held::Value(BLIZZARD), "blizzard takes priority over snow and light rain");

        assert!(states[&8].missing.as_deref().is_some_and(|why| why.ends_with("not recorded at this hour")));
        assert!(matches!(series.dark(8), Some(Dark::Blind(why)) if why.ends_with("not recorded at this hour")));
        assert_eq!(series.at(12, 30), Held::Absent, "deleted region disappears from series");
        assert!(states[&12].table.position(&RowKey::from("#30")).is_none(), "deleted region disappears from table");
        assert!(states[&14].missing.is_some(), "session gap refuses table");
        assert!(matches!(series.dark(14), Some(Dark::Gap(_))), "session gap blinds series");

        let no_defs = dataset_fixtures::states(&campaign(false), reg, &inst);
        let at0_nd = &no_defs[&0];
        let r10_nd = at0_nd.table.position(&RowKey::from("#10")).unwrap();
        assert!(matches!(at0_nd.table.cell(r10_nd, name_col), Cell::Text(TextValue::Partial { text, .. }) if text.as_str() == "Region 10"));
    }

    struct Hours {
        chunks: Vec<Span>,
        hours: Vec<(i32, Vec<u8>)>,
        levels: [Vec<(i32, Vec<u8>)>; dataset::level::LEVELS.len()],
    }

    impl dataset::chart_read::Source for Hours {
        fn chunks(&self) -> &[Span] {
            &self.chunks
        }
        fn hours(&mut self, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
            let shows = through.min(self.chunks[0].last());
            self.hours.iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
            Ok(shows)
        }
        fn level(&mut self, level: usize, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
            let span = dataset::level::level_span(self.chunks[0], dataset::level::LEVELS[level]);
            let shows = through.min(span.last());
            self.levels[level].iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
            Ok(shows)
        }
    }

    fn series_source(last: i32) -> Hours {
        let mut out = SeriesOut::new(ABSENT);
        let hours: Vec<(i32, Vec<u8>)> = (0..=last)
            .map(|h| {
                out.begin(h);
                out.lit();
                out.set(10, Reading::Value(if h < 4 { CLEAR } else { HEAVY_RAIN }));
                out.set(20, Reading::Value(if h < 6 { ARCTIC_WATER } else { BLIZZARD }));
                let mut bytes = Vec::new();
                if h == 0 {
                    out.take(&mut Vec::new());
                    out.seed(&mut bytes);
                } else {
                    out.take(&mut bytes);
                }
                (h, bytes)
            })
            .collect();
        let chunk = Span::new(0, last).unwrap();
        let levels = dataset::level::build(chunk, &hours).unwrap();
        Hours { chunks: vec![chunk], hours, levels }
    }

    #[test]
    fn a_region_with_no_provinces_is_listed_only_when_hidden_game_content_is_shown() {
        let mut camp = campaign(true);
        let reg = Registration::Chain(&DATASET);
        let empty = RowKey::from("#40");
        assert!(dataset_fixtures::states(&camp, reg, &instance())[&0].table.position(&empty).is_none(), "the game never shows a region with no provinces");
        camp.facts.show_hidden = true;
        let shown = &dataset_fixtures::states(&camp, reg, &instance())[&0];
        let row = shown.table.position(&empty).unwrap();
        let name = shown.table.cell(row, shown.table.column(dataset::NAME.key).unwrap());
        assert_eq!(name.text().and_then(TextValue::text).map(|t| t.as_str()), Some("STRATEGICREGION_40"), "shown, it is named by its raw key, as the content gives no other");
    }

    #[test]
    fn weather_by_region_view_projects_named_category_lanes_and_steps_identically() {
        assert_eq!((DEFAULT.kind, DEFAULT.view, DEFAULT.title, DEFAULT.label, DEFAULT.group, DEFAULT.family), ("weather-by-region", "default", "Weather By Region", "Conditions", "Air", Family::HeatLanes));
        assert_eq!(DEFAULT.hosted(), Ok(()));

        let camp = campaign(true);
        let states = dataset_fixtures::states(&camp, Registration::Chain(&DATASET), &instance());
        let mut source = series_source(8);
        let read = dataset::chart_read::read(&mut source, None, 0, 7, 0).unwrap();
        let gain_at_8 = Gain::Series(dataset::chart_read::Gain::Hour { hour: 8, changes: vec![(10, Held::Value(SNOW))] });
        let window = Window::new(Base::Series(Box::new(read)), 0, 7, Vec::new());
        assert!(window.extend(8, vec![(8, gain_at_8.clone())]));
        let slice = Slice { window, through: 8 };
        let mut territory = widget_data::model::Table::new(vec![widget_data::model::Column::new(dataset::parts::VALUE, "States")]);
        for (key, states) in [("world/ZQA#1/10", 3), ("world/ZQA#1/20", 5), ("world/ZQA#1/0", 9), ("world/ZQB#2/30", 7), ("world/ZQA#1", 17)] {
            territory.push(RowKey::from(key), vec![Cell::Value(Value::known(Fixed::from(states)))]).unwrap();
        }
        let sides = [Side::Read(Arc::new(states[&0].clone())), Side::Read(Arc::new(dataset::State::new(territory)))];
        let beside = Beside::new(DEFAULT.beside(), &sides);
        let country = || ("country".to_owned(), OptionValue::Country(Some(Arc::from("ZQA"))));
        let options = DEFAULT.options([country()]).unwrap();
        assert_eq!(project(&DEFAULT.options([]).unwrap(), &slice, &beside, 7).unwrap_err(), views::common::choose_country(), "weather follows a country's home regions");
        assert_eq!(shown(&options, &beside).unwrap(), [20, 10], "the regions where the country holds states, most states first, never region 0, never another country's");

        let mut model = project(&options, &slice, &beside, 7).unwrap();
        assert_eq!(model.lanes.len(), 2);
        let name_col = model.lanes.column(dataset::NAME.key).unwrap();
        let l10 = model.lanes.position(&RowKey::from("#10")).unwrap();
        let l20 = model.lanes.position(&RowKey::from("#20")).unwrap();
        assert_eq!(model.lanes.cell(l10, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Korval Highlands"));
        assert_eq!(model.lanes.cell(l20, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Mirell Drift Sea"));
        assert!(model.runs.rows().any(|r| r.cells[0].lane == RowKey::from("#10") && r.cells[0].tile == Tile::Category(Arc::from("heavy_rain"))));
        assert!(model.runs.rows().any(|r| r.cells[0].lane == RowKey::from("#20") && r.cells[0].tile == Tile::Category(Arc::from("blizzard"))));

        step(&options, &slice, &beside, &mut model, &[(8, gain_at_8.clone())], 8).unwrap();
        let direct = project(&options, &slice, &beside, 8).unwrap();
        assert_eq!(model.hour, direct.hour);
        assert_eq!(model.runs.len(), direct.runs.len());

        assert_eq!(DEFAULT.program.trailing(&options), Some(Some(31 * 24)), "the lanes follow playback over the last month by default");
        let picked = DEFAULT.options([country(), ("regions".to_owned(), OptionValue::Rows(vec![Arc::from("#20"), Arc::from("#30")]))]).unwrap();
        let mut chosen = project(&picked, &slice, &beside, 7).unwrap();
        let lanes: Vec<&str> = chosen.lanes.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(lanes, ["#20", "#30"], "only the chosen regions, in the order chosen; a chosen region without a reading keeps its lane");
        assert!(chosen.runs.rows().all(|r| r.cells[0].lane == RowKey::from("#20")), "the region without a reading holds no run");
        step(&picked, &slice, &beside, &mut chosen, &[(8, gain_at_8)], 8).unwrap();
        assert_eq!(*chosen, *project(&picked, &slice, &beside, 8).unwrap(), "a change in a region not chosen steps nothing");
    }

    #[test]
    fn weather_modifiers_record_each_region_modifier_and_name_them() {
        use crate::weather_modifiers::{self as wm, MODIFIER_NAMES, WEATHER_MODIFIERS, modifier_key};
        use engine_reference_values::modifier_keys;
        use replay_data::rows::{ModifierDefinitionRow, RegionCombatWeather};
        use replay_data::rows::Recorded;

        let recording = recording(1, |synthetic, h| {
            if h == 8 {
                return;
            }
            let mut first = region_row(10, 0, 0, 0, 0, 0, 0);
            first.air_detection = Recorded::Value(Some(Some(if h < 5 { -20_000 } else { -40_000 })));
            first.map_modifiers_known = Recorded::Value(true);
            first.naval_detection = Recorded::Value(Some(-5_000));
            first.air_attack = Recorded::Value(None);
            first.air_defence = Recorded::NotRecorded;
            first.combat = Recorded::Value(Some(RegionCombatWeather { army_attack_factor: Some(-10_000), ..Default::default() }));
            let mut second = region_row(20, 0, 0, 0, 0, 0, 1);
            second.air_detection = Recorded::Value(None);
            second.map_modifiers_known = Recorded::Value(false);
            second.combat = Recorded::Value(None);
            snapshot(synthetic, TableId::WeatherRegions, &[first, second]);
            snapshot(synthetic, TableId::ModifierDefinitions, &[ModifierDefinitionRow { index: modifier_keys::REGION_AIR_DETECTION, name_key: b"MOD_ZQ_AIR_DETECTION".to_vec(), ..Default::default() }]);
        });
        let mut names = Names::default();
        names.insert("STRAT_ZQ_HIGHLANDS", "Korval Highlands");
        names.insert("MOD_ZQ_AIR_DETECTION", "Air detection");
        let facts = Facts { names: Arc::new(names), definitions: Arc::new(Definitions::with_source(Arc::new(TestRegions))), ..Facts::default() };
        let camp = Campaign { facts, recording, stretches: vec![(0, 0, 13), (0, 16, 20)], span: Span::new(0, 20).unwrap(), witnessed: BTreeMap::new() };

        let reg = Registration::Chain(&wm::DATASET);
        let inst = WEATHER_MODIFIERS.instance(WEATHER_MODIFIERS.defaults());
        let series = dataset_fixtures::series(&camp, reg, &inst);
        let key = |modifier: u32, region: u32| modifier_key(modifier, region);
        assert_eq!(series.at(0, key(0, 10)), Held::Value(-20_000));
        assert_eq!(series.at(5, key(0, 10)), Held::Value(-40_000));
        assert_eq!(series.at(0, key(1, 10)), Held::Value(-5_000), "naval detection while the map modifiers are known");
        assert_eq!(series.at(0, key(2, 10)), Held::Value(0), "a recorded absent modifier is 0, as the game reads it");
        assert!(matches!(series.at(0, key(3, 10)), Held::Missing(_)), "a modifier not recorded is not recorded, never 0");
        assert_eq!(series.at(0, key(4, 10)), Held::Value(-10_000));
        assert_eq!(series.at(0, key(5, 10)), Held::Value(0));
        assert!(matches!(series.at(0, key(1, 20)), Held::Missing(_)), "map modifiers not known");
        assert!(matches!(series.at(0, key(0, 20)), Held::Missing(_)));
        assert!(matches!(series.at(0, key(4, 20)), Held::Missing(_)));
        assert!(matches!(series.dark(8), Some(Dark::Blind(_))));
        assert!(matches!(series.dark(14), Some(Dark::Gap(_))));
        let states = dataset_fixtures::states(&camp, reg, &inst);
        let row = states[&0].table.position(&RowKey::new(format!("#{}", key(0, 10)))).unwrap();
        let column = states[&0].table.column(wm::COL_MODIFIER).unwrap();
        assert_eq!(states[&0].table.cell(row, column).value().and_then(Value::measured), Some(Fixed::from_i64(-20_000, 3).unwrap()), "in percent: -20%");

        let names_reg = Registration::Chain(&wm::NAMES_DATASET);
        let names_inst = MODIFIER_NAMES.instance(MODIFIER_NAMES.defaults());
        let named = dataset_fixtures::states(&camp, names_reg, &names_inst);
        let name_of = |key: &str| named[&0].table.position(&RowKey::from(key)).map(|row| named[&0].table.cell(row, 0).clone());
        assert_eq!(name_of("0").as_ref().and_then(Cell::text).and_then(TextValue::text).map(|t| t.as_str().to_owned()), Some("Air detection".to_owned()), "named from the recording's modifier definitions");
        assert!(matches!(name_of("1"), Some(Cell::Text(TextValue::NotRecorded(_)))), "a modifier the definitions do not hold is not named");
        assert!(named[&8].missing.is_some());

        let view = &wm::MODIFIERS_VIEW;
        assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("weather-by-region", "modifiers", "Weather By Region", "Modifiers", "Air"));
        assert_eq!(view.hosted(), Ok(()));
        let weather = dataset_fixtures::states(&camp, Registration::Chain(&DATASET), &instance());
        let modifiers = dataset_fixtures::states(&camp, reg, &inst);
        let mut out = SeriesOut::new(wm::ABSENT);
        let hours: Vec<(i32, Vec<u8>)> = (0..=8)
            .map(|h| {
                out.begin(h);
                out.lit();
                out.set(key(0, 10), Reading::Value(if h < 5 { -20_000 } else { -40_000 }));
                out.set(key(0, 20), Reading::Value(-15_000));
                out.set(key(1, 10), Reading::Value(-5_000));
                let mut bytes = Vec::new();
                if h == 0 {
                    out.take(&mut Vec::new());
                    out.seed(&mut bytes);
                } else {
                    out.take(&mut bytes);
                }
                (h, bytes)
            })
            .collect();
        let chunk = Span::new(0, 8).unwrap();
        let levels = dataset::level::build(chunk, &hours).unwrap();
        let mut source = Hours { chunks: vec![chunk], hours, levels };
        let read = dataset::chart_read::read(&mut source, None, 0, 7, 0).unwrap();
        let gain = Gain::Series(dataset::chart_read::Gain::Hour { hour: 8, changes: vec![(key(0, 10), Held::Value(-30_000)), (key(1, 10), Held::Value(-6_000))] });
        let window = Window::new(Base::Series(Box::new(read)), 0, 7, Vec::new());
        assert!(window.extend(8, vec![(8, gain.clone())]));
        let slice = Slice { window, through: 8 };
        let mut territory = widget_data::model::Table::new(vec![widget_data::model::Column::new(dataset::parts::VALUE, "States")]);
        for (key, states) in [("world/ZQA#1/10", 3), ("world/ZQA#1/20", 5)] {
            territory.push(RowKey::from(key), vec![Cell::Value(Value::known(Fixed::from(states)))]).unwrap();
        }
        let sides = [Side::Read(Arc::new(modifiers[&0].clone())), Side::Read(Arc::new(weather[&0].clone())), Side::Read(Arc::new(dataset::State::new(territory))), Side::Read(Arc::new(named[&0].clone()))];
        let beside = Beside::new(view.beside(), &sides);
        let country = || ("country".to_owned(), OptionValue::Country(Some(Arc::from("ZQA"))));
        let opened = view.options([country()]).unwrap();
        let mut model = wm::project(&opened, &slice, &beside, 7).unwrap();
        let lanes: Vec<String> = model.lanes.rows().iter().map(|r| r.key.as_str().to_owned()).collect();
        assert_eq!(lanes, ["#20", "#10"], "it opens on the first modifier over the country's home regions, most states first, each lane keyed by its region as the shared region picker keys it, so removing a lane saves a region the picker knows");
        assert!(model.lanes.rows().iter().all(|lane| weather[&0].table.position(&lane.key).is_some()), "every lane key is a row the region picker lists");
        let name_col = model.lanes.column(dataset::NAME.key).unwrap();
        let l10 = model.lanes.position(&RowKey::from("#10")).unwrap();
        assert_eq!(model.lanes.cell(l10, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Korval Highlands"), "a lane is named for its region");
        assert_eq!(model.spec.0.scale.unit.as_deref(), Some("Air detection"), "the scale's key names the modifier drawn");
        let tile_at = |model: &LanesModel, lane: &str, hour: i32| model.runs.rows().filter_map(|r| r.cells.first()).find(|run| run.lane == RowKey::from(lane) && run.start <= hour && run.end.is_none_or(|e| e >= hour)).map(|run| run.tile.clone());
        assert_eq!(tile_at(&model, "#10", 3), Some(Tile::Level(Value::known(Fixed::from_i64(-20_000, 3).unwrap()))), "each hour's modifier in percent");
        assert_eq!(tile_at(&model, "#10", 3), Some(Tile::Level(Value::known(Fixed::from_i64(-20_000, 3).unwrap()))), "another modifier's readings for the region are not drawn");
        wm::step(&opened, &slice, &beside, &mut model, &[(8, gain)], 8).unwrap();
        assert_eq!(*model, *wm::project(&opened, &slice, &beside, 8).unwrap(), "a step equals a fresh projection");
        let naval = view.options([country(), ("modifier".to_owned(), OptionValue::Row(Some(Arc::from("1")))), ("regions".to_owned(), OptionValue::Rows(vec![Arc::from("#10")]))]).unwrap();
        let naval_model = wm::project(&naval, &slice, &beside, 7).unwrap();
        assert_eq!(naval_model.lanes.rows().iter().map(|r| r.key.as_str().to_owned()).collect::<Vec<_>>(), ["#10"], "only the chosen region, for the chosen modifier");
        assert_eq!(tile_at(&naval_model, "#10", 3), Some(Tile::Level(Value::known(Fixed::from_i64(-5_000, 3).unwrap()))));
        let dragged = view.options([country(), ("laneOrder".to_owned(), OptionValue::Rows(vec![Arc::from("10")]))]).unwrap();
        assert_eq!(wm::project(&dragged, &slice, &beside, 7).unwrap().lanes.rows().first().map(|r| r.key.as_str().to_owned()), Some("#10".to_owned()), "a lane dragged to the top stays there");
        let other = view.options([country(), ("modifier".to_owned(), OptionValue::Row(Some(Arc::from("1")))), ("laneOrder".to_owned(), OptionValue::Rows(vec![Arc::from("10")]))]).unwrap();
        assert_eq!(wm::project(&other, &slice, &beside, 7).unwrap().lanes.rows().first().map(|r| r.key.as_str().to_owned()), Some("#10".to_owned()), "and keeps its place under another modifier");
    }

}
