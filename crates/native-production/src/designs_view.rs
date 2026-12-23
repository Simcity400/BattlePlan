use std::collections::BTreeMap;

use dataset::State;
use dataset::categories::{CATEGORY, CATEGORY_ART, CATEGORY_KEY, Category, Factory};
use dataset::rows::reason;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_data::model::{Cell, Valid};
use widget_data::{Text, TextValue, Value};
use widget_models::table::{MarkCell, TableBuilder, TableModel, TipLine, Who};

use crate::designs::{COST, CURRENT, CUSTOMISABLE, DESIGN_ART, DESIGN_NAME, DESIGNS, EQUIPMENT, FAMILY, MIO, MIO_ART, RELIABILITY, SPEED, STATE, as_listed};
use crate::organisations::{filter_country_rows, id_after_slot};

pub const SHOW_ALL: OptionSpec = OptionSpec { name: "all", label: "Show All Equipment", kind: OptionKind::Toggle { default: false } };

const OPTIONS: &[OptionSpec] = &[COUNTRY, SHOW_ALL];
const SHIP_OPTIONS: &[OptionSpec] = &[COUNTRY, OptionSpec { label: "Show All Ships", kind: OptionKind::Toggle { default: true }, ..SHOW_ALL }];
const READS: &[Read] = &[Read { dataset: &DESIGNS, params: &[("rows", views::Param::Owned(COUNTRY.name))] }];
const CHOOSE: &str = "Choose a country to see its designs.";
const MISSING: &str = "Equipment designs were not recorded";
const ABSENT: &str = "The recording holds no reading for this design at this hour.";
const HEADING: &str = "A production category heading";
const OBSOLETE: &str = "Obsolete";
const CURRENT_WORD: &str = "Current";
const NOT_CUSTOMISABLE: &str = "Whether the game lets this country customise its designs is not recorded at this hour";

pub const DETAIL: &str = "game:equipment-designer";
pub const SUBJECT: &str = "design:";

struct Row {
    at: usize,
    current: bool,
    editable: bool,
}

