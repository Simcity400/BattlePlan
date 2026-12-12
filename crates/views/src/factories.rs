use std::sync::Arc;

use dataset::State;
use dataset::catalogue::FACTORY_GROUPS;
use dataset::factories::FACTORY_TYPES;
use widget_models::bars::{BarsBuilder, BarsModel, Bind, Measure, Parts, Who};
use widget_data::model::{Cell, Paint};
use widget_data::missing::DASH;
use widget_data::value::Direction;
use widget_data::{Reason, TextValue, Value};

use crate::common::{COUNTRIES, COUNTRY, FOLLOW, TOP, countries};
use crate::{Choose, Family, OptionKind, OptionSpec, Options, Program, Read, View};

pub(crate) const MODE: OptionSpec = OptionSpec {
    name: "mode",
    label: crate::MEASURE,
    kind: OptionKind::Choice { choices: &[("available", "Available"), ("built", "Built"), ("top-bar", "Top Bar")], default: "available" },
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
pub const DETAIL: &str = "economy:factory-parts";

fn chosen(o: &Options) -> &'static [usize] {
    FACTORY_TYPES.iter().find(|(key, _)| *key == o.choice(TYPES.name)).map_or(&[0, 1, 2], |(_, groups)| groups)
}

fn total(o: &Options) -> String {
    format!("{}.{}", o.choice(TYPES.name), o.choice(MODE.name))
}

const BUILT: &str = "built";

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
    Bind { ranks: true, hatched, summed: true, unit: Some(Arc::from(UNIT)), detail: Some(Arc::from(DETAIL)), ..countries(Bind::new(measure), o) }
}

const UNIT: &str = "Factories";

fn mix(o: &Options) -> Bind {
    let unit = Some(Arc::from(UNIT));
    match damaged(o, true) {
        Some((parts, hatched)) => Bind { hatched, unit, summed: true, detail: Some(Arc::from(DETAIL)), ..crate::common::mixed(Bind::shares(&total(o), parts), o) },
        None => Bind { unit, summed: true, detail: Some(Arc::from(DETAIL)), ..crate::common::mixed(Bind::shares(&total(o), groups(o)), o) },
    }
}

pub static RACE: View = View {
    kind: "factories",
    view: "race",
    title: "Factories",
    group: "Economy",
    label: "Race",
    family: Family::Bars,
    reads: READS,
    options: &[MODE, TYPES, SPLIT, TOP, FOLLOW, COUNTRIES, crate::chart::legend_with(SPLIT.name), crate::chart::HIDDEN],
    choose: None,
    program: Program::Bars(race),
};

pub static MIX: View = View {
    kind: "factories",
    view: "mix",
    title: "Factories",
    group: "Economy",
    label: "Mix",
    family: Family::Bars,
    reads: READS,
    options: &[MODE, TYPES, TOP, FOLLOW, COUNTRIES, crate::chart::MIX_CHART[0], crate::chart::MIX_CHART[1], crate::chart::LEGEND, crate::chart::HIDDEN],
    choose: None,
    program: Program::Bars(mix),
};

const NO_COUNTRY: &str = "Choose a country to see its factories";

fn one_country(o: &Options, state: &State, _: &crate::Population, _: &crate::Beside<'_>, hour: i32) -> Result<widget_data::model::Valid<BarsModel>, crate::Blocked> {
    let tag = o.country(COUNTRY.name).ok_or_else(crate::common::choose_country)?;
    let table = &state.table;
    let row = dataset::rows::holder(table, tag).map_err(|_| crate::common::shared_tag())?.ok_or_else(|| format!("The recording holds no factories for {tag} at this hour")).map_err(crate::not_recorded)?;
    let mode = o.choice(MODE.name);
    let total = table.column(&format!("all.{mode}")).ok_or("Factory totals were not recorded").map_err(crate::not_recorded)?;
    let spec = &table.columns()[total];
    let mut b = BarsBuilder::race(hour, &spec.label, spec.format.clone());
    for (slot, group) in FACTORY_GROUPS.iter().enumerate() {
        let column = table.column(&format!("{group}.{mode}")).ok_or("This factory group was not recorded").map_err(crate::not_recorded)?;
        let label = &table.columns()[column].label;
        let name = TextValue::from_option(Some(&**label).filter(|label| *label != DASH), Reason::new("The recording holds no name for this factory group.").expect("fixed reason"));
        let value = table.cell(row, column).value().cloned().unwrap_or_else(|| Value::NotRecorded(Reason::new("not recorded").expect("fixed reason")));
        b.row(group, Who::new(name, Paint::Series(u8::try_from(slot).unwrap_or(0))), value);
    }
    if let Some(Cell::Text(name)) = table.column("name").map(|c| table.cell(row, c)) {
        b.caption(name.clone(), None);
    }
    b.sorted(Direction::Descending);
    b.build().map_err(crate::not_built)
}

pub static COUNTRY_VIEW: View = View {
    kind: "factories",
    view: "country",
    title: "Factories",
    group: "Economy",
    label: "One Country",
    family: Family::Bars,
    reads: READS,
    options: &[COUNTRY, MODE],
    program: Program::Stamped(crate::Stamped::Bars(one_country)),
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
};
