use std::collections::{BTreeMap, HashMap};

use dataset::State;
use dataset::parts::{ART, NAME, VALUE};
use dataset::rows::reason;
use views::breakdown::{self, LABELS_ON_BAR, LABELS_ON_RING, Look, Part, Parts, Setup};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, Side, View};
use widget_breakdown::{BreakdownModel, Form, Who};
use widget_core::model::{Cell, RowKey, Table, Valid};
use widget_core::{Bound, Fixed, Format, NumberFormat, TextValue, Value};

use crate::detail::produced::PRODUCED_MODELS;
use crate::losses::{LOSSES, SOURCE};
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

const READS: &[Read] = &[Read { dataset: &LOSSES, params: &[(SOURCE.name, Param::Option(LAND_SOURCE.name))] }, Read { dataset: &PRODUCED_MODELS, params: &[] }];
const CHOOSE: &str = "Choose a country to see its equipment losses.";
const NONE: &str = "Equipment losses hold no country";
const TITLE: &str = "Equipment Losses";
const LOOK: Look = Look::country(TITLE, "Lost", CHOOSE, NONE).unit("IC");

pub const NEVER_BUILT: &str = "No production of this design is recorded, so it has no production cost.";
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

#[derive(Clone, Copy, Default)]
struct Cost {
    units: i128,
    spent: i128,
}

fn costs(beside: &Beside<'_>) -> (HashMap<u64, Cost>, Option<(u64, String)>, Option<String>) {
    let mut out: HashMap<u64, Cost> = HashMap::new();
    let mut convoy = None;
    let state = match beside.of(&PRODUCED_MODELS) {
        Some(Side::Read(state)) => state,
        Some(Side::Without(why)) => return (out, convoy, Some(format!("{UNREAD_COSTS}: {why}"))),
        None => return (out, convoy, Some(UNREAD_COSTS.to_owned())),
    };
    let t = &state.table;
    let payload = t.column(crate::detail::produced::PAYLOAD.key);
    let (name, type_name) = (t.column(dataset::NAME.key), t.column(crate::detail::produced::TYPE_NAME.key));
    for (i, r) in t.rows().iter().enumerate() {
        let Some(rest) = r.key.as_str().strip_prefix("M/") else { continue };
        let Some(variant) = rest.rsplit_once("/d:").and_then(|(_, v)| v.parse::<u64>().ok()) else { continue };
        let design = variant >> 32;
        if text(t, i, type_name).as_deref() == Some(CONVOY) || text(t, i, name).as_deref() == Some(CONVOY) {
            convoy.get_or_insert((design, r.key.as_str().to_owned()));
        }
        let acc = out.entry(design).or_default();
        for row in game_model::production_detail::decode_design_rows(&text(t, i, payload).unwrap_or_default()).unwrap_or_default() {
            if row.purpose != NEW_PURPOSE {
                continue;
            }
            if let Some(spent) = row.spent {
                acc.units += i128::from(row.units);
                acc.spent += i128::from(spent);
            }
        }
    }
    (out, convoy, None)
}

pub const UNREAD_COSTS: &str = "Production costs were not read beside these losses";

struct Design {
    key: String,
    who: Who,
    units: Fixed,
    lower: Option<String>,
    id: Option<u64>,
}

struct Lost {
    cause: String,
    cause_name: String,
    ty: String,
    ty_name: String,
    branch: &'static str,
    category: (usize, String, TextValue, Option<widget_core::Art>),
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

fn factory_of(branch: &str) -> &'static str {
    match branch {
        NAVAL => DOCKYARDS,
        LAND | AIR => MILITARY,
        _ => BRANCH_NOT_RECORDED,
    }
}

const NEW_PURPOSE: u8 = 1;
const SPENT_SCALE: u8 = 5;

fn ic_of(units: Fixed, cost: Option<&Cost>) -> Option<Value> {
    let c = cost.filter(|c| c.units > 0 && c.spent > 0)?;
    let scaled = units.units().checked_mul(c.spent)? / c.units;
    let v = Fixed::new(scaled, units.scale().checked_add(SPENT_SCALE)?).ok()?;
    Some(Value::known(v))
}

