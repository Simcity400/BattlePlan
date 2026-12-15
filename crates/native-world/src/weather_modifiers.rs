use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{Arg, Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use engine_reference_values::modifier_keys;
use replay_data::rows::{RegionCombatWeather, TableId};
use views::common::COUNTRY;
use views::lanes::{self, LanesLook, Tiles};
use views::{Beside, Choices, Choose, Family, Followed, Gain, OptionKind, OptionSpec, Options, Program, Read, Slice, Stepping, Unset, View};
use widget_data::model::{Cell, Column, RowKey, Valid};
use widget_data::{Fixed, Format, NumberFormat, Percent, TextValue, Value};
use widget_models::heat::{LanesModel, Scale};

use crate::territory_breakdown::TERRITORY_REGIONS;
use crate::weather::{CHOOSE_PROMPT, LAST_MONTH, ORDER, REGIONS, WEATHER, home, picked, region_lane, region_name, unshown_region};

pub const COL_MODIFIER: &str = "modifier";
pub const ABSENT: &str = "Weather was not recorded for this region at this hour";
pub const NOT_RECORDED: &str = "The region's weather modifier was not recorded at this hour";
const NO_DEFINITION: &str = "This modifier is not in the recording's game content";

pub const MODIFIERS: [u32; 8] = [
    modifier_keys::REGION_AIR_DETECTION,
    modifier_keys::NAVAL_DETECTION,
    modifier_keys::AIR_ATTACK_FACTOR,
    modifier_keys::AIR_DEFENCE_FACTOR,
    modifier_keys::ARMY_ATTACK_FACTOR,
    modifier_keys::BREAKTHROUGH_FACTOR,
    modifier_keys::ARMY_SPEED_FACTOR,
    modifier_keys::ARMY_ATTACK_SPEED_FACTOR,
];

const MODIFIER: ColumnSpec = ColumnSpec::new(COL_MODIFIER, CellKind::Value, "The weather modifier in the strategic region, in percent (the game's hundred-thousandths of one)").label("Modifier").unit("%").decimals(3);

pub static WEATHER_MODIFIERS: Descriptor = Descriptor {
    name: "world.weather-modifiers",
    version: 2,
    title: "Weather modifiers by strategic region",
    shape: Shape::Table,
    key: "One row per strategic region in WeatherRegions and weather modifier, keyed #<(modifier << 32) | region id> (modifier 0 air detection, 1 naval detection, 2 air attack, 3 air defence, 4 army attack, 5 breakthrough, 6 army speed, 7 army attack speed), with the region's localised name; its companion series has the same keys and holds the modifier in hundred-thousandths",
    columns: &[crate::weather::REGION_NAME, crate::weather::UNUSED_PAINT, crate::weather::UNUSED_ART, MODIFIER],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while WeatherRegions is not complete; a modifier the region's row does not hold (naval detection, air attack and air defence while the map modifiers are not known) is not recorded; a recorded absent modifier is 0, as the game reads it",
};

const FIELDS: [&str; 6] = ["air_detection", "map_modifiers_known", "naval_detection", "air_attack", "air_defence", "combat"];

pub static DATASET: Dataset = Dataset {
    descriptor: &WEATHER_MODIFIERS,
    inputs: &[Input { table: TableId::WeatherRegions, columns: &FIELDS, keyed: false }],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: true,
    open: |_, facts| Box::new(RegionModifiers::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions), facts.show_hidden)),
};

const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The modifier's name from the recording's modifier definitions and localisation").label("Modifier");

pub static MODIFIER_NAMES: Descriptor = Descriptor {
    name: "world.weather-modifier-names",
    version: 1,
    title: "Weather modifiers",
    shape: Shape::Table,
    key: "The weather modifier (0..8, as in world.weather-modifiers); one row for each",
    columns: &[NAME],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while ModifierDefinitions is not complete; a modifier the definitions do not hold is not named",
};

const DEFINITION_FIELDS: [&str; 2] = ["name_key", "argument"];

pub static NAMES_DATASET: Dataset = Dataset {
    descriptor: &MODIFIER_NAMES,
    inputs: &[Input { table: TableId::ModifierDefinitions, columns: &DEFINITION_FIELDS, keyed: true }],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(ModifierNames::new(Arc::clone(&facts.names))),
};

pub const fn modifier_key(modifier: u32, region: u32) -> u64 {
    ((modifier as u64) << 32) | region as u64
}

struct Fields {
    air_detection: usize,
    map_known: usize,
    naval_detection: usize,
    air_attack: usize,
    air_defence: usize,
    combat: usize,
}

fn readings(regions: &In<'_>, f: &Fields, slot: u32) -> [Option<i64>; 8] {
    let mut out = [None; 8];
    if let Some(Ok(Some(value))) = regions.opaque::<Option<Option<i64>>>(f.air_detection, slot) {
        out[0] = Some(value.unwrap_or(0));
    }
    if regions.number(f.map_known, slot) == Some(1) {
        for (at, column) in [f.naval_detection, f.air_attack, f.air_defence].into_iter().enumerate() {
            if regions.recorded(column, slot) {
                out[1 + at] = Some(regions.number(column, slot).unwrap_or(0));
            }
        }
    }
    if let Some(Ok(Some(combat))) = regions.opaque::<Option<RegionCombatWeather>>(f.combat, slot) {
        for (at, value) in [combat.army_attack_factor, combat.breakthrough_factor, combat.army_speed_factor, combat.army_attack_speed_factor].into_iter().enumerate() {
            out[4 + at] = Some(value.unwrap_or(0));
        }
    }
    out
}

