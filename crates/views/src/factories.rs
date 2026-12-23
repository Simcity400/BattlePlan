use std::sync::Arc;

use dataset::State;
use dataset::catalogue::FACTORY_GROUPS;
use dataset::factories::{CIVILIAN_USES, FACTORY_FLOWS, FACTORY_TYPES};
use widget_data::drill::{Into, Sibling};
use widget_data::hold::HeldOption;
use widget_data::missing::BLANK_VALUE;
use widget_data::model::{Cell, Paint, RowKey, Valid};
use widget_data::{Drillable, Format, Reason, TextValue, Value};
use widget_models::bars::{AxisChoice, BarsBuilder, BarsModel, Bind, Measure, PartSpec, Parts, Who};
use widget_models::time_chart::{Form, Role, TimeChartModel};

use crate::common::{COUNTRIES, COUNTRY, FOLLOW, TOP, countries};
use crate::series::{self, Lines, Look, Names};
use crate::{Choose, Family, OptionKind, OptionSpec, Options, Program, Read, View};

pub(crate) const MODE: OptionSpec = OptionSpec {
    name: "mode",
    label: crate::MEASURE,
    kind: OptionKind::Measure { choices: &MODE_LABELS, default: "available" },
};
pub(crate) const TYPES: OptionSpec = OptionSpec {
    name: "types",
    label: "Factory Types",
    kind: OptionKind::Choice {
        choices: &[
            ("all", "All Types"),
            ("military", "Military"),
            ("naval", "Naval"),
            ("civilian", "Civilian"),
            ("military+naval", concat!("Military", " And Naval")),
            ("military+civilian", concat!("Military", " And Civilian")),
            ("naval+civilian", concat!("Naval", " And Civilian")),
        ],
        default: "all",
    },
};
const SPLIT: OptionSpec = OptionSpec { name: "split", label: "Split Bars By Type", kind: OptionKind::Toggle { default: false } };
const READS: &[Read] = &[Read { dataset: &dataset::catalogue::FACTORIES, params: &[] }];

fn chosen(o: &Options) -> &'static [usize] {
    FACTORY_TYPES.iter().find(|(key, _)| *key == o.choice(TYPES.name)).map_or(&[0, 1, 2], |(_, groups)| groups)
}

fn total(o: &Options) -> String {
    format!("{}.{}", o.choice(TYPES.name), o.choice(MODE.name))
}

const BUILT: &str = "built";
const MODE_AVAILABLE: &str = "available";
const DAMAGED: &str = "damaged";

fn groups(o: &Options) -> Parts {
    let mode = o.choice(MODE.name);
    if mode == BUILT {
        return Parts::Columns(chosen(o).iter().map(|&g| Arc::from(format!("{}.{mode}", FACTORY_GROUPS[g]))).collect());
    }
    let own = chosen(o).iter().map(|&g| Arc::from(format!("{}.own-{mode}", FACTORY_GROUPS[g])));
    Parts::Columns(own.chain([Arc::from(format!("{}.received", o.choice(TYPES.name)))]).collect())
}

fn damaged(o: &Options, split: bool) -> Option<(Parts, Vec<Arc<str>>)> {
    if o.choice(MODE.name) != BUILT {
        return None;
    }
    let sets: Vec<&str> = match split {
        true => chosen(o).iter().map(|&g| FACTORY_GROUPS[g]).collect(),
        false => vec![o.choice(TYPES.name)],
    };
    let hurt: Vec<Arc<str>> = sets.iter().map(|set| Arc::from(format!("{set}.damaged"))).collect();
    let parts = sets.iter().zip(&hurt).flat_map(|(set, hurt)| [Arc::from(format!("{set}.intact")), Arc::clone(hurt)]).collect();
    Some((Parts::Columns(parts), hurt))
}

fn race(o: &Options) -> Bind {
    let total: Arc<str> = Arc::from(total(o));
    let split = o.toggle(SPLIT.name);
    let (measure, hatched) = match (damaged(o, split), split) {
        (Some((parts, hatched)), _) => (Measure::RaceParts { value: total, parts }, hatched),
        (None, true) => (Measure::RaceParts { value: total, parts: groups(o) }, Vec::new()),
        (None, false) => (Measure::Race { value: total }, Vec::new()),
    };
    Bind { ranks: true, hatched, summed: true, unit: Some(Arc::from(UNIT)), ..countries(Bind::new(measure), o) }
}

const UNIT: &str = "Factories";
const GROUP_UNITS: [&str; 3] = ["Military Factories", "Naval Dockyards", "Civilian Factories"];

fn mix(o: &Options) -> Bind {
    let unit = Some(Arc::from(UNIT));
    match damaged(o, true) {
        Some((parts, hatched)) => Bind { hatched, unit, summed: true, ..crate::common::mixed(Bind::shares(&total(o), parts), o) },
        None => Bind { unit, summed: true, ..crate::common::mixed(Bind::shares(&total(o), groups(o)), o) },
    }
}

