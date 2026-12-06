use std::collections::BTreeMap;

use dataset::State;
use dataset::rows::reason;
use views::breakdown::{self, IC_DECIMALS, LABELS_ON_BAR, LABELS_ON_RING, Look, Part, Parts, Setup};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, Side, View};
use widget_breakdown::{BreakdownModel, Detail, DetailCell, DetailColumn, DetailTable, Form, PATH, Who};
use widget_core::model::{Cell, Paint, Valid};
use widget_core::{TextValue, Value};

use crate::construction::CONSTRUCTION;
use crate::designs::{DESIGN_NAME, EQUIPMENT};
use crate::lines::{ACTIVE, EFFICIENCY, LINES, OUTPUT, REQUESTED};
use crate::repairs::REPAIRS;
use crate::spending::SPENDING;

pub(crate) const GROUP: &str = "Economy";

pub const SCOPE: OptionSpec = OptionSpec {
    name: "scope",
    label: views::MEASURE,
    kind: OptionKind::Choice { choices: &[("all", "All"), ("land", "Land"), ("air", "Air")], default: "all" },
};
pub const COUNT_CONVERSIONS: OptionSpec = OptionSpec { name: "refits", label: "Count Conversions", kind: OptionKind::Toggle { default: true } };
pub const COUNT_REFITS: OptionSpec = OptionSpec { name: "refits", label: "Count Refits", kind: OptionKind::Toggle { default: true } };

pub(crate) const FACTORY_CHOOSE: &str = "Choose a country to see its military factory spending.";
pub(crate) const DOCKYARD_CHOOSE: &str = "Choose a country to see its dockyard spending.";
pub(crate) const BUILDING_CHOOSE: &str = "Choose a country to see its construction spending.";
const REPAIR_NONE: &str = "The recording holds no dockyard repairs for";

pub const FACTORY_TITLE: &str = "Military Factory Spending";
pub const DOCKYARD_TITLE: &str = "Dockyard Spending";
pub const BUILDING_TITLE: &str = "Construction Spending";

const FACTORY: Look = Look::country(FACTORY_TITLE, "Used", FACTORY_CHOOSE, "The recording holds no military factory spending for").unit("IC");
const DOCKYARD: Look = Look::country(DOCKYARD_TITLE, "Used", DOCKYARD_CHOOSE, "The recording holds no dockyard spending for").unit("IC");
const REPAIR: Look = Look::country(DOCKYARD_TITLE, "Used", DOCKYARD_CHOOSE, REPAIR_NONE).unit("IC");
const BUILDING: Look = Look::country(BUILDING_TITLE, "Used", BUILDING_CHOOSE, "The recording holds no construction spending for").unit("IC");

pub(crate) const FACTORY_READS: &[Read] = &[
    Read { dataset: &SPENDING, params: &[("scope", Param::Choice { option: "scope", map: &[("air", "air")], otherwise: "land" })] },
    Read { dataset: &SPENDING, params: &[("scope", Param::Fixed("air"))] },
    Read { dataset: &LINES, params: &[] },
];
pub(crate) const DOCKYARD_READS: &[Read] = &[
    Read { dataset: &SPENDING, params: &[("scope", Param::Fixed("dockyard-purposes"))] },
    Read { dataset: &REPAIRS, params: &[] },
    Read { dataset: &LINES, params: &[] },
    Read { dataset: &native_naval::refits::REFITS, params: &[] },
];
pub(crate) const BUILDING_READS: &[Read] = &[Read { dataset: &CONSTRUCTION, params: &[] }];

pub const NEW_PRODUCTION: &str = "New Production";
pub const CONVERSIONS: &str = "Conversions";
pub const NEW_SHIPS: &str = "New Ships";
pub const REFITS: &str = "Refits";
pub const REPAIRS_NAME: &str = "Repairs";
pub const PURPOSE_NOT_RECORDED: &str = "Purpose Not Recorded";
pub const OTHER_PURPOSES: &str = "Other Purposes";
pub const CONVERTED_FROM: &str = "Converted From";
pub const CONVERTED_FROM_WHY: &str = "The recording holds the design converted to, not the one converted from.";
pub const LINES_NOW: &str = "Lines Running Now";
pub const REFIT_LINES: &str = "Refit Lines";