fn columns() -> Vec<Column> {
    vec![
        Column::new(dataset::NAME.key, "Region"),
        Column::new(dataset::PAINT.key, dataset::PAINT.label),
        Column::new(dataset::ART.key, dataset::ART.label),
        Column::new(MODIFIER.key, MODIFIER.label).format(percent()),
    ]
}

struct RegionModifiers {
    fields: Fields,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    show_hidden: bool,
    region_names: HashMap<u32, TextValue>,
    shown: Shown<u64>,
    series: SeriesOut,
    refused: bool,
}

impl RegionModifiers {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>, show_hidden: bool) -> Self {
        let column = |name| fold::column(TableId::WeatherRegions, name);
        Self {
            fields: Fields {
                air_detection: column("air_detection"),
                map_known: column("map_modifiers_known"),
                naval_detection: column("naval_detection"),
                air_attack: column("air_attack"),
                air_defence: column("air_defence"),
                combat: column("combat"),
            },
            names,
            definitions,
            show_hidden,
            region_names: HashMap::new(),
            shown: Shown::compact(columns()),
            series: SeriesOut::new(ABSENT),
            refused: false,
        }
    }

    fn update_region(&mut self, regions: &In<'_>, slot: u32, key: u128) {
        let region = key as u32;
        if unshown_region(region, &self.definitions, self.show_hidden) {
            self.remove_region(region);
            return;
        }
        let name = match self.region_names.get(&region) {
            Some(name) => name.clone(),
            None => {
                let name = region_name(region, &self.names, &self.definitions);
                if !matches!(name, TextValue::Pending(_)) {
                    self.region_names.insert(region, name.clone());
                }
                name
            }
        };
        for (modifier, value) in (0_u32..).zip(readings(regions, &self.fields, slot)) {
            let id = modifier_key(modifier, region);
            let cell = match value {
                Some(raw) => {
                    self.series.set(id, Reading::Value(raw));
                    Fixed::from_i64(raw, 3).map_or_else(|_| Value::NotRecorded(reason(NOT_RECORDED)), Value::known)
                }
                None => {
                    self.series.set(id, Reading::Missing(Arc::from(NOT_RECORDED)));
                    Value::NotRecorded(reason(NOT_RECORDED))
                }
            };
            self.shown.set(id, RowKey::new(format!("#{id}")), vec![Cell::Text(name.clone()), Cell::Empty, Cell::Empty, Cell::Value(cell)]);
        }
    }

    fn remove_region(&mut self, region: u32) {
        for modifier in 0..MODIFIERS.len() as u32 {
            let id = modifier_key(modifier, region);
            self.shown.remove(id);
            self.series.gone(id);
        }
    }
}

