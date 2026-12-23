use std::collections::BTreeMap;

use dataset::State;
use dataset::categories::{Category, Factory};
use views::breakdown::{self, Look, Part, Parts, Setup};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, Options, Param, Population, Program, Read, Stamped, View};
use widget_data::model::Valid;
use widget_data::{Art, Direction, Format, NumberFormat, TextValue};
use widget_models::breakdown::{BreakdownModel, Form, Who as RingWho};
use widget_models::table::{TableBuilder, TableModel, Who};

use super::{Country, Leaf, Produced, Purpose, Sum, qualified, text};
use crate::detail::produced::{PRODUCED_MODELS, TYPE_KEY};
use crate::organisations::known_text;
use crate::produced::REFITS;
use crate::produced_types::TYPES;
use crate::produced_view::types_state;
use crate::spending_views::SCOPE;

const CHOOSE: &str = "Choose a country to see what it produced.";
const NO_RECORD: &str = "No production record for this country at this hour.";
const UNCATEGORISED: &str = "Some designs have no recorded production category and could not be included.";
const PRODUCTION: Look = Look::country("Equipment Produced", "Produced", CHOOSE, NO_RECORD).unit("IC");

#[derive(Default)]
struct Output {
    units: Sum,
    spent: Sum,
    rework: Sum,
}

impl Output {
    fn add(&mut self, line: &Leaf) {
        self.spent.add(&line.ic);
        match line.purpose {
            Purpose::New => self.units.add(&line.units),
            Purpose::Conversions => self.rework.add(&line.ic),
        }
    }

    fn part(&self, key: String, name: &TextValue, art: Option<&Art>, country: &Country) -> Part {
        let mut who = RingWho::unpainted(name.clone());
        who.art = art.cloned();
        let mut part = Part::new(key, who, qualified(self.spent.value(), country.missed.as_ref()));
        part.count = Some(qualified(self.units.value(), country.missed.as_ref()));
        part
    }
}

#[derive(Default)]
struct ByType {
    total: Output,
    designs: BTreeMap<usize, Output>,
}

fn type_art<'a>(beside: &Beside<'a>) -> BTreeMap<&'a str, &'a Art> {
    let Some(types) = types_state(beside) else { return BTreeMap::new() };
    let table = &types.table;
    let (Some(key), Some(art)) = (table.column(TYPE_KEY.key), table.column(dataset::ART.key)) else { return BTreeMap::new() };
    table.rows().iter().filter_map(|row| Some((text(&row.cells[key])?, row.cells[art].art()?))).collect()
}

fn by_type<'a>(factory: Factory, options: &Options, produced: &'a Produced) -> Result<(&'a Country, BTreeMap<usize, ByType>), views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    let mut held = produced.countries.iter().enumerate().filter(|(_, c)| c.key.split('#').next() == Some(tag));
    let (owner, country) = held.next().ok_or_else(|| views::not_recorded(NO_RECORD))?;
    if held.next().is_some() {
        return Err(views::common::shared_tag());
    }
    if let Some(why) = country.unrecorded {
        return Err(views::not_recorded(why));
    }

    let scope = options.choice(SCOPE.name);
    let mut types = BTreeMap::<usize, ByType>::new();
    for line in &produced.leaves {
        let design = &produced.designs[line.design];
        let category = produced.kinds[design.kind].category;
        if design.country != owner || category.factory() != factory {
            continue;
        }
        if factory == Factory::Military && matches!((scope, category), ("land", Category::Air) | ("air", Category::Land | Category::Armor)) {
            continue;
        }
        let group = types.entry(design.kind).or_default();
        group.total.add(line);
        group.designs.entry(line.design).or_default().add(line);
    }
    Ok((country, types))
}

fn empty_label(factory: Factory, scope: &str, incomplete: bool) -> &'static str {
    let (nothing, missing) = match (factory, scope) {
        (Factory::Dockyards, _) => ("No Ships Produced", "No Ship Production Recorded"),
        (Factory::Military, "air") => ("No Air Equipment Produced", "No Air Production Recorded"),
        (Factory::Military, "land") => ("No Land Equipment Produced", "No Land Production Recorded"),
        (Factory::Military, _) => ("No Equipment Produced", "No Equipment Production Recorded"),
    };
    if incomplete { missing } else { nothing }
}