fn sum(values: &[&Value]) -> Value {
    Value::sum(values.iter().copied()).unwrap_or_else(|_| Value::NotRecorded(reason("The parts could not be added.")))
}

fn plain(name: &str, paint: Option<Paint>) -> Who {
    match paint {
        Some(p) => Who::named(name, p),
        None => Who::plain(name),
    }
}

fn name_text(p: &Part) -> Option<String> {
    p.who.name.text().map(|t| t.as_str().to_owned())
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    New,
    Converted,
    Refit,
    Other,
    Unrecorded,
    Repair,
}

impl Group {
    fn key(self) -> &'static str {
        match self {
            Group::New => "new",
            Group::Converted => "conversions",
            Group::Refit => "refits",
            Group::Other => "other",
            Group::Unrecorded => "unrecorded",
            Group::Repair => "repairs",
        }
    }

    fn name(self, naval: bool) -> &'static str {
        match (self, naval) {
            (Group::New, false) => NEW_PRODUCTION,
            (Group::New, true) => NEW_SHIPS,
            (Group::Converted, _) => CONVERSIONS,
            (Group::Refit, _) => REFITS,
            (Group::Other, _) => OTHER_PURPOSES,
            (Group::Unrecorded, _) => PURPOSE_NOT_RECORDED,
            (Group::Repair, _) => REPAIRS_NAME,
        }
    }

    fn paint(self) -> Option<Paint> {
        match self {
            Group::New => Some(Paint::Series(0)),
            Group::Converted | Group::Refit => Some(Paint::Series(1)),
            Group::Repair => Some(Paint::Series(2)),
            Group::Other | Group::Unrecorded => None,
        }
    }
}

fn group_of(purpose: &str, naval: bool) -> Option<Group> {
    match (purpose, naval) {
        ("new", _) => Some(Group::New),
        ("converted", false) | ("other-purpose", false) => Some(Group::Converted),
        ("refit", true) => Some(Group::Refit),
        ("other-purpose", true) => Some(Group::Other),
        ("purpose-unrecorded", _) => Some(Group::Unrecorded),
        _ => None,
    }
}

#[derive(Default)]
struct TypeAcc {
    who: Option<Who>,
    order: usize,
    groups: BTreeMap<Group, Vec<Part>>,
}

fn merge_design(into: &mut Vec<Part>, d: Part) {
    match into.iter_mut().find(|x| x.key == d.key) {
        Some(x) => x.value = sum(&[&x.value, &d.value]),
        None => into.push(d),
    }
}

fn regroup(read: &Parts, naval: bool, keep: &dyn Fn(Group) -> bool, types: &mut BTreeMap<String, TypeAcc>) {
    for purpose in &read.parts {
        let Some(group) = group_of(&purpose.key, naval) else { continue };
        if !keep(group) {
            continue;
        }
        for ty in &purpose.children {
            let next = types.len();
            let acc = types.entry(ty.key.clone()).or_insert_with(|| TypeAcc { order: next, ..TypeAcc::default() });
            acc.who.get_or_insert_with(|| ty.who.clone());
            let designs = acc.groups.entry(group).or_default();
            if ty.children.is_empty() {
                merge_design(designs, Part::new(format!("~{}", ty.key), ty.who.clone(), ty.value.clone()));
            }
            for d in &ty.children {
                merge_design(designs, d.clone());
            }
        }
    }
}

fn group_part(group: Group, naval: bool, type_name: &str, designs: Vec<Part>) -> Part {
    let values: Vec<&Value> = designs.iter().map(|d| &d.value).collect();
    let value = sum(&values);
    let name = group.name(naval);
    Part::new(group.key(), plain(name, group.paint()), value).title(format!("{type_name} {name}")).children(designs)
}