pub fn losses(form: Form, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let tag = options.country(COUNTRY.name).ok_or_else(|| CHOOSE.to_owned())?;
    let t = &state.table;
    let owners: Vec<&RowKey> = t.rows().iter().map(|r| &r.key).filter(|k| !k.as_str().contains('/') && k.as_str().split('#').next() == Some(tag)).collect();
    let owner = match owners.as_slice() {
        [] => return Err(format!("{NONE} {tag} at this hour")),
        [one] => one.as_str().to_owned(),
        many => return Err(format!("{tag} is held by {} at this hour; choose one of them", many.iter().map(|k| k.as_str()).collect::<Vec<_>>().join(" and "))),
    };
    let (name_col, value_col, art_col) = (t.column(NAME.key), t.column(VALUE), t.column(ART.key));
    let names: HashMap<&str, String> = t.rows().iter().enumerate().filter_map(|(i, r)| text(t, i, name_col).map(|n| (r.key.as_str(), n))).collect();
    let (costs, convoy, unread) = costs(beside);
    let cats = categories_of(state);
    let convoy_cat = match beside.of(&PRODUCED_MODELS) {
        Some(Side::Read(models)) => {
            let lookup = categories_of(models);
            convoy.as_ref().and_then(|(_, key)| lookup.get(key).cloned())
        }
        _ => None,
    };
    let cat_of = |c: Option<&crate::spending_views::Cat>| c.map_or_else(|| crate::spending_views::Cat::unknown(None).parts(), |c| c.parts());
    let mut lost: Vec<Lost> = Vec::new();
    let prefix = format!("{owner}/");
    for (i, r) in t.rows().iter().enumerate() {
        let Some(rest) = r.key.as_str().strip_prefix(&prefix) else { continue };
        let parts: Vec<&str> = rest.split('/').collect();
        let value = value_col.and_then(|c| t.cell(i, c).value()).cloned().unwrap_or_else(|| Value::NotRecorded(reason(NONE)));
        let lower = match &value {
            Value::Partial { reason, .. } => Some(reason.as_str().to_owned()),
            _ => None,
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
                let category = cat_of(category_of(&cats, &[format!("{type_key}/{design}"), type_key.clone()]));
                let branch = branch_of(&category.1);
                let named = t.cell(i, name_col.unwrap_or(0)).text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(NONE)));
                let who = match art_col.map(|c| t.cell(i, c)) {
                    Some(Cell::Art(a)) => Who::unpainted(named).art(a.clone()),
                    _ => Who::unpainted(named),
                };
                let id = design.get(1..).and_then(|d| d.parse::<u64>().ok());
                lost.push(Lost { cause: (*cause).to_owned(), cause_name: cause_name(cause), ty: (*ty).to_owned(), ty_name, branch, category, design: Design { key: (*design).to_owned(), who, units, lower, id } });
            }
            ["sunk-convoys"] => {
                let category = cat_of(convoy_cat.as_ref());
                lost.push(Lost { cause: "sunk-convoys".to_owned(), cause_name: cause_name("sunk-convoys"), ty: "convoy".to_owned(), ty_name: CONVOY.to_owned(), branch: NAVAL, category, design: Design { key: "convoy".to_owned(), who: Who::plain(CONVOY), units, lower, id: convoy.as_ref().map(|(d, _)| *d) } });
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
    type CatsOf = BTreeMap<(usize, String), (TextValue, Option<widget_core::Art>, Types)>;
    let mut tree: BTreeMap<(usize, String), (String, CatsOf)> = BTreeMap::new();
    let factory_order = |f: &str| match f {
        MILITARY => 0,
        DOCKYARDS => 1,
        _ => 2,
    };
    let mut first_seen: HashMap<String, usize> = HashMap::new();
    for l in lost {
        let ic = ic_of(l.design.units, l.design.id.and_then(|d| costs.get(&d)));
        let value = match (ic, &l.design.lower) {
            (Some(Value::Known(v)), Some(why)) => Value::partial(v.get(), reason(why), Bound::Partial),
            (Some(v), _) => v,
            (None, _) => {
                unpriced_units = unpriced_units.checked_add(l.design.units).unwrap_or(unpriced_units);
                Value::NotRecorded(reason(unread.as_deref().unwrap_or(NEVER_BUILT)))
            }
        };
        let next = first_seen.len();
        let (top_key, top_name, top_order) = if by_cause {
            let order = *first_seen.entry(l.cause.clone()).or_insert(next);
            (l.cause.clone(), l.cause_name.clone(), order)
        } else {
            let f = factory_of(l.branch);
            (f.to_owned(), f.to_owned(), factory_order(f))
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
                        if matches!(p.value, Value::NotRecorded(_)) && unread.is_none() {
                            p.note = Some(NEVER_BUILT.to_owned());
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
            n if by_cause => n.to_owned(),
            n => format!("{n} Losses"),
        };
        parts.push(Part::new(key, Who::plain(&name), sum(&values)).title(title).children(children));
    }
    let values: Vec<&Value> = parts.iter().map(|p| &p.value).collect();
    let priced = sum(&values);
    let whole = if unpriced_units.is_zero() {
        priced
    } else {
        let units = widget_core::fact::printed(&Value::known(unpriced_units), &Format::Integer).drawn;
        match priced.measured() {
            Some(f) => Value::partial(f, reason(&unpriced(&units)), Bound::AtLeast),
            None => priced,
        }
    };
    let mut out = Parts::new(format, whole);
    out.parts = parts;
    out.count_label = Some((UNITS, Some(AVERAGE_COST)));
    let hierarchy = if by_cause { "cause" } else { "branch" };
    let basis = format!("{tag}:{scope}:{}", options.choice(LAND_SOURCE.name));
    breakdown::build(&LOOK, &Setup { form, basis: &basis, hierarchy }, options, out, hour)
}

fn parts_form(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    losses(Form::Parts, options, state, beside, hour)
}

fn ring_form(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    losses(Form::Ring, options, state, beside, hour)
}

fn mosaic_form(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    losses(Form::Mosaic, options, state, beside, hour)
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
pub static MOSAIC: View = View { view: "mosaic", label: "Mosaic", options: &[COUNTRY, SCOPE, SPLIT_BY, LAND_SOURCE], program: Program::Stamped(views::Stamped::Breakdown(mosaic_form)), ..BASE };
