use std::collections::{BTreeMap, HashMap};

use dataset::State;
use dataset::parts::{ART, NAME, VALUE};
use dataset::rows::reason;
use views::breakdown::{self, LABELS_ON_BAR, LABELS_ON_RING, Look, Part, Parts, Setup};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, View};
use widget_models::breakdown::{BreakdownModel, Form, Who};
use widget_data::model::{Cell, RowKey, Table, Valid};
use widget_data::{Bound, Fixed, Format, NumberFormat, TextValue, Value};

use crate::losses::{IC, LOSSES, NO_COST, SOURCE};
use crate::spending_views::{CATEGORY_NOT_RECORDED, categories_of, category_of};

pub const SCOPE: OptionSpec = OptionSpec {
    name: "scope",
    label: views::MEASURE,
    kind: OptionKind::Choice { choices: &[("all", "All Branches"), ("land", "Land"), ("air", "Air"), ("naval", "Naval")], default: "all" },
};
pub const SPLIT_BY: OptionSpec = OptionSpec { name: "splitBy", label: "Split By", kind: OptionKind::Choice { choices: &[("branch", "Branch"), ("cause", "Cause")], default: "branch" } };
pub const LAND_SOURCE: OptionSpec = OptionSpec {
    name: "land-source",
    label: "Land Losses",
    kind: OptionKind::Choice { choices: &[("destruction", "Every Destruction"), ("combat-log", "Game's Combat Log")], default: "destruction" },
};

const NONE_LOST: &str = "This country has lost no equipment up to this date";
const READS: &[Read] = &[Read { dataset: &LOSSES, params: &[(SOURCE.name, Param::Option(LAND_SOURCE.name))] }];
const CHOOSE: &str = "Choose a country to see its equipment losses.";
const NONE: &str = "Equipment losses hold no country";
const TITLE: &str = "Equipment Losses";
const LOOK: Look = Look::country(TITLE, "Lost", CHOOSE, NONE).unit("IC");

pub const ONE_BRANCH_SHOWN: &str = "One Branch Shown";
pub const LAND_ONLY: &str = "Land Losses Only";

pub fn greyed(kind: &str, option: &str, choice: Option<&str>, chosen: &dyn Fn(&str) -> Option<String>) -> Option<&'static str> {
    if kind != BASE.kind {
        return None;
    }
    let scope = chosen(SCOPE.name);
    if option == SPLIT_BY.name && choice == Some("branch") {
        return scope.is_some_and(|s| s != "all").then_some(ONE_BRANCH_SHOWN);
    }
    (option == LAND_SOURCE.name && scope.is_some_and(|s| s == "air" || s == "naval")).then_some(LAND_ONLY)
}

pub const FORMED_WITHOUT_IC: &str = "This recording's equipment losses were written without their production cost";
pub const BRANCH_NOT_RECORDED: &str = "Branch Not Recorded";
const MILITARY: &str = "Military Factories";
const DOCKYARDS: &str = "Dockyards";
pub const UNITS: &str = "Units";
pub const AVERAGE_COST: &str = "Average Production Cost";
const LAND: &str = "Land";
const AIR: &str = "Air";
const NAVAL: &str = "Naval";
const CONVOY: &str = "Convoy";

fn text(t: &Table, row: usize, column: Option<usize>) -> Option<String> {
    column.and_then(|c| t.cell(row, c).text()).and_then(TextValue::text).map(|s| s.as_str().to_owned())
}

pub fn unpriced(units: &str) -> String {
    format!("{units} lost units have no recorded production cost; the total counts only priced units")
}

struct Design {
    key: String,
    who: Who,
    units: Fixed,
    ic: Value,
}

struct Lost {
    cause: String,
    cause_name: String,
    ty: String,
    ty_name: String,
    branch: &'static str,
    category: (usize, String, TextValue, Option<widget_data::Art>),
    design: Design,
}

fn branch_of(key: &str) -> &'static str {
    use dataset::categories::Category;
    match Category::ORDER.into_iter().find(|c| c.token() == key) {
        Some(Category::Air) => AIR,
        Some(Category::Land | Category::Armor) => LAND,
        Some(_) => NAVAL,
        None => BRANCH_NOT_RECORDED,
    }
}

fn spent_on(factory: &str) -> Option<&'static str> {
    match factory {
        DOCKYARDS => Some("Dockyard IC Lost"),
        MILITARY => Some("Military Factory IC Lost"),
        _ => None,
    }
}

fn factory_of(branch: &str) -> &'static str {
    match branch {
        NAVAL => DOCKYARDS,
        LAND | AIR => MILITARY,
        _ => BRANCH_NOT_RECORDED,
    }
}