fn types_parts(types: BTreeMap<String, TypeAcc>, naval: bool, title_suffix: &str) -> Vec<Part> {
    let mut list: Vec<(String, TypeAcc)> = types.into_iter().collect();
    list.sort_by_key(|(_, a)| a.order);
    list.into_iter()
        .map(|(key, acc)| {
            let who = acc.who.unwrap_or_else(|| Who::plain(&key));
            let type_name = who.name.text().map_or_else(|| key.clone(), |t| t.as_str().to_owned());
            let groups: Vec<Part> = acc.groups.into_iter().map(|(g, designs)| group_part(g, naval, &type_name, designs)).collect();
            let values: Vec<&Value> = groups.iter().map(|g| &g.value).collect();
            let value = sum(&values);
            Part::new(key, Who { paint: None, ..who }, value).title(format!("{type_name} {title_suffix}")).children(groups)
        })
        .collect()
}

fn whole_of(parts: &[Part], read: &Parts) -> Value {
    if read.whole.measured().is_none() {
        return read.whole.clone();
    }
    let values: Vec<&Value> = parts.iter().map(|p| &p.value).collect();
    sum(&values)
}

struct LineRow {
    design: String,
    ty: String,
    cells: Vec<DetailCell>,
}

fn line_rows(beside: &Beside<'_>, owner: &str) -> Vec<LineRow> {
    let Some(Side::Read(state)) = beside.of(&LINES) else { return Vec::new() };
    let t = &state.table;
    let (Some(name), Some(ty), Some(active), Some(requested), Some(eff), Some(out)) = (t.column(DESIGN_NAME.key), t.column(EQUIPMENT.key), t.column(ACTIVE.key), t.column(REQUESTED.key), t.column(EFFICIENCY.key), t.column(OUTPUT.key)) else { return Vec::new() };
    let value = |i: usize, c: usize| t.cell(i, c).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason("This line's figure was not recorded.")));
    let text = |i: usize, c: usize| t.cell(i, c).text().and_then(TextValue::text).map(|s| s.as_str().to_owned());
    t.rows()
        .iter()
        .enumerate()
        .filter(|(_, r)| r.key.as_str().split_once('/').is_some_and(|(o, _)| o == owner))
        .filter_map(|(i, _)| {
            let design = text(i, name)?;
            let efficiency = match value(i, eff).measured() {
                Some(f) => widget_core::Fixed::new(f.units(), f.scale().saturating_add(2)).map_or_else(|_| value(i, eff), Value::known),
                None => value(i, eff),
            };
            Some(LineRow {
                design: design.clone(),
                ty: text(i, ty).unwrap_or_default(),
                cells: vec![t.cell(i, name).text().cloned().map_or(DetailCell::Text(TextValue::Known(widget_core::Text::new(design).expect("a name"))), DetailCell::Text), DetailCell::Of(value(i, active), value(i, requested)), DetailCell::Efficiency(efficiency), DetailCell::Figure(value(i, out))],
            })
        })
        .collect()
}

fn lines_detail(lines: &[LineRow], type_name: &str, designs: &[&Part], naval: bool) -> Option<Detail> {
    let mut names: BTreeMap<String, usize> = BTreeMap::new();
    for d in designs {
        if let Some(n) = name_text(d) {
            *names.entry(n).or_default() += 1;
        }
    }
    let rows: Vec<Vec<DetailCell>> = lines.iter().filter(|l| l.ty == type_name && names.get(&l.design) == Some(&1)).map(|l| l.cells.clone()).collect();
    if rows.is_empty() {
        return None;
    }
    let head = |h: &str, end: bool| DetailColumn { head: h.into(), end, unit: None };
    Some(Detail::Table(DetailTable { title: LINES_NOW.into(), columns: vec![head("Production Now", false), head(if naval { "Dockyards" } else { "Factories" }, true), head("Efficiency", true), head("Per Week", true)], rows, note: None, roomy: true }))
}

fn converted_from() -> Detail {
    Detail::Table(DetailTable {
        title: CONVERTED_FROM.into(),
        columns: vec![DetailColumn { head: "".into(), end: false, unit: None }],
        rows: vec![vec![DetailCell::Text(TextValue::NotRecorded(reason(CONVERTED_FROM_WHY)))]],
        note: Some(CONVERTED_FROM_WHY.into()),
        roomy: false,
    })
}