fn table(factory: Factory, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let produced = Produced::read(state, hour).map_err(views::not_recorded)?;
    let (country, types) = by_type(factory, options, &produced)?;
    let mut b = TableBuilder::new(hour);
    let (item, unit, rework) = match factory {
        Factory::Military => ("Equipment", "Units", "Conversion IC"),
        Factory::Dockyards => ("Ship Type", "Ships", "Refit IC"),
    };
    b.noun("Type", "Types").media_rows();
    let first = b.who("type", item).pinned().trim_art().id();
    let made = b.figure("new", &format!("New {unit}"), Format::Integer).short("New").unit(unit).keep().id();
    let spent = b.figure("spent", "Total IC", Format::Integer).short("IC").unit("IC").bars().keep().id();
    let changed = b.figure("rework", rework, Format::Integer).unit("IC").priority(3).id();
    b.sort(spent, Direction::Descending);
    if country.uncategorised {
        b.warn(UNCATEGORISED);
    }
    if types.is_empty() {
        b.empty(empty_label(factory, options.choice(SCOPE.name), country.missed.is_some() || country.uncategorised));
    }
    let value = |sum: &Sum| qualified(sum.value(), country.missed.as_ref());
    let icons = type_art(beside);
    for (kind, group) in types {
        let ty = &produced.kinds[kind];
        let key = format!("{}/{}", ty.category.token(), ty.key);
        let designs = widget_data::format::counted(group.designs.len(), "Design", "Designs");
        let mut label = Who::new(ty.name.clone()).sub(known_text(&designs));
        if let Some(&art) = icons.get(ty.key.as_ref()) {
            label = label.art(art.clone());
        }
        b.row(&key).who(first, label).value(made, value(&group.total.units)).value(spent, value(&group.total.spent)).value(changed, value(&group.total.rework)).branch();
        for (index, output) in group.designs {
            let design = &produced.designs[index];
            let mut label = Who::new(design.name.clone());
            if let Some(art) = &design.art {
                label = label.art(art.clone());
            }
            b.row(&format!("{key}/{}", design.variant)).who(first, label).value(made, value(&output.units)).value(spent, value(&output.spent)).value(changed, value(&output.rework)).parent(&key);
        }
    }
    b.build().map_err(views::not_built)
}

fn ring(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    let produced = Produced::read(state, hour).map_err(views::not_recorded)?;
    let (country, types) = by_type(Factory::Military, options, &produced)?;
    let scope = options.choice(SCOPE.name);
    let icons = type_art(beside);
    let mut total = Sum::default();
    if country.uncategorised {
        total.at_least(UNCATEGORISED);
    }
    let mut parts = Vec::new();
    for (kind, group) in types {
        let ty = &produced.kinds[kind];
        let key = format!("{}/{}", ty.category.token(), ty.key);
        let mut part = group.total.part(key, &ty.name, icons.get(ty.key.as_ref()).copied(), country);
        total.add(&part.value);
        if part.value.is_nothing() {
            continue;
        }
        for (index, output) in group.designs {
            let design = &produced.designs[index];
            let child = output.part(design.variant.to_string(), &design.name, design.art.as_ref(), country);
            if !child.value.is_nothing() {
                part.children.push(child);
            }
        }
        parts.push(part);
    }
    let whole = qualified(total.value(), country.missed.as_ref());
    let mut out = Parts::new(Format::Number(NumberFormat::new(0)), whole);
    out.count_label = Some(("New Units", None));
    if out.whole.is_nothing() || out.whole.is_absent() {
        out.empty = Some(empty_label(Factory::Military, scope, !out.whole.is_zero()).to_owned());
    } else {
        out.parts = parts;
    }
    let basis = format!("{}:{scope}", country.key);
    breakdown::build(&PRODUCTION, &Setup { form: Form::Ring, basis: &basis, hierarchy: "type" }, options, out, hour)
}

fn equipment(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    table(Factory::Military, options, state, beside, hour)
}

fn ships(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    table(Factory::Dockyards, options, state, beside, hour)
}

pub static EQUIPMENT: View = View {
    kind: "equipment-produced",
    view: "country",
    title: PRODUCTION.title,
    label: "One Country",
    family: Family::Table,
    reads: &[Read { dataset: &PRODUCED_MODELS, params: &[] }, Read { dataset: &TYPES, params: &[(REFITS.name, Param::Fixed("with"))] }],
    options: &[COUNTRY, SCOPE],
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(Stamped::Table(equipment)),
};

pub(crate) static EQUIPMENT_RING: View = View {
    view: "ring",
    label: "Ring",
    family: Family::Breakdown,
    options: &[COUNTRY, SCOPE, breakdown::LABELS_ON_RING, breakdown::SHOW_LEGEND, views::chart::HIDDEN],
    program: Program::Stamped(Stamped::Breakdown(ring)),
    ..EQUIPMENT
};

pub static SHIPS: View = View {
    kind: "ships-produced",
    title: "Ships Produced",
    options: &[COUNTRY],
    program: Program::Stamped(Stamped::Table(ships)),
    ..EQUIPMENT
};