const ABSENT: &str = "No factories recorded for this country";
const FROM: &str = "From";
const USED: &str = "Used";
const WHOLE: &str = "The breakdown shows every type";
const OWN: &str = dataset::factories::OWN_BUILT;
const SOURCES_VIEW: &str = "sources";

fn breakdown(o: &Options, state: &State, row: usize, under: Option<(Into, String)>, hour: i32) -> Result<Valid<BarsModel>, crate::Blocked> {
    let table = &state.table;
    let missing = || Value::NotRecorded(Reason::new(ABSENT).expect("fixed reason"));
    let value = |group: &str, part: &str| table.column(&format!("{group}.{part}")).and_then(|at| table.cell(row, at).value().cloned()).unwrap_or_else(missing);
    let group_name = |group: &str| table.column(&format!("{group}.{BUILT}")).map_or_else(|| Arc::from(BLANK_VALUE), |at| Arc::clone(&table.columns()[at].label));
    let [military, _, civilian] = FACTORY_GROUPS;
    let from = [OWN, FACTORY_FLOWS[0], FACTORY_FLOWS[1]];
    let used = [MODE_AVAILABLE, DAMAGED, FACTORY_FLOWS[2], FACTORY_FLOWS[3]];
    let mut groups = FACTORY_GROUPS;
    groups.sort_by_key(|group| std::cmp::Reverse(value(group, BUILT).measured()));
    let held = |side: &str, group: &str| -> Vec<&str> {
        match side {
            FROM => from.to_vec(),
            _ if group == civilian => used.iter().chain(&CIVILIAN_USES).copied().collect(),
            _ => used.to_vec(),
        }
    };
    let rows: Vec<(&str, &str)> = [FROM, USED].into_iter().flat_map(|side| groups.map(|group| (side, group))).collect();
    let empty = |part: &str| rows.iter().filter(|(side, group)| held(side, group).contains(&part)).all(|(_, group)| value(group, part).measured().is_some_and(|count| count.is_zero()));
    let drawn = from.iter().chain(&used).map(|part| (*part, military)).chain(CIVILIAN_USES.iter().map(|part| (*part, civilian)));
    let parts: Vec<PartSpec> = drawn
        .zip(0u8..)
        .filter(|((part, _), _)| !empty(part))
        .map(|((part, group), paint)| {
            let key = format!("{group}.{part}");
            let label = dataset::catalogue::FACTORIES.columns.iter().find(|column| column.key == key).map_or(BLANK_VALUE, |column| column.label);
            let spec = PartSpec::new(part, label, Paint::Series(paint));
            if part == DAMAGED { spec.hatched() } else { spec }
        })
        .collect();
    let mut b = BarsBuilder::race_with_parts(hour, UNIT, Format::Integer, &parts);
    b.axis(AxisChoice::Off).legend(crate::chart::legend_at(o)).hidden(o.rows(crate::chart::HIDDEN.name));
    let named = |group: &str| TextValue::from_option(Some(&*group_name(group)).filter(|name| *name != BLANK_VALUE), Reason::new(ABSENT).expect("fixed reason"));
    let mut into = Vec::new();
    let mut section = "";
    for (side, group) in rows.iter().copied() {
        let section_name = if side == FROM { "Sources" } else { "Uses" };
        if side != section {
            b.section(side, section_name);
            section = side;
        }
        let held = held(side, group);
        let split: Vec<(Arc<str>, Value)> = parts.iter().map(|part| (Arc::clone(&part.key), if held.contains(&&*part.key) { value(group, &part.key) } else { Value::Zero })).collect();
        let key: Arc<str> = Arc::from(format!("{side}/{group}"));
        b.row(&key, Who::unpainted(named(group)), value(group, BUILT)).parts(split);
        let name: Arc<str> = Arc::from(format!("{} {section_name}", group_name(group)));
        let view = Sibling::new(SOURCES_VIEW, &[(COUNTRY.name, table.rows()[row].key.as_str()), (GROUP.name, group), (SIDE.name, side)]);
        into.push((Arc::clone(&key), Into { ids: vec![key], name: Arc::clone(&name), title: name, view: Some(view) }));
    }
    if let Some(Cell::Text(name)) = table.column("name").map(|at| table.cell(row, at)) {
        let flag = table.column("art").and_then(|art| table.cell(row, art).art()).cloned();
        b.caption(name.clone(), under.as_ref().map(|(_, measured)| measured.as_str())).caption_flag(flag);
    }
    let under = under.map(|(into, _)| into);
    let mut model = b.finish().map_err(crate::not_built)?;
    let held = if under.is_some() { [MODE.name, TYPES.name, SPLIT.name, TOP.name, FOLLOW.name, COUNTRIES.name].map(|option| HeldOption { option: Arc::from(option), why: Arc::from(WHOLE) }).to_vec() } else { Vec::new() };
    model.spec.0.drill = Some(Drillable { trail: under.into_iter().collect(), parts: into, held, ..Drillable::default() });
    Valid::new(model).map_err(crate::not_built)
}