fn designs_table<const SHIPS_ONLY: bool>(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    let filtered = filter_country_rows(state, tag)?;
    let t = &filtered.table;
    let column = |key: &str| t.column(key).ok_or_else(|| MISSING.to_owned());
    let (name, art, equipment, state_col, customisable) = (column(DESIGN_NAME.key).map_err(views::not_recorded)?, column(DESIGN_ART.key).map_err(views::not_recorded)?, column(EQUIPMENT.key).map_err(views::not_recorded)?, column(STATE.key).map_err(views::not_recorded)?, column(CUSTOMISABLE.key).map_err(views::not_recorded)?);
    let (category, category_art, category_key) = (column(CATEGORY.key).map_err(views::not_recorded)?, column(CATEGORY_ART.key).map_err(views::not_recorded)?, column(CATEGORY_KEY.key).map_err(views::not_recorded)?);
    let (cost, reliability, speed) = (column(COST.key).map_err(views::not_recorded)?, column(RELIABILITY.key).map_err(views::not_recorded)?, column(SPEED.key).map_err(views::not_recorded)?);
    let family = column(FAMILY.key).map_err(views::not_recorded)?;
    let absent = reason(ABSENT);
    let value = |row: usize, at: usize| t.cell(row, at).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone()));
    let text = |row: usize, at: usize| match t.cell(row, at) {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(absent.clone()),
    };
    let type_of = |row: usize| if text(row, family).text().is_some() { family } else { equipment };
    let format = |at: usize| t.columns()[at].format.clone();
    let mut b = TableBuilder::new(hour);
    b.media_rows().noun("Design", "Designs");
    let (mio, mio_art) = (column(MIO.key).map_err(views::not_recorded)?, column(MIO_ART.key).map_err(views::not_recorded)?);
    let who = b.who("item", "Design").pinned().id();
    let company = b.mark(MIO.key, MIO.label).short("MIO");
    let company = if SHIPS_ONLY { company.optional() } else { company }.id();
    let cost_col = b.figure(COST.key, COST.label, format(cost)).unit("IC").priority(1).absent(absent.clone()).id();
    let reliability_col = b.figure(RELIABILITY.key, RELIABILITY.label, format(reliability)).priority(2).absent(absent.clone()).id();
    let speed_col = b.figure(SPEED.key, SPEED.label, format(speed)).priority(3).absent(absent.clone());
    let speed_col = if SHIPS_ONLY { speed_col.unit("kn").optional() } else { speed_col.unit("km/h") }.id();
    b.product_order();
    let all = options.toggle(SHOW_ALL.name);
    let mut unknown = None;
    let mut groups: BTreeMap<(usize, String), Vec<Row>> = BTreeMap::new();
    for at in 0..t.len() {
        let token = text(at, category_key).text().map(|key| key.as_str().to_owned()).unwrap_or_default();
        let order = Category::ORDER.iter().position(|known| known.token() == token).unwrap_or(Category::ORDER.len());
        if SHIPS_ONLY && Category::ORDER.get(order).is_none_or(|kind| kind.factory() != Factory::Dockyards) {
            continue;
        }
        let editable = match value(at, customisable) {
            Value::Known(_) => true,
            Value::Zero if all => false,
            Value::Zero => continue,
            _ if all => false,
            other => {
                unknown.get_or_insert_with(|| other.reason().map_or_else(|| NOT_CUSTOMISABLE.to_owned(), |why| why.as_str().to_owned()));
                continue;
            }
        };
        let current = text(at, state_col).text().is_some_and(|state| state.as_str() == CURRENT);
        let token = match Category::ORDER.get(order) {
            Some(category) if category.lumps_types() => format!("{token}:{}", text(at, type_of(at)).text().map_or("", Text::as_str)),
            _ => token,
        };
        groups.entry((order, token)).or_default().push(Row { at, current, editable });
    }
    if let Some(why) = unknown {
        b.warn(&why);
    }
    let obsolete: usize = groups.values().map(|rows| rows.iter().filter(|row| !row.current).count()).sum();
    let current = groups.values().map(Vec::len).sum::<usize>() - obsolete;
    let listed = || groups.values().flatten().map(|row| text(row.at, mio));
    let by_company = listed().filter(|name| matches!(name, TextValue::Known(_) | TextValue::Partial { .. })).count();
    let editable = if all { groups.values().flatten().filter(|row| row.editable).count() } else { 0 };
    let counts = [(current, "Current"), (obsolete, "Obsolete"), (editable, "Customisable"), (by_company, "By MIOs")];
    b.end_note(&counts.into_iter().filter(|(n, _)| *n > 0).map(|(n, word)| format!("{n} {word}")).collect::<Vec<_>>().join(" \u{b7} "));
    if groups.is_empty() {
        b.empty(if all { "No Designs" } else { "No Customisable Designs" });
    }
    let na = || Value::NotApplicable(reason(HEADING));
    let heading = |b: &mut TableBuilder, key: &str, who_cell: Who, parent: Option<&str>| {
        let r = b.row(key).who(who, who_cell).blank(company).value(cost_col, na()).value(reliability_col, na()).value(speed_col, na()).branch();
        match parent {
            Some(parent) => r.parent(parent),
            None => r.open(),
        };
    };
    for ((order, token), rows) in &groups {
        let first = rows[0].at;
        let lifted = Category::ORDER.get(*order).is_some_and(|category| category.lumps_types());
        let (heading_name, heading_art) = if lifted { (type_of(first), art) } else { (category, category_art) };
        let group = format!("category:{token}");
        let mut label = Who::new(text(first, heading_name)).note(&format!("{} {CURRENT_WORD}", rows.iter().filter(|row| row.current).count()));
        if let Cell::Art(a) = t.cell(first, heading_art) {
            label = label.art(a.clone());
        }
        heading(&mut b, &group, label, None);
        let obsolete = rows.iter().filter(|row| !row.current).count();
        let folded = format!("{group}/obsolete");
        let (current, old): (Vec<&Row>, Vec<&Row>) = rows.iter().partition(|row| row.current);
        let mut opened = false;
        for row in current.into_iter().chain(old) {
            if !row.current && !std::mem::replace(&mut opened, true) {
                heading(&mut b, &folded, Who::new(known(OBSOLETE)).note(&obsolete.to_string()), Some(&group));
            }
            let i = row.at;
            let key = t.rows()[i].key.as_str();
            let (design_name, kind) = (text(i, name), text(i, equipment));
            let mut design = Who::new(design_name.clone());
            if kind.text() != design_name.text() {
                design = design.sub(kind.clone());
            }
            if let Cell::Art(a) = t.cell(i, art) {
                design = design.art(a.clone());
            }
            let mut r = b.row(key).who(who, design);
            r = match t.cell(i, mio_art) {
                Cell::Art(a) => r.mark(company, MarkCell::Art(a.clone())),
                _ => r.blank(company),
            };
            let named_for_it = kind.text().is_some() && kind.text() == design_name.text();
            let mut tips = Vec::with_capacity(3);
            if !named_for_it {
                tips.push(TipLine::text(EQUIPMENT.label, kind).of_sub());
            }
            tips.push(TipLine::text(STATE.label, text(i, state_col)));
            if !matches!(text(i, mio), TextValue::NotApplicable(_)) {
                tips.push(TipLine::text("MIO", text(i, mio)));
            }
            tips[0].divider = true;
            r = r
                .value(cost_col, value(i, cost))
                .value(reliability_col, as_listed(value(i, reliability)))
                .value(speed_col, as_listed(value(i, speed)))
                .tips(tips)
                .parent(if row.current { &group } else { &folded });
            if !row.current {
                r = r.muted();
            }
            r = r.collect(crate::design_comparison::KIND, crate::design_comparison::DESIGNS_OPTION.name);
            if let Some(id) = id_after_slot(key).filter(|_| row.editable) {
                r.detail(DETAIL, "Equipment Designer", &format!("{SUBJECT}{id}"));
            }
        }
    }
    b.build().map_err(views::not_built)
}

fn known(text: &str) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason(MISSING)), TextValue::Known)
}

pub static DEFAULT: View = View {
    kind: "equipment-designs",
    view: "default",
    title: "Equipment Designs",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(designs_table::<false>)),
};

pub static SHIPS: View = View {
    kind: "ship-designs",
    title: "Ship Designs",
    options: SHIP_OPTIONS,
    program: Program::Stamped(views::Stamped::Table(designs_table::<true>)),
    ..DEFAULT
};