fn attach_details(parts: &[Part], prefix: &str, naval: bool, lines: &[LineRow], refits: &[(String, Vec<DetailCell>)], out: &mut Vec<(Option<String>, Detail)>) {
    for ty in parts {
        let type_name = name_text(ty).unwrap_or_default();
        let type_key = format!("{prefix}{}", ty.key);
        let all: Vec<&Part> = ty.children.iter().flat_map(|g| g.children.iter()).collect();
        for g in &ty.children {
            let key = format!("{type_key}{PATH}{}", g.key);
            if g.key == Group::Converted.key() {
                out.push((Some(key.clone()), converted_from()));
            }
            if g.key == Group::Refit.key() {
                let names: Vec<String> = g.children.iter().filter_map(name_text).collect();
                let rows: Vec<Vec<DetailCell>> = refits.iter().filter(|(to, _)| names.contains(to)).map(|(_, cells)| cells.clone()).collect();
                if !rows.is_empty() {
                    let head = |h: &str, end: bool, unit: Option<&str>| DetailColumn { head: h.into(), end, unit: unit.map(Into::into) };
                    out.push((Some(key.clone()), Detail::Table(DetailTable { title: REFIT_LINES.into(), columns: vec![head("Refit", false, None), head("Ships", true, None), head("Done Of Cost", true, Some("IC"))], rows, note: None, roomy: false })));
                }
            }
            if g.key != Group::Repair.key()
                && let Some(d) = lines_detail(lines, &type_name, &all, naval)
            {
                out.push((Some(key), d));
            }
        }
    }
}

fn refit_rows(beside: &Beside<'_>, tag: &str) -> Vec<(String, Vec<DetailCell>)> {
    use native_naval::refits::{COST, COUNTRY as REFIT_COUNTRY, DONE, NAME, PARENT, SHIPS_ON};
    let Some(Side::Read(state)) = beside.of(&native_naval::refits::REFITS) else { return Vec::new() };
    let t = &state.table;
    let (Some(country), Some(parent), Some(name), Some(ships), Some(done), Some(cost)) = (t.column(REFIT_COUNTRY.key), t.column(PARENT.key), t.column(NAME.key), t.column(SHIPS_ON.key), t.column(DONE.key), t.column(COST.key)) else { return Vec::new() };
    let design = t.column(native_naval::ships::DESIGN.key);
    let text = |i: usize, c: usize| t.cell(i, c).text().and_then(TextValue::text).map(|s| s.as_str().to_owned());
    let value = |i: usize, c: usize| t.cell(i, c).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason("This refit line's figure was not recorded.")));
    let mut out = Vec::new();
    for (i, r) in t.rows().iter().enumerate() {
        if text(i, country).as_deref() != Some(tag) || !matches!(t.cell(i, parent), Cell::Empty) {
            continue;
        }
        let Some(to) = text(i, name) else { continue };
        let line = r.key.as_str();
        let mut from: Vec<String> = (0..t.len()).filter(|&s| text(s, parent).as_deref() == Some(line)).filter_map(|s| design.and_then(|c| text(s, c))).collect();
        from.sort();
        from.dedup();
        let from = if from.is_empty() { widget_breakdown::NOT_RECORDED.to_owned() } else { from.join(", ") };
        let label = TextValue::Known(widget_core::Text::new(format!("{from} \u{2192} {to}")).expect("a refit label"));
        out.push((to, vec![DetailCell::Text(label), DetailCell::Figure(value(i, ships)), DetailCell::Of(value(i, done), value(i, cost))]));
    }
    out
}

fn owner_of(state: &State, parts: &Parts) -> String {
    parts.whole_row.and_then(|r| state.table.rows().get(r)).map(|r| r.key.as_str().to_owned()).unwrap_or_default()
}