pub fn losses(form: Form, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    let t = &state.table;
    let owners: Vec<&RowKey> = t.rows().iter().map(|r| &r.key).filter(|k| !k.as_str().contains('/') && k.as_str().split('#').next() == Some(tag)).collect();
    let owner = match owners.as_slice() {
        [] => return Err(views::not_recorded(format!("{NONE} {tag} at this hour"))),
        [one] => one.as_str().to_owned(),
        _ => return Err(views::common::shared_tag()),
    };
    let (name_col, value_col, art_col, ic_col) = (t.column(NAME.key), t.column(VALUE), t.column(ART.key), t.column(IC.key));
    let names: HashMap<&str, String> = t.rows().iter().enumerate().filter_map(|(i, r)| text(t, i, name_col).map(|n| (r.key.as_str(), n))).collect();
    let cats = categories_of(state);
    let cat_of = |c: Option<&crate::spending_views::Cat>| c.map_or_else(|| crate::spending_views::Cat::unknown(None).parts(), |c| c.parts());
    let mut lost: Vec<Lost> = Vec::new();
    let prefix = format!("{owner}/");
    for (i, r) in t.rows().iter().enumerate() {
        let Some(rest) = r.key.as_str().strip_prefix(&prefix) else { continue };
        let parts: Vec<&str> = rest.split('/').collect();
        let value = value_col.and_then(|c| t.cell(i, c).value()).cloned().unwrap_or_else(|| Value::NotRecorded(reason(NONE)));
        let ic = match ic_col {
            Some(c) => t.cell(i, c).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NONE))),
            None => Value::NotRecorded(reason(FORMED_WITHOUT_IC)),
        };
        let Some(units) = value.measured() else { continue };
        if units.is_zero() {
            continue;
        }
        let cause_name = |c: &str| names.get(format!("{owner}/{c}").as_str()).cloned().unwrap_or_else(|| c.to_owned());
        match parts.as_slice() {
            [cause, ty, design] => {
                let ty_name = names.get(format!("{owner}/{cause}/{ty}").as_str()).cloned().unwrap_or_else(|| (*ty).to_owned());
                let type_key = format!("{owner}/{cause}/{ty}");
                let category = cat_of(category_of(&cats, &[format!("{type_key}/{design}"), type_key]));
                let branch = branch_of(&category.1);
                let named = t.cell(i, name_col.unwrap_or(0)).text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(NONE)));
                let who = match art_col.map(|c| t.cell(i, c)) {
                    Some(Cell::Art(a)) => Who::unpainted(named).art(a.clone()),
                    _ => Who::unpainted(named),
                };
                lost.push(Lost { cause: (*cause).to_owned(), cause_name: cause_name(cause), ty: (*ty).to_owned(), ty_name, branch, category, design: Design { key: (*design).to_owned(), who, units, ic } });
            }
            ["sunk-convoys"] => {
                let category = cat_of(category_of(&cats, &[format!("{owner}/sunk-convoys")]));
                lost.push(Lost { cause: "sunk-convoys".to_owned(), cause_name: cause_name("sunk-convoys"), ty: "convoy".to_owned(), ty_name: CONVOY.to_owned(), branch: NAVAL, category, design: Design { key: "convoy".to_owned(), who: Who::plain(CONVOY), units, ic } });
            }
            _ => {}
        }
    }
    let scope = options.choice(SCOPE.name);
    let wanted = match scope {
        "land" => Some(LAND),
        "air" => Some(AIR),
        "naval" => Some(NAVAL),
        _ => None,
    };
    let by_cause = options.choice(SPLIT_BY.name) == "cause";
    lost.retain(|l| wanted.is_none_or(|w| l.branch == w));
    let mut unpriced_units = Fixed::ZERO;
    type Types = BTreeMap<String, (String, Vec<(Design, Value)>)>;
    type CatsOf = BTreeMap<(usize, String), (TextValue, Option<widget_data::Art>, Types)>;
    let mut tree: BTreeMap<(usize, String), (String, CatsOf)> = BTreeMap::new();
    let factory_order = |f: &str| match f {
        MILITARY => 0,
        DOCKYARDS => 1,
        _ => 2,
    };
    let mut first_seen: HashMap<String, usize> = HashMap::new();
    for l in lost {
        let value = l.design.ic.clone();
        if value.measured().is_none() {
            unpriced_units = unpriced_units.checked_add(l.design.units).unwrap_or(unpriced_units);
        }
        let next = first_seen.len();
        let (top_key, top_name, top_order) = if by_cause {
            let order = *first_seen.entry(l.cause.clone()).or_insert(next);
            (l.cause.clone(), l.cause_name.clone(), order)
        } else {
            let f = factory_of(l.branch);
            (f.to_owned(), spent_on(f).unwrap_or(BRANCH_NOT_RECORDED).to_owned(), factory_order(f))
        };
        let top = tree.entry((top_order, top_key)).or_insert_with(|| (top_name, BTreeMap::new()));
        let cat_key = if by_cause { (0, String::new()) } else { (l.category.0, l.category.1.clone()) };
        let cat = top.1.entry(cat_key).or_insert_with(|| (l.category.2.clone(), l.category.3.clone(), BTreeMap::new()));
        let ty = cat.2.entry(l.ty.clone()).or_insert_with(|| (l.ty_name.clone(), Vec::new()));
        match ty.1.iter_mut().find(|(d, _)| d.key == l.design.key) {
            Some((d, v)) => {
                d.units = d.units.checked_add(l.design.units).unwrap_or(d.units);
                *v = Value::sum([&*v, &value]).unwrap_or(value);
            }
            None => ty.1.push((l.design, value)),
        }
    }
    let format = Format::Number(NumberFormat::new(0));
    let sum = |vs: &[&Value]| Value::sum(vs.iter().copied()).unwrap_or_else(|_| Value::NotRecorded(reason(NONE)));
    let type_parts = |types: Types| -> Vec<Part> {
        types
            .into_iter()
            .map(|(key, (name, designs))| {
                let children: Vec<Part> = designs
                    .into_iter()
                    .map(|(d, v)| {
                        let mut p = Part::new(d.key.clone(), d.who, v);
                        p.count = Some(Value::known(d.units));
                        if matches!(&p.value, Value::NotRecorded(why) if why.as_str() == NO_COST) {
                            p.note = Some(NO_COST.to_owned());
                        }
                        p
                    })
                    .collect();
                let values: Vec<&Value> = children.iter().map(|c| &c.value).collect();
                Part::new(key, Who::plain(&name), sum(&values)).title(format!("{name} Losses")).children(children)
            })
            .collect()
    };
    let cat_parts = |cats: CatsOf| -> Vec<Part> {
        cats.into_iter()
            .flat_map(|((_, key), (name, art, types))| {
                if key.is_empty() {
                    return type_parts(types);
                }
                let children = type_parts(types);
                let values: Vec<&Value> = children.iter().map(|c| &c.value).collect();
                let label = name.text().map_or_else(|| CATEGORY_NOT_RECORDED.to_owned(), |t| t.as_str().to_owned());
                let who = Who::unpainted(name);
                let who = match art {
                    Some(a) => who.art(a),
                    None => who,
                };
                let mut part = Part::new(key.clone(), who, sum(&values)).title(format!("{label} Losses")).children(children);
                if key == crate::spending_views::UNKNOWN_CATEGORY {
                    part.note = Some(crate::spending_views::NO_CATEGORY.to_owned());
                }
                vec![part]
            })
            .collect()
    };
    let mut parts: Vec<Part> = Vec::new();
    for ((_, key), (name, cats)) in tree {
        let children = cat_parts(cats);
        let values: Vec<&Value> = children.iter().map(|c| &c.value).collect();
        let title = match name.as_str() {
            "In Combat" => "Losses In Combat".to_owned(),
            "By Attrition" => "Losses By Attrition".to_owned(),
            n if by_cause || spent_on(&key).is_some() => n.to_owned(),
            n => format!("{n} Losses"),
        };
        parts.push(Part::new(key, Who::plain(&name), sum(&values)).title(title).children(children));
    }
    let values: Vec<&Value> = parts.iter().map(|p| &p.value).collect();
    let priced = sum(&values);
    let whole = if unpriced_units.is_zero() {
        priced
    } else {
        let units = widget_data::fact::printed(&Value::known(unpriced_units), &Format::Integer).drawn;
        match priced.measured() {
            Some(f) => Value::partial(f, reason(&unpriced(&units)), Bound::AtLeast),
            None => priced,
        }
    };
    let mut out = Parts::new(format, whole);
    out.parts = parts;
    out.count_label = Some((UNITS, Some(AVERAGE_COST)));
    out.why = Some(NONE_LOST.to_owned());
    let hierarchy = if by_cause { "cause" } else { "branch" };
    let basis = format!("{tag}:{scope}:{}", options.choice(LAND_SOURCE.name));
    breakdown::build(&LOOK, &Setup { form, basis: &basis, hierarchy }, options, out, hour)
}

fn parts_form(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    losses(Form::Parts, options, state, hour)
}

fn ring_form(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    losses(Form::Ring, options, state, hour)
}

fn mosaic_form(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    losses(Form::Mosaic, options, state, hour)
}

const BASE: View = View {
    kind: "equipment-losses",
    view: "parts",
    title: TITLE,
    group: "Army",
    label: "Parts",
    family: Family::Breakdown,
    reads: READS,
    options: &[COUNTRY, SCOPE, SPLIT_BY, LAND_SOURCE, LABELS_ON_BAR],
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(parts_form)),
};

pub static PARTS: View = BASE;
pub static RING: View = View { view: "ring", label: "Ring", options: &[COUNTRY, SCOPE, SPLIT_BY, LAND_SOURCE, LABELS_ON_RING], program: Program::Stamped(views::Stamped::Breakdown(ring_form)), ..BASE };
pub static MOSAIC: View = View { view: "mosaic", label: "Mosaic", options: &[COUNTRY, SCOPE, SPLIT_BY, LAND_SOURCE, views::chart::LEGEND, views::chart::HIDDEN], program: Program::Stamped(views::Stamped::Breakdown(mosaic_form)), ..BASE };
