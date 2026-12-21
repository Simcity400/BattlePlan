use std::collections::BTreeMap;

use dataset::State;
use dataset::categories::{Category, Factory};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, Options, Param, Population, Program, Read, Stamped, View};
use widget_data::model::Valid;
use widget_data::{Art, Direction, Format};
use widget_models::table::{TableBuilder, TableModel, Who};

use super::{Leaf, Produced, Purpose, Sum, qualified, text};
use crate::detail::produced::{PRODUCED_MODELS, TYPE_KEY};
use crate::produced::REFITS;
use crate::produced_types::TYPES;
use crate::produced_view::types_state;
use crate::spending_views::SCOPE;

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

fn table(factory: Factory, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    let produced = Produced::read(state, hour).map_err(views::not_recorded)?;
    let mut held = produced.countries.iter().enumerate().filter(|(_, c)| c.key.split('#').next() == Some(tag));
    let (owner, country) = held.next().ok_or_else(|| views::not_recorded("No production record for this country at this hour."))?;
    if held.next().is_some() {
        return Err(views::common::shared_tag());
    }
    if let Some(why) = country.unrecorded {
        return Err(views::not_recorded(why));
    }

    let mut types = BTreeMap::<usize, ByType>::new();
    for line in &produced.leaves {
        let design = &produced.designs[line.design];
        let category = produced.kinds[design.kind].category;
        if design.country != owner || category.factory() != factory {
            continue;
        }
        if factory == Factory::Military && matches!((options.choice(SCOPE.name), category), ("land", Category::Air) | ("air", Category::Land | Category::Armor)) {
            continue;
        }
        let group = types.entry(design.kind).or_default();
        group.total.add(line);
        group.designs.entry(line.design).or_default().add(line);
    }

    let mut b = TableBuilder::new(hour);
    let (item, unit, rework) = match factory {
        Factory::Military => ("Equipment", "Units", "Conversion IC"),
        Factory::Dockyards => ("Ship Type", "Ships", "Refit IC"),
    };
    b.noun("Type", "Types");
    let first = b.who("type", item).pinned().trim_art().id();
    let made = b.figure("new", &format!("New {unit}"), Format::Integer).short("New").unit(unit).keep().id();
    let spent = b.figure("spent", "Total IC", Format::Integer).short("IC").unit("IC").bars().keep().id();
    let changed = b.figure("rework", rework, Format::Integer).unit("IC").priority(3).id();
    b.sort(spent, Direction::Descending);
    if country.uncategorised {
        b.warn("Some designs have no recorded production category and could not be included.");
    }
    if types.is_empty() {
        b.empty("No Production");
    }
    let value = |sum: &Sum| qualified(sum.value(), country.missed.as_ref());
    let icons = type_art(beside);
    for (kind, group) in types {
        let ty = &produced.kinds[kind];
        let key = format!("{}/{}", ty.category.token(), ty.key);
        let mut label = Who::new(ty.name.clone());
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

fn equipment(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    table(Factory::Military, options, state, beside, hour)
}

fn ships(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    table(Factory::Dockyards, options, state, beside, hour)
}

pub static EQUIPMENT: View = View {
    kind: "equipment-produced",
    view: "country",
    title: "Equipment Produced",
    label: "One Country",
    family: Family::Table,
    reads: &[Read { dataset: &PRODUCED_MODELS, params: &[] }, Read { dataset: &TYPES, params: &[(REFITS.name, Param::Fixed("with"))] }],
    options: &[COUNTRY, SCOPE],
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see what it produced." }),
    program: Program::Stamped(Stamped::Table(equipment)),
};

pub static SHIPS: View = View {
    kind: "ships-produced",
    title: "Ships Produced",
    options: &[COUNTRY],
    program: Program::Stamped(Stamped::Table(ships)),
    ..EQUIPMENT
};