fn measured(o: &Options, state: &State, row: usize) -> String {
    let mode = MODE_LABELS.iter().find(|(key, _)| *key == o.choice(MODE.name)).map_or("", |(_, label)| *label);
    let value = state.table.column(&total(o)).and_then(|at| state.table.cell(row, at).value().cloned()).unwrap_or_else(|| Value::NotRecorded(Reason::new(ABSENT).expect("fixed reason")));
    format!("{mode} {}", widget_data::fact::printed(&value, &Format::Integer).drawn)
}

const MODE_LABELS: [(&str, &str); 2] = [("available", "Available"), ("built", "Built")];

fn country_name(state: &State, row: usize) -> Arc<str> {
    match state.table.column("name").map(|at| state.table.cell(row, at)) {
        Some(Cell::Text(name)) => name.text().map_or_else(|| Arc::clone(&state.table.rows()[row].key.0), |name| Arc::from(name.as_str())),
        _ => Arc::clone(&state.table.rows()[row].key.0),
    }
}

fn ranked(bind: Bind, o: &Options, state: &State, population: &crate::Population, beside: &crate::Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, crate::Blocked> {
    if let Some(step) = o.drill().and_then(|drill| drill.path.first()) {
        let key = step.strip_prefix(widget_data::drill::COUNTRY).unwrap_or(step);
        let row = state.table.position(&RowKey::from(key)).ok_or(ABSENT).map_err(crate::not_recorded)?;
        let name = country_name(state, row);
        let into = Into { ids: vec![Arc::clone(step)], name, title: Arc::from("Factory Breakdown"), view: None };
        return breakdown(o, state, row, Some((into, measured(o, state, row))), hour);
    }
    let crate::Population { refused, unplaced, breakdown } = population.clone();
    let bind = crate::common::followed(bind, o, beside);
    let mut model = widget_models::bars::project_population(&bind, &state.table, &widget_models::bars::Population { refused, unplaced, breakdown }, hour).map_err(crate::not_built)?.into_model();
    let name = state.table.column("name");
    let parts = model
        .rows
        .rows()
        .iter()
        .filter_map(|row| {
            let at = state.table.position(&row.key)?;
            let Cell::Text(named) = state.table.cell(at, name?) else { return None };
            let title: Arc<str> = Arc::from(named.text()?.as_str());
            Some((Arc::clone(&row.key.0), Into { ids: vec![Arc::from(format!("{}{}", widget_data::drill::COUNTRY, row.key.as_str()))], name: Arc::clone(&title), title, view: None }))
        })
        .collect();
    model.spec.0.drill = Some(Drillable { parts, ..Drillable::default() });
    Valid::new(model).map_err(crate::not_built)
}

fn race_at(o: &Options, state: &State, population: &crate::Population, beside: &crate::Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, crate::Blocked> {
    ranked(race(o), o, state, population, beside, hour)
}

fn mix_at(o: &Options, state: &State, population: &crate::Population, beside: &crate::Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, crate::Blocked> {
    ranked(mix(o), o, state, population, beside, hour)
}

pub static RACE: View = View {
    kind: "factories",
    view: "race",
    title: "Factories",
    label: "Race",
    family: Family::Bars,
    reads: READS,
    options: &[MODE, TYPES, SPLIT, TOP, FOLLOW, COUNTRIES, crate::chart::LEGEND, crate::chart::HIDDEN],
    choose: None,
    program: Program::BarsAt(race_at),
};

pub static MIX: View = View {
    kind: "factories",
    view: "mix",
    title: "Factories",
    label: "Mix",
    family: Family::Bars,
    reads: READS,
    options: &[MODE, TYPES, TOP, FOLLOW, COUNTRIES, crate::chart::MIX_CHART[0], crate::chart::MIX_CHART[1], crate::chart::LEGEND, crate::chart::HIDDEN],
    choose: None,
    program: Program::BarsAt(mix_at),
};

const NO_COUNTRY: &str = "Choose a country to see its factories";

fn one_country(o: &Options, state: &State, _: &crate::Population, _: &crate::Beside<'_>, hour: i32) -> Result<widget_data::model::Valid<BarsModel>, crate::Blocked> {
    let tag = o.country(COUNTRY.name).ok_or_else(crate::common::choose_country)?;
    let row = dataset::rows::holder(&state.table, tag).map_err(|_| crate::common::shared_tag())?.ok_or(ABSENT).map_err(crate::not_recorded)?;
    breakdown(o, state, row, None, hour)
}

pub(crate) static COUNTRY_VIEW: View = View {
    kind: "factories",
    view: "country",
    title: "Factories",
    label: "One Country",
    family: Family::Bars,
    reads: READS,
    options: &[COUNTRY, crate::chart::LEGEND, crate::chart::HIDDEN],
    program: Program::Stamped(crate::Stamped::Bars(one_country)),
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
};

const GROUP: OptionSpec = OptionSpec {
    name: "group",
    label: "Factory Type",
    kind: OptionKind::Choice { choices: &[("military", "Military"), ("naval", "Naval"), ("civilian", "Civilian")], default: "civilian" },
};
const SIDE: OptionSpec = OptionSpec { name: "side", label: "Show", kind: OptionKind::Choice { choices: &[(FROM, FROM), (USED, USED)], default: USED } };

const fn painted() -> [(u32, Paint); 7 * 3 + 5] {
    use dataset::factories::{available_part, damaged_part, flow_part, own_built_part, use_part};
    let mut out = [(0, Paint::Series(0)); 7 * 3 + 5];
    let mut group = 0;
    while group < 3 {
        let parts = [own_built_part(group), flow_part(group, 0), flow_part(group, 1), available_part(group), damaged_part(group), flow_part(group, 2), flow_part(group, 3)];
        let mut at = 0;
        while at < parts.len() {
            out[group * 7 + at] = (parts[at], Paint::Series(at as u8));
            at += 1;
        }
        group += 1;
    }
    let mut used = 0;
    while used < 5 {
        out[7 * 3 + used] = (use_part(used), Paint::Series(7 + used as u8));
        used += 1;
    }
    out
}

const fn drawn<const N: usize>(painted: &[(u32, Paint)], from: usize) -> [(u32, Role); N] {
    let mut out = [(0, Role::Primary); N];
    let mut at = 0;
    while at < N {
        out[at] = (painted[from + at].0, Role::Primary);
        at += 1;
    }
    out
}

static PAINTED: [(u32, Paint); 7 * 3 + 5] = painted();
static FROM_DRAWN: [[(u32, Role); 3]; 3] = [drawn(&PAINTED, 0), drawn(&PAINTED, 7), drawn(&PAINTED, 14)];
static USED_DRAWN: [[(u32, Role); 4]; 2] = [drawn(&PAINTED, 3), drawn(&PAINTED, 10)];
static CIVILIAN_USED: [(u32, Role); 9] = drawn(&PAINTED, 17);

const fn stacked(drawn: &'static [(u32, Role)]) -> series::Parts {
    series::Parts { names: Names::Painted(&dataset::catalogue::FACTORIES, &PAINTED), form: Form::Stacked, area: true, drawn }
}

static SOURCES: [series::Parts; 6] = [stacked(&FROM_DRAWN[0]), stacked(&FROM_DRAWN[1]), stacked(&FROM_DRAWN[2]), stacked(&USED_DRAWN[0]), stacked(&USED_DRAWN[1]), stacked(&CIVILIAN_USED)];

const LOOK: Look = Look { measure: UNIT, format: Format::Integer, decimals: 0, step: true, absent: dataset::factories::ABSENT };

fn sources(o: &Options, beside: &crate::Beside<'_>) -> Lines {
    let group = FACTORY_GROUPS.iter().position(|key| *key == o.choice(GROUP.name)).unwrap_or(2);
    let parts = &SOURCES[if o.choice(SIDE.name) == FROM { group } else { 3 + group }];
    Lines::parts(o, beside, parts).unit(GROUP_UNITS[group])
}

fn sources_chart(o: &Options, slice: &crate::Slice, beside: &crate::Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, crate::Blocked> {
    series::chart(&LOOK, &sources(o, beside), slice, hour)
}

fn sources_step(o: &Options, slice: &crate::Slice, beside: &crate::Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, crate::Gain)], hour: i32) -> Result<(), crate::Blocked> {
    series::step(&LOOK, &sources(o, beside), slice, model, gains, hour)
}

const AREA: [OptionSpec; 6] = crate::chart::area_counts(crate::chart::COUNT);

pub(crate) static SOURCES_OVER_TIME: View = View {
    kind: "factories",
    view: SOURCES_VIEW,
    title: "Factories",
    label: "One Country Over Time",
    family: Family::TimeChart,
    reads: &[Read { dataset: &dataset::catalogue::FACTORIES, params: &[] }, series::HOLDERS],
    options: &[COUNTRY, GROUP, SIDE, AREA[0], AREA[1], AREA[2], AREA[3], AREA[4], AREA[5], crate::chart::LEGEND, crate::chart::HIDDEN],
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
    program: Program::TimeChart(crate::Stepping { project: sources_chart, step: sources_step, trailing: crate::chart::trailing }),
};