pub fn factory(form: Form, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let scope = options.choice(SCOPE.name);
    let count = options.toggle_or(COUNT_CONVERSIONS.name, true);
    let keep = |g: Group| count || !matches!(g, Group::Converted | Group::Refit);
    let first = breakdown::read(&FACTORY, options, state)?;
    let owner = owner_of(state, &first);
    let lines = line_rows(beside, &owner);
    let mut out = Parts::new(breakdown::decimals(options, &IC_DECIMALS), Value::Zero);
    let mut details = Vec::new();
    match scope {
        "land" | "air" => {
            let mut types = BTreeMap::new();
            regroup(&first, false, &keep, &mut types);
            let parts = types_parts(types, false, "Spending");
            attach_details(&parts, "", false, &lines, &[], &mut details);
            out.whole = whole_of(&parts, &first);
            out.parts = parts;
        }
        _ => {
            let air = match beside.of(&SPENDING) {
                Some(Side::Read(s)) => breakdown::read(&FACTORY, options, s).unwrap_or_else(|why| Parts::unrecorded(first.format.clone(), &why)),
                Some(Side::Without(why)) => Parts::unrecorded(first.format.clone(), why),
                None => Parts::unrecorded(first.format.clone(), "Air spending was not read."),
            };
            let mut branches = Vec::new();
            for (key, name, read) in [("land", "Land", &first), ("air", "Air", &air)] {
                let mut types = BTreeMap::new();
                regroup(read, false, &keep, &mut types);
                let parts = types_parts(types, false, "Spending");
                attach_details(&parts, &format!("{key}{PATH}"), false, &lines, &[], &mut details);
                let value = whole_of(&parts, read);
                branches.push(Part::new(key, plain(name, Some(Paint::Series(if key == "land" { 0 } else { 1 }))), value).title(format!("{name} Spending")).children(parts));
            }
            let values: Vec<&Value> = branches.iter().map(|b| &b.value).collect();
            out.whole = sum(&values);
            out.parts = branches;
        }
    }
    out.details = details;
    let basis = format!("{}:{scope}:{count}", options.country(COUNTRY.name).unwrap_or(""));
    breakdown::build(&FACTORY, &Setup { form, basis: &basis, hierarchy: scope }, options, out, hour)
}

pub fn dockyard(form: Form, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let count = options.toggle_or(COUNT_REFITS.name, true);
    let keep = |g: Group| count || g != Group::Refit;
    let built = breakdown::read(&DOCKYARD, options, state)?;
    let owner = owner_of(state, &built);
    let tag = options.country(COUNTRY.name).unwrap_or("").to_owned();
    let mut types = BTreeMap::new();
    regroup(&built, true, &keep, &mut types);
    let repaired = match beside.of(&REPAIRS) {
        Some(Side::Read(s)) => breakdown::read(&REPAIR, options, s).ok(),
        _ => None,
    };
    if let Some(rep) = &repaired {
        for ty in &rep.parts {
            let next = types.len();
            let acc = types.entry(ty.key.clone()).or_insert_with(|| TypeAcc { order: next, ..TypeAcc::default() });
            acc.who.get_or_insert_with(|| ty.who.clone());
            let designs = acc.groups.entry(Group::Repair).or_default();
            for d in &ty.children {
                merge_design(designs, d.clone());
            }
            if ty.children.is_empty() {
                merge_design(designs, Part::new(format!("~{}", ty.key), ty.who.clone(), ty.value.clone()));
            }
        }
    }
    let parts = types_parts(types, true, "Spending");
    let mut details = Vec::new();
    attach_details(&parts, "", true, &line_rows(beside, &owner), &refit_rows(beside, &tag), &mut details);
    let mut out = Parts::new(breakdown::decimals(options, &IC_DECIMALS), whole_of(&parts, &built));
    out.parts = parts;
    out.details = details;
    let basis = format!("{tag}:{count}");
    breakdown::build(&DOCKYARD, &Setup { form, basis: &basis, hierarchy: "type" }, options, out, hour)
}

pub fn building(form: Form, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let mut parts = breakdown::read(&BUILDING, options, state)?;
    parts.format = breakdown::decimals(options, &IC_DECIMALS);
    for top in &mut parts.parts {
        if let Some(name) = name_text(top) {
            top.title = Some(format!("{name} Construction"));
        }
        for ty in &mut top.children {
            if let Some(name) = name_text(ty) {
                ty.title = Some(format!("{name} Construction"));
            }
        }
    }
    let basis = options.country(COUNTRY.name).unwrap_or("").to_owned();
    breakdown::build(&BUILDING, &Setup { form, basis: &basis, hierarchy: "purpose" }, options, parts, hour)
}