impl Fold for RegionModifiers {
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
            let present: BTreeSet<u32> = listed.iter().map(|&(_, key)| key as u32).collect();
            let gone: BTreeSet<u32> = self.shown.ids().map(|id| id as u32).chain(self.series.keys().map(|key| key as u32)).filter(|region| !present.contains(region)).collect();
            for region in gone {
                self.remove_region(region);
            }
            for (slot, key) in listed {
                self.update_region(&regions, slot, key);
            }
            return;
        }
        for &(_, key) in regions.deleted() {
            self.remove_region(key as u32);
        }
        for (slot, key) in regions.touched() {
            self.update_region(&regions, slot, key);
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

struct ModifierNames {
    names: Arc<Names>,
    shown: Shown<u32>,
    name_key: usize,
    argument: usize,
    stale: bool,
}

impl ModifierNames {
    fn new(names: Arc<Names>) -> Self {
        Self {
            names,
            shown: Shown::compact(vec![Column::new(NAME.key, NAME.label)]),
            name_key: fold::column(TableId::ModifierDefinitions, "name_key"),
            argument: fold::column(TableId::ModifierDefinitions, "argument"),
            stale: true,
        }
    }

    fn name(&self, definitions: &In<'_>, index: u32) -> TextValue {
        let text = |column: usize, slot: u32| definitions.text(column, slot).map(|bytes| bytes.split(|b| *b == 0).next().unwrap_or_default()).filter(|bytes| !bytes.is_empty()).map(std::str::from_utf8);
        let Some(slot) = definitions.find(u128::from(index)) else {
            return TextValue::NotRecorded(reason(NO_DEFINITION));
        };
        match (text(self.name_key, slot), text(self.argument, slot)) {
            (Some(Ok(key)), None) => self.names.text(key),
            (Some(Ok(key)), Some(Ok(argument))) => self.names.text_with(key, &[("ARG", Arg::Text(argument))]),
            (Some(Err(_)), _) | (_, Some(Err(_))) => TextValue::NotRecorded(reason("The modifier's recorded name is not text")),
            (None, _) => TextValue::NotRecorded(reason(NO_DEFINITION)),
        }
    }
}

impl Fold for ModifierNames {
    fn hour(&mut self, at: &Hour<'_>) {
        let definitions = at.input(0);
        if !definitions.complete() {
            if !self.stale || !self.shown.is_missing() || definitions.moved {
                self.shown.clear();
                self.stale = true;
                self.shown.populate(Population::default());
                self.shown.refuse(Some(widget_data::missing::Missing::from(definitions.refused("Weather modifier names are"))));
            }
            return;
        }
        if self.stale || !definitions.quiet() || definitions.moved {
            self.shown.clear();
            self.shown.refuse(None);
            for (modifier, index) in (0_u32..).zip(MODIFIERS) {
                let name = self.name(&definitions, index);
                self.shown.set(modifier, RowKey::new(Arc::from(modifier.to_string())), vec![Cell::Text(name)]);
            }
            self.stale = false;
        }
        self.shown.populate(Population::default());
    }

    fn gap(&mut self, why: &str) {
        self.shown.clear();
        self.stale = true;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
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

fn percent() -> Format {
    Format::Number(NumberFormat::new(3).signed().percent(Percent::Points))
}

fn scale() -> Scale {
    Scale::diverging(percent()).around(Fixed::ZERO)
}

fn modifier_lane(key: u64) -> String {
    region_lane(key & u64::from(u32::MAX))
}

pub const LOOK: LanesLook = LanesLook { tiles: Tiles::Level(scale), decimals: 3, names: &WEATHER_MODIFIERS, lane: modifier_lane };

const FIRST_MODIFIER: &str = "0";

fn first_modifier(_: &str, _: &State) -> Result<Followed<String>, String> {
    Ok(Followed::Row(FIRST_MODIFIER.to_owned()))
}

pub static MODIFIER_CHOICES: Choices = Choices { dataset: &MODIFIER_NAMES, key: "", label: "name", art: None, group: None, choose: "Choose A Modifier", find: "Find A Modifier", every: None, unset: Unset::Follow(first_modifier) };
pub const MODIFIER_OPTION: OptionSpec = OptionSpec { name: "modifier", label: "Modifier", kind: OptionKind::Row(&MODIFIER_CHOICES) };

const READS: &[Read] = &[
    Read { dataset: &WEATHER_MODIFIERS, params: &[] },
    Read { dataset: &WEATHER_MODIFIERS, params: &[] },
    Read { dataset: &WEATHER, params: &[] },
    Read { dataset: &TERRITORY_REGIONS, params: &[] },
    Read { dataset: &MODIFIER_NAMES, params: &[] },
];
const OPTIONS: &[OptionSpec] = &[COUNTRY, MODIFIER_OPTION, REGIONS, ORDER, LAST_MONTH, views::chart::LEGEND];

fn modifier(options: &Options) -> u32 {
    options.row(MODIFIER_OPTION.name).unwrap_or(FIRST_MODIFIER).parse::<u32>().ok().filter(|at| (*at as usize) < MODIFIERS.len()).unwrap_or(0)
}

fn shown(options: &Options, beside: &Beside<'_>) -> Result<Vec<u64>, views::Blocked> {
    let picked = picked(options);
    let defaults = if picked.is_empty() { home(options, beside)? } else { Vec::new() };
    let modifier = modifier(options);
    Ok(lanes::arrange(&lanes::manual(options), &picked, defaults).iter().filter_map(|key| key.parse::<u32>().ok()).map(|region| modifier_key(modifier, region)).collect())
}

fn modifier_name(options: &Options, beside: &Beside<'_>) -> Option<String> {
    let Some(views::Side::Read(state)) = beside.of(&MODIFIER_NAMES) else { return None };
    let t = &state.table;
    let row = t.position(&RowKey::new(modifier(options).to_string()))?;
    t.cell(row, t.column(NAME.key)?).text().and_then(TextValue::text).map(|name| name.as_str().to_owned())
}

pub fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<LanesModel>, views::Blocked> {
    let only = shown(options, beside)?;
    let drawn = lanes::lanes(&LOOK, beside, slice, hour, Some(&only), views::chart::legend_at(options), &[])?;
    let Some(name) = modifier_name(options, beside) else { return Ok(drawn) };
    let mut model = drawn.into_model();
    model.spec.0.scale.unit = Some(name.into());
    Valid::new(model).map_err(views::not_built)
}

pub fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<LanesModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let only = shown(options, beside)?;
    lanes::step_beside(&LOOK, beside, slice, model, gains, hour, Some(&only))
}

pub static MODIFIERS_VIEW: View = View {
    kind: "weather-by-region",
    view: "modifiers",
    title: "Weather By Region",
    group: "Air",
    label: "Modifiers",
    family: Family::HeatLanes,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE_PROMPT }),
    program: Program::HeatLanes(Stepping { project, step, trailing: views::chart::trailing }),
};