macro_rules! forms {
    ($parts:ident, $ring:ident, $mosaic:ident, $call:expr) => {
        fn $parts(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
            $call(Form::Parts, options, state, beside, hour)
        }
        fn $ring(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
            $call(Form::Ring, options, state, beside, hour)
        }
        fn $mosaic(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
            $call(Form::Mosaic, options, state, beside, hour)
        }
    };
}

forms!(factory_parts, factory_ring, factory_mosaic, factory);
forms!(dockyard_parts, dockyard_ring, dockyard_mosaic, dockyard);
forms!(building_parts, building_ring, building_mosaic, |form, options, state, _: &Beside<'_>, hour| building(form, options, state, hour));

const FACTORY_BASE: View = View {
    kind: "military-factory-spending",
    view: "parts",
    title: FACTORY_TITLE,
    group: GROUP,
    label: "Parts",
    family: Family::Breakdown,
    reads: FACTORY_READS,
    options: &[COUNTRY, SCOPE, COUNT_CONVERSIONS, IC_DECIMALS, LABELS_ON_BAR],
    choose: Some(Choose { option: COUNTRY.name, prompt: FACTORY_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(factory_parts)),
};

pub static FACTORY_PARTS: View = FACTORY_BASE;
pub static FACTORY_RING: View = View { view: "ring", label: "Ring", options: &[COUNTRY, SCOPE, COUNT_CONVERSIONS, IC_DECIMALS, LABELS_ON_RING], program: Program::Stamped(views::Stamped::Breakdown(factory_ring)), ..FACTORY_BASE };
pub static FACTORY_MOSAIC: View = View { view: "mosaic", label: "Mosaic", options: &[COUNTRY, SCOPE, COUNT_CONVERSIONS, IC_DECIMALS], program: Program::Stamped(views::Stamped::Breakdown(factory_mosaic)), ..FACTORY_BASE };

const DOCKYARD_BASE: View = View {
    kind: "dockyard-spending",
    view: "parts",
    title: DOCKYARD_TITLE,
    group: GROUP,
    label: "Parts",
    family: Family::Breakdown,
    reads: DOCKYARD_READS,
    options: &[COUNTRY, COUNT_REFITS, IC_DECIMALS, LABELS_ON_BAR],
    choose: Some(Choose { option: COUNTRY.name, prompt: DOCKYARD_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(dockyard_parts)),
};

pub static DOCKYARD_PARTS: View = DOCKYARD_BASE;
pub static DOCKYARD_RING: View = View { view: "ring", label: "Ring", options: &[COUNTRY, COUNT_REFITS, IC_DECIMALS, LABELS_ON_RING], program: Program::Stamped(views::Stamped::Breakdown(dockyard_ring)), ..DOCKYARD_BASE };
pub static DOCKYARD_MOSAIC: View = View { view: "mosaic", label: "Mosaic", options: &[COUNTRY, COUNT_REFITS, IC_DECIMALS], program: Program::Stamped(views::Stamped::Breakdown(dockyard_mosaic)), ..DOCKYARD_BASE };

const BUILDING_BASE: View = View {
    kind: "construction-spending",
    view: "parts",
    title: BUILDING_TITLE,
    group: GROUP,
    label: "Parts",
    family: Family::Breakdown,
    reads: BUILDING_READS,
    options: &[COUNTRY, IC_DECIMALS, LABELS_ON_BAR],
    choose: Some(Choose { option: COUNTRY.name, prompt: BUILDING_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(building_parts)),
};

pub static BUILDING_PARTS: View = BUILDING_BASE;
pub static BUILDING_RING: View = View { view: "ring", label: "Ring", options: &[COUNTRY, IC_DECIMALS, LABELS_ON_RING], program: Program::Stamped(views::Stamped::Breakdown(building_ring)), ..BUILDING_BASE };
pub static BUILDING_MOSAIC: View = View { view: "mosaic", label: "Mosaic", options: &[COUNTRY, IC_DECIMALS], program: Program::Stamped(views::Stamped::Breakdown(building_mosaic)), ..BUILDING_BASE };
