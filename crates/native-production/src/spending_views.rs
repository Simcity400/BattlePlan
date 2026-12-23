use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::State;
use dataset::rows::reason;
use views::breakdown::{self, IC_DECIMALS, LABELS_ON_BAR, LABELS_ON_RING, Look, Part, Parts, Setup};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, Side, View};
use widget_models::breakdown::{BreakdownModel, Detail, DetailCell, DetailColumn, DetailRow, DetailTable, Form, PATH, Who};
use widget_data::model::{Cell, Paint, RowKey, Valid};
use widget_data::tooltip::Tone;
use widget_data::{Bound, Format, OptionHold, TextValue, Value};

use crate::civilian_use::{self, CIVILIAN_USE};
use crate::construction::CONSTRUCTION;
use crate::construction_log::{self as log, LOG};
use crate::conversions::CONVERSIONS as CONVERSION_LINES;
use crate::designs::{DESIGN_NAME, EQUIPMENT};
use crate::lines::{ACTIVE, EFFICIENCY, LINES, OUTPUT, REQUESTED};
use crate::repairs::REPAIRS;
use crate::spending::SPENDING;


pub const SCOPE: OptionSpec = OptionSpec {
    name: "scope",
    label: views::MEASURE,
    kind: OptionKind::Measure { choices: &[("all", "All"), ("land", "Land"), ("air", "Air")], default: "all" },
};
pub(crate) const COUNT_CONVERSIONS: OptionSpec = OptionSpec { name: "refits", label: "Count Conversions", kind: OptionKind::Toggle { default: true } };
pub(crate) const COUNT_REFITS: OptionSpec = OptionSpec { name: "refits", label: "Count Refits", kind: OptionKind::Toggle { default: true } };

pub(crate) const FACTORY_CHOOSE: &str = "Choose a country to see its military factory IC.";
pub(crate) const DOCKYARD_CHOOSE: &str = "Choose a country to see its dockyard spending.";
pub(crate) const BUILDING_CHOOSE: &str = "Choose a country to see its civilian factory IC.";
const REPAIR_NONE: &str = "The recording holds no dockyard repairs for";

pub(crate) const FACTORY_TITLE: &str = "Military Factory IC";
pub(crate) const DOCKYARD_TITLE: &str = "Dockyard Spending";
pub(crate) const BUILDING_TITLE: &str = "Civilian Factory IC";
pub(crate) const NO_DOCKYARD_SPENDING: &str = "No Dockyard Spending";

pub(crate) fn no_factory_ic(scope: &str) -> &'static str {
    match scope {
        "air" => "No Air Military Factory IC",
        "land" => "No Land Military Factory IC",
        _ => "No Military Factory IC",
    }
}

const FACTORY: Look = Look::country(FACTORY_TITLE, "Used", FACTORY_CHOOSE, "The recording holds no military factory IC for").unit("IC").nothing("No Military Factory IC");
const DOCKYARD: Look = Look::country(DOCKYARD_TITLE, "Used", DOCKYARD_CHOOSE, "The recording holds no dockyard spending for").unit("IC").nothing("No Dockyard Spending");
const REPAIR: Look = Look::country(DOCKYARD_TITLE, "Used", DOCKYARD_CHOOSE, REPAIR_NONE).unit("IC").nothing("No Repair Spending");
const BUILDING: Look = Look::country(BUILDING_TITLE, "Used", BUILDING_CHOOSE, "The recording holds no civilian factory IC for").unit("IC").nothing("No Civilian Factory IC");
const CONSTRUCTION_IC: Look = Look::country(BUILDING_TITLE, "Used", BUILDING_CHOOSE, "The recording holds no construction spending for").unit("IC").nothing("No Construction Spending");

pub(crate) const FACTORY_READS: &[Read] = &[
    Read { dataset: &SPENDING, params: &[("scope", Param::Choice { option: "scope", map: &[("air", "air")], otherwise: "land" }), ("rows", Param::Owned(COUNTRY.name))] },
    Read { dataset: &SPENDING, params: &[("scope", Param::Fixed("air")), ("rows", Param::Owned(COUNTRY.name))] },
    Read { dataset: &LINES, params: &[("rows", Param::Owned(COUNTRY.name))] },
    Read { dataset: &CONVERSION_LINES, params: &[] },
    Read { dataset: &SPENDING, params: &[("scope", Param::Choice { option: "scope", map: &[("air", "air")], otherwise: "land" }), ("rows", Param::Owned(COUNTRY.name)), ("at", Param::RangeStart)] },
    Read { dataset: &SPENDING, params: &[("scope", Param::Fixed("air")), ("rows", Param::Owned(COUNTRY.name)), ("at", Param::RangeStart)] },
];
pub(crate) const DOCKYARD_READS: &[Read] = &[
    Read { dataset: &SPENDING, params: &[("scope", Param::Fixed("dockyard-purposes")), ("rows", Param::Owned(COUNTRY.name))] },
    Read { dataset: &REPAIRS, params: &[] },
    Read { dataset: &LINES, params: &[("rows", Param::Owned(COUNTRY.name))] },
    Read { dataset: &dataset::refit_history::REFIT_HISTORY, params: &[] },
    Read { dataset: &SPENDING, params: &[("scope", Param::Fixed("dockyard-purposes")), ("rows", Param::Owned(COUNTRY.name)), ("at", Param::RangeStart)] },
    Read { dataset: &REPAIRS, params: &[("at", Param::RangeStart)] },
];

fn at_start<'a>(options: &Options, beside: &Beside<'a>, dataset: &dataset::Descriptor, nth: usize) -> Option<&'a State> {
    options.number(views::flow::SINCE.name)?;
    match beside.started(dataset).get(nth)? {
        Side::Read(state) => Some(state),
        Side::Without(_) => None,
    }
}
pub(crate) const BUILDING_READS: &[Read] = &[Read { dataset: &CIVILIAN_USE, params: &[] }, views::series::LABELS, Read { dataset: &CONSTRUCTION, params: &[] }, Read { dataset: &LOG, params: &[] }];

pub(crate) const NEW_PRODUCTION: &str = "New Production";
pub(crate) const CONVERSIONS: &str = "Conversions";
pub(crate) const NEW_SHIPS: &str = "New Ships";
pub const REFITS: &str = "Refits";
pub(crate) const REPAIRS_NAME: &str = "Repairs";
pub(crate) const PURPOSE_NOT_RECORDED: &str = widget_data::missing::BLANK_VALUE;
pub(crate) const OTHER_PURPOSES: &str = "Other Purposes";
const CONVERTED_FROM_WHY: &str = "No source design for this conversion";
pub(crate) const LINES_NOW: &str = "Lines Running Now";
pub const PROJECTS: &str = "Projects";
pub(crate) const CONSTRUCTION_IC_TITLE: &str = "Construction IC";
const NOT_A_PROJECT_CELL: &str = "The construction log holds no figure here";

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

pub(crate) const CATEGORY_NOT_RECORDED: &str = "No Category";

pub(crate) const UNKNOWN_CATEGORY: &str = "~category";

#[derive(Clone)]
pub(crate) struct Cat {
    order: usize,
    key: String,
    name: TextValue,
    art: Option<widget_data::Art>,
}

impl Cat {
    pub(crate) fn parts(&self) -> (usize, String, TextValue, Option<widget_data::Art>) {
        (self.order, self.key.clone(), self.name.clone(), self.art.clone())
    }

    pub(crate) fn lumps_types(&self) -> bool {
        dataset::categories::Category::of_token(&self.key).is_ok_and(dataset::categories::Category::lumps_types)
    }

    pub(crate) fn unknown() -> Cat {
        Cat { order: usize::MAX, key: UNKNOWN_CATEGORY.to_owned(), name: TextValue::Known(widget_data::Text::new(CATEGORY_NOT_RECORDED).expect("a label")), art: None }
    }
}

pub(crate) fn categories_of(state: &State) -> HashMap<String, Cat> {
    use dataset::categories::{CATEGORY, CATEGORY_ART, CATEGORY_KEY, Category};
    let t = &state.table;
    let (Some(name), Some(key)) = (t.column(CATEGORY.key), t.column(CATEGORY_KEY.key)) else { return HashMap::new() };
    let art = t.column(CATEGORY_ART.key);
    let mut out = HashMap::new();
    for (i, r) in t.rows().iter().enumerate() {
        let cat = match t.cell(i, key).text() {
            Some(TextValue::Known(token)) => {
                let order = Category::ORDER.iter().position(|c| c.token() == token.as_str()).unwrap_or(usize::MAX - 1);
                let art = art.and_then(|c| match t.cell(i, c) {
                    Cell::Art(a) => Some(a.clone()),
                    _ => None,
                });
                Cat { order, key: token.as_str().to_owned(), name: t.cell(i, name).text().cloned().unwrap_or_else(|| TextValue::Known(token.clone())), art }
            }
            Some(TextValue::NotRecorded(_)) => Cat::unknown(),
            _ => continue,
        };
        out.insert(r.key.as_str().to_owned(), cat);
    }
    out
}

pub(crate) fn category_of<'a>(cats: &'a HashMap<String, Cat>, keys: &[String]) -> Option<&'a Cat> {
    keys.iter().find_map(|k| cats.get(k))
}

#[derive(Clone, Copy, Default)]
struct Can {
    reworks: Option<bool>,
}

impl Can {
    fn allow(self, group: Group) -> bool {
        match group {
            Group::Refit | Group::Converted => self.reworks != Some(false),
            Group::New | Group::Other | Group::Unrecorded | Group::Repair => true,
        }
    }
}

fn can_of(state: &State) -> HashMap<String, Can> {
    let t = &state.table;
    let Some(reworks) = t.column(crate::tree::REWORKS.key) else { return HashMap::new() };
    t.rows()
        .iter()
        .enumerate()
        .filter(|&(i, _)| !matches!(t.cell(i, reworks), Cell::Empty))
        .map(|(i, r)| (r.key.as_str().to_owned(), Can { reworks: t.cell(i, reworks).value().and_then(Value::measured).map(|v| !v.is_zero()) }))
        .collect()
}

#[derive(Default)]
struct TypeAcc {
    who: Option<Who>,
    order: usize,
    can: Can,
    groups: BTreeMap<Group, Vec<Part>>,
}

#[derive(Default)]
struct CatAcc {
    cat: Option<Cat>,
    types: BTreeMap<String, TypeAcc>,
}

type Cats = BTreeMap<(usize, String), CatAcc>;

fn merge_design(into: &mut Vec<Part>, d: Part) {
    match into.iter_mut().find(|x| x.key == d.key) {
        Some(x) => x.value = sum(&[&x.value, &d.value]),
        None => into.push(d),
    }
}

fn place<'a>(cats: &'a mut Cats, cat: Option<&Cat>, ty: &Part, can: Can) -> &'a mut TypeAcc {
    let cat = cat.cloned().unwrap_or_else(|| Cat::unknown());
    let entry = cats.entry((cat.order, cat.key.clone())).or_default();
    entry.cat.get_or_insert(cat);
    let next = entry.types.len();
    let acc = entry.types.entry(ty.key.clone()).or_insert_with(|| TypeAcc { order: next, can, ..TypeAcc::default() });
    acc.who.get_or_insert_with(|| ty.who.clone());
    acc
}

struct Source<'a> {
    owner: &'a str,
    naval: bool,
    cats: HashMap<String, Cat>,
    can: HashMap<String, Can>,
}

impl<'a> Source<'a> {
    fn of(state: &State, owner: &'a str, naval: bool) -> Self {
        Self { owner, naval, cats: categories_of(state), can: can_of(state) }
    }
}

fn regroup(read: &Parts, from: &Source<'_>, keep: &dyn Fn(Group) -> bool, gated: Group, open: &mut BTreeSet<String>, cats: &mut Cats) {
    for purpose in &read.parts {
        let Some(group) = group_of(&purpose.key, from.naval) else { continue };
        for ty in &purpose.children {
            let type_key = format!("{}/{}/{}", from.owner, purpose.key, ty.key);
            let can = from.can.get(&type_key).copied().unwrap_or_default();
            let designs: Vec<(Option<&Cat>, Part)> = if ty.children.is_empty() {
                vec![(category_of(&from.cats, std::slice::from_ref(&type_key)), Part::new(format!("~{}", ty.key), ty.who.clone(), ty.value.clone()))]
            } else {
                ty.children.iter().map(|d| (category_of(&from.cats, &[format!("{type_key}/{}", d.key), type_key.clone()]), d.clone())).collect()
            };
            for (cat, design) in designs {
                if can.allow(gated) || (group == gated && design.value.measured().is_some_and(|f| !f.is_zero())) {
                    open.insert(match cat {
                        Some(cat) if cat.lumps_types() => ty.key.clone(),
                        cat => format!("{}{PATH}{}", cat.map_or(UNKNOWN_CATEGORY, |c| c.key.as_str()), ty.key),
                    });
                }
                if keep(group) {
                    merge_design(place(cats, cat, ty, can).groups.entry(group).or_default(), design);
                }
            }
        }
    }
}

fn hold(option: &OptionSpec, why: &str, open: BTreeSet<String>) -> OptionHold {
    OptionHold::new(option.name, why, open.into_iter().map(|key| RowKey::from(key.as_str())).collect())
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
            let can = acc.can;
            let groups: Vec<Part> = acc.groups.into_iter().filter(|(g, designs)| can.allow(*g) || designs.iter().any(|d| d.value.measured().is_some_and(|f| !f.is_zero()))).map(|(g, designs)| group_part(g, naval, &type_name, designs)).collect();
            let values: Vec<&Value> = groups.iter().map(|g| &g.value).collect();
            let value = sum(&values);
            Part::new(key, Who { paint: None, ..who }, value).title(format!("{type_name} {title_suffix}")).children(groups)
        })
        .collect()
}

fn cats_parts(cats: Cats, naval: bool, suffix: &str) -> Vec<Part> {
    cats.into_values()
        .flat_map(|acc| {
            let cat = acc.cat.unwrap_or_else(|| Cat::unknown());
            let mut types = types_parts(acc.types, naval, suffix);
            if cat.lumps_types() {
                for ty in &mut types {
                    if ty.who.art.is_none() {
                        ty.who.art = ty.children.iter().flat_map(|group| &group.children).find_map(|design| design.who.art.clone());
                    }
                }
                return types;
            }
            let values: Vec<&Value> = types.iter().map(|t| &t.value).collect();
            let value = sum(&values);
            let name = cat.name.text().map_or_else(|| CATEGORY_NOT_RECORDED.to_owned(), |t| t.as_str().to_owned());
            let who = Who::unpainted(cat.name.clone());
            let who = match cat.art {
                Some(a) => who.art(a),
                None => who,
            };
            vec![Part::new(cat.key, who, value).title(format!("{name} {suffix}")).children(types)]
        })
        .collect()
}

fn whole_of(parts: &[Part], source: Value) -> Value {
    let values: Vec<&Value> = parts.iter().map(|p| &p.value).collect();
    let recorded = sum(&values);
    if !source.is_absent() {
        return recorded;
    }
    match (&source, &recorded) {
        (Value::NotRecorded(why), Value::Known(amount)) => Value::partial(amount.get(), why.clone(), Bound::AtLeast),
        (Value::NotRecorded(_), Value::Partial { .. }) => recorded,
        _ => source,
    }
}

struct LineRow {
    design: String,
    ty: String,
    row: DetailRow,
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
        .filter_map(|(i, row)| {
            let design = text(i, name)?;
            let efficiency = match value(i, eff).measured() {
                Some(f) => widget_data::Fixed::new(f.units(), f.scale().saturating_add(2)).map_or_else(|_| value(i, eff), Value::known),
                None => value(i, eff),
            };
            Some(LineRow {
                design,
                ty: text(i, ty).unwrap_or_default(),
                row: DetailRow {
                    key: row.key.clone(),
                    cells: vec![
                        DetailCell::Text(t.cell(i, name).text()?.clone()),
                        DetailCell::Of(value(i, active), value(i, requested)),
                        DetailCell::Efficiency(efficiency),
                        DetailCell::Figure(value(i, out)),
                    ],
                },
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
    let rows: Vec<_> = lines.iter().filter(|l| l.ty == type_name && names.get(&l.design) == Some(&1)).map(|l| l.row.clone()).collect();
    if rows.is_empty() {
        return None;
    }
    let columns = [LINES_NOW, if naval { "Dockyards" } else { "Factories" }, "Efficiency", "Per Week"]
        .into_iter().map(|head| DetailColumn { head: head.into(), unit: None }).collect();
    Some(Detail::Table(DetailTable { title: LINES_NOW.into(), columns, rows }))
}

fn arrow(from: &TextValue, to: &TextValue) -> TextValue {
    let Some(source) = from.text() else { return to.clone() };
    let Some(target) = to.text() else { return from.clone() };
    widget_data::Text::new(format!("{} \u{2192} {}", source.as_str(), target.as_str())).map_or_else(|_| to.clone(), TextValue::Known)
}

pub(crate) struct Moves {
    pub(crate) read: bool,
    pub(crate) by_type: HashMap<String, Vec<Part>>,
}

fn conversion_moves(beside: &Beside<'_>, owner: &str) -> Moves {
    use crate::conversions::{FROM, SPENT, TO, UNITS};
    let Some(Side::Read(state)) = beside.of(&CONVERSION_LINES) else { return Moves { read: false, by_type: HashMap::new() } };
    let t = &state.table;
    let (Some(from), Some(to), Some(ic)) = (t.column(FROM.key), t.column(TO.key), t.column(SPENT.key)) else { return Moves { read: false, by_type: HashMap::new() } };
    let units = t.column(UNITS.key);
    let mut by_type: HashMap<String, Vec<Part>> = HashMap::new();
    let prefix = format!("{owner}/");
    for (i, r) in t.rows().iter().enumerate() {
        let Some(rest) = r.key.as_str().strip_prefix(&prefix) else { continue };
        let Some((ty, line)) = rest.split_once('/') else { continue };
        let f = t.cell(i, from).text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(CONVERTED_FROM_WHY)));
        let to_name = t.cell(i, to).text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason("The design converted to was not named.")));
        let value = t.cell(i, ic).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason("The IC this conversion spent was not recorded.")));
        let mut part = Part::new(line, Who::unpainted(arrow(&f, &to_name)), value);
        part.count = units.and_then(|c| t.cell(i, c).value().cloned());
        by_type.entry(ty.to_owned()).or_default().push(part);
    }
    Moves { read: true, by_type }
}

fn refit_moves(beside: &Beside<'_>, owner: &str) -> Moves {
    use dataset::refit_history::{FROM, PARENT, SHIPS, SPENT, TO};
    let Some(Side::Read(state)) = beside.of(&dataset::refit_history::REFIT_HISTORY) else { return Moves { read: false, by_type: HashMap::new() } };
    let t = &state.table;
    let (Some(from), Some(to), Some(ic), Some(parent)) = (t.column(FROM.key), t.column(TO.key), t.column(SPENT.key), t.column(PARENT.key)) else { return Moves { read: false, by_type: HashMap::new() } };
    let ships = t.column(SHIPS.key);
    let text = |i: usize, c: usize| t.cell(i, c).text().cloned();
    let mut by_type: HashMap<String, Vec<Part>> = HashMap::new();
    let prefix = format!("{owner}/");
    for (i, r) in t.rows().iter().enumerate() {
        if !matches!(t.cell(i, parent), Cell::Empty) {
            continue;
        }
        let Some(rest) = r.key.as_str().strip_prefix(&prefix) else { continue };
        let Some((ty, line)) = rest.split_once('/') else { continue };
        let line_key = r.key.as_str();
        let f = match text(i, from) {
            Some(TextValue::Known(k)) => TextValue::Known(k),
            _ => {
                let sources: Vec<String> = (0..t.len()).filter(|&s| text(s, parent).as_ref().and_then(TextValue::text).is_some_and(|p| p.as_str() == line_key)).filter_map(|s| text(s, from).and_then(|v| v.text().map(|x| x.as_str().to_owned()))).collect();
                if sources.is_empty() { TextValue::NotRecorded(reason("No ship on this refit line was read, so its source design is not recorded.")) } else { TextValue::Known(widget_data::Text::new(sources.join(", ")).expect("a design list")) }
            }
        };
        let to_name = text(i, to).unwrap_or_else(|| TextValue::NotRecorded(reason("The design refitted to was not named.")));
        let value = t.cell(i, ic).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason("The IC this refit line spent was not recorded.")));
        let mut part = Part::new(line, Who::unpainted(arrow(&f, &to_name)), value);
        part.count = ships.and_then(|c| t.cell(i, c).value().cloned());
        by_type.entry(ty.to_owned()).or_default().push(part);
    }
    Moves { read: true, by_type }
}

fn attach(parts: &mut [Part], naval: bool, lines: &[LineRow], moves: &Moves, out: &mut Vec<(Option<String>, Detail)>) {
    for part in parts {
        let grouped = part.key == UNKNOWN_CATEGORY || dataset::categories::Category::of_token(&part.key).is_ok();
        if grouped {
            for ty in &mut part.children {
                let key = format!("{}{PATH}{}", part.key, ty.key);
                attach_type(ty, &key, naval, lines, moves, out);
            }
        } else {
            let key = part.key.clone();
            attach_type(part, &key, naval, lines, moves, out);
        }
    }
}

fn attach_type(ty: &mut Part, type_key: &str, naval: bool, lines: &[LineRow], moves: &Moves, out: &mut Vec<(Option<String>, Detail)>) {
    let type_name = name_text(ty).unwrap_or_default();
    let all: Vec<&Part> = ty.children.iter().flat_map(|g| &g.children).collect();
    let lines_here = lines_detail(lines, &type_name, &all, naval);
    for g in &mut ty.children {
        let moved = g.key == Group::Converted.key() || g.key == Group::Refit.key();
        if moved && moves.read {
            if let Some(found) = moves.by_type.get(&ty.key) {
                g.children = found.clone();
            }
            continue;
        }
        if (g.key == Group::New.key() || g.key == Group::Converted.key())
            && let Some(d) = &lines_here
        {
            out.push((Some(format!("{type_key}{PATH}{}", g.key)), d.clone()));
        }
    }
}

fn owner_of(state: &State, parts: &Parts) -> String {
    parts.whole_row.and_then(|r| state.table.rows().get(r)).map(|r| r.key.as_str().to_owned()).unwrap_or_default()
}

pub(crate) fn production_parts(format: Format, whole: Value, parts: Vec<Part>, nothing: &str) -> Parts {
    let mut out = Parts::new(format, whole);
    if parts.is_empty() {
        out.empty = Some(if out.whole.is_zero() { nothing.to_owned() } else { format!("{nothing} Recorded") });
    }
    out.parts = parts;
    out
}

pub fn factory(form: Form, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    let scope = options.choice(SCOPE.name);
    let count = options.toggle_or(COUNT_CONVERSIONS.name, true);
    let keep = |g: Group| count || !matches!(g, Group::Converted | Group::Refit);
    let state = &*breakdown::since(state, at_start(options, beside, &SPENDING, 0));
    let first = breakdown::read(&FACTORY, options, state)?;
    let owner = owner_of(state, &first);
    let lines = line_rows(beside, &owner);
    let mut cats = Cats::new();
    let mut open = BTreeSet::new();
    regroup(&first, &Source::of(state, &owner, false), &keep, Group::Converted, &mut open, &mut cats);
    let mut whole = first.whole;
    if scope == "all" {
        match beside.of(&SPENDING) {
            Some(Side::Read(s)) => {
                let s = &*breakdown::since(s, at_start(options, beside, &SPENDING, 1));
                let air = breakdown::read(&FACTORY, options, s).unwrap_or_else(|why| Parts::unrecorded(first.format.clone(), &why.to_string()));
                let air_owner = owner_of(s, &air);
                regroup(&air, &Source::of(s, &air_owner, false), &keep, Group::Converted, &mut open, &mut cats);
                if !whole.is_absent() {
                    whole = air.whole;
                }
            }
            Some(Side::Without(why)) => whole = Value::NotRecorded(reason(why)),
            None => {}
        }
    }
    let mut parts = cats_parts(cats, false, "Spending");
    let mut details = Vec::new();
    let moves = if at_start(options, beside, &SPENDING, 0).is_some() { Moves { read: true, by_type: HashMap::new() } } else { conversion_moves(beside, &owner) };
    attach(&mut parts, false, &lines, &moves, &mut details);
    let mut out = production_parts(breakdown::decimals(options, &IC_DECIMALS), whole_of(&parts, whole), parts, no_factory_ic(scope));
    out.details = details;
    out.holds = vec![hold(&COUNT_CONVERSIONS, crate::produced_view::NOTHING_CONVERTS, open)];
    let basis = format!("{}:{scope}:{count}", options.country(COUNTRY.name).unwrap_or(""));
    breakdown::build(&FACTORY, &Setup { form, basis: &basis, hierarchy: scope }, options, out, hour)
}

pub fn dockyard(form: Form, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    let count = options.toggle_or(COUNT_REFITS.name, true);
    let keep = |g: Group| count || g != Group::Refit;
    let state = &*breakdown::since(state, at_start(options, beside, &SPENDING, 0));
    let built = breakdown::read(&DOCKYARD, options, state)?;
    let owner = owner_of(state, &built);
    let tag = options.country(COUNTRY.name).unwrap_or("").to_owned();
    let mut cats = Cats::new();
    let mut open = BTreeSet::new();
    regroup(&built, &Source::of(state, &owner, true), &keep, Group::Refit, &mut open, &mut cats);
    if let Some(Side::Read(s)) = beside.of(&REPAIRS)
        && let s = &*breakdown::since(s, at_start(options, beside, &REPAIRS, 0))
        && let Ok(rep) = breakdown::read(&REPAIR, options, s)
    {
        let lookup = categories_of(s);
        let rep_owner = owner_of(s, &rep);
        for ty in &rep.parts {
            let type_key = format!("{rep_owner}/{}", ty.key);
            for d in &ty.children {
                let cat = category_of(&lookup, &[format!("{type_key}/{}", d.key), type_key.clone()]);
                merge_design(place(&mut cats, cat, ty, Can::default()).groups.entry(Group::Repair).or_default(), d.clone());
            }
            if ty.children.is_empty() {
                let cat = category_of(&lookup, std::slice::from_ref(&type_key));
                merge_design(place(&mut cats, cat, ty, Can::default()).groups.entry(Group::Repair).or_default(), Part::new(format!("~{}", ty.key), ty.who.clone(), ty.value.clone()));
            }
        }
    }
    let mut parts = cats_parts(cats, true, "Spending");
    let mut details = Vec::new();
    let moves = if at_start(options, beside, &SPENDING, 0).is_some() { Moves { read: true, by_type: HashMap::new() } } else { refit_moves(beside, &owner) };
    attach(&mut parts, true, &line_rows(beside, &owner), &moves, &mut details);
    let mut out = production_parts(breakdown::decimals(options, &IC_DECIMALS), whole_of(&parts, built.whole), parts, NO_DOCKYARD_SPENDING);
    out.details = details;
    out.holds = vec![hold(&COUNT_REFITS, crate::produced_view::NOTHING_REFITS, open)];
    let basis = format!("{tag}:{count}");
    breakdown::build(&DOCKYARD, &Setup { form, basis: &basis, hierarchy: "type" }, options, out, hour)
}

struct Project {
    building: Option<String>,
    repair: Option<Value>,
    build: Option<Value>,
    started: i32,
    born: i32,
    id: u64,
    cells: Vec<DetailCell>,
}

fn project_text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(reason(NOT_A_PROJECT_CELL)),
    }
}

fn project_figure(cell: &Cell) -> Value {
    match cell {
        Cell::Int(n) => widget_data::Fixed::from_i64(*n, 0).map_or_else(|_| Value::NotRecorded(reason(NOT_A_PROJECT_CELL)), Value::known),
        Cell::Value(value) => value.clone(),
        Cell::Text(TextValue::NotRecorded(why)) => Value::NotRecorded(why.clone()),
        _ => Value::NotRecorded(reason(NOT_A_PROJECT_CELL)),
    }
}

fn projects(beside: &Beside<'_>, slot: u64, hour: i32) -> (Vec<Project>, Option<Arc<str>>) {
    let page = match views::series::log_window(beside, &LOG, hour) {
        views::series::LogWindow::None => return (Vec::new(), None),
        views::series::LogWindow::Without(why) => return (Vec::new(), Some(why.into())),
        views::series::LogWindow::Page(page) => page,
    };
    let rows = page.rows
        .iter()
        .map(|row| &row.occurrence)
        .filter(|o| matches!(o.cells.get(log::COUNTRY), Some(Cell::Int(at)) if u64::try_from(*at) == Ok(slot)))
        .map(|o| {
            let cells = &o.cells;
            let started = match cells[log::DATE] {
                Cell::Int(at) => i32::try_from(at).unwrap_or(o.born),
                _ => o.born,
            };
            let status = project_text(&cells[log::STATUS]);
            let tone = match status.text().map(|s| s.as_str()) {
                Some(log::BUILT | log::REPAIRED | log::REPAIRED_AND_BUILT | log::COMPLETED) => Tone::Positive,
                Some(log::BUILDING_NOW | log::REPAIRING) => Tone::Accent,
                Some(log::REMOVED | log::LEFT) => Tone::Muted,
                _ => Tone::Default,
            };
            let work = match cells.get(log::WORK) {
                Some(Cell::Key(key)) => key.as_str(),
                _ => "",
            };
            Project {
                building: project_text(&cells[log::BUILDING]).text().map(|t| t.as_str().to_owned()),
                repair: matches!(work, log::REPAIR_WORK | log::BOTH_WORK).then(|| project_figure(&cells[log::REPAIR_OUTPUT])),
                build: matches!(work, log::NEW_WORK | log::BOTH_WORK).then(|| project_figure(&cells[log::CONSTRUCTION_OUTPUT])),
                started,
                born: o.born,
                id: o.id,
                cells: vec![
                    DetailCell::Text(project_text(&cells[log::PLACE])),
                    DetailCell::Text(project_text(&cells[log::LEVELS])),
                    DetailCell::Figure(project_figure(&cells[log::FACTORIES])),
                    DetailCell::Status(status, tone),
                    DetailCell::Text(TextValue::Known(widget_data::Text::new(widget_data::date::format_day(started)).expect("a date"))),
                ],
            }
        })
        .collect();
    (rows, page.light.as_ref().map(|dark| Arc::clone(dark.reason())))
}

fn projects_detail(listed: &[Project], building: &str, repairs: bool) -> Option<Detail> {
    let mut projects: Vec<_> = listed.iter()
        .filter(|p| p.building.as_deref() == Some(building))
        .filter_map(|p| {
            let amount = if repairs { p.repair.as_ref() } else { p.build.as_ref() }?;
            Some((p, amount))
        })
        .collect();
    if projects.is_empty() {
        return None;
    }
    projects.sort_by_key(|(p, amount)| std::cmp::Reverse((amount.measured(), p.started, p.id)));
    let mut rows: Vec<_> = projects.into_iter().map(|(p, amount)| {
        let mut cells = p.cells.clone();
        cells.insert(1, DetailCell::Amount(amount.clone()));
        DetailRow { key: RowKey::new(format!("{}-{}", p.born, p.id)), cells }
    }).collect();
    let mut columns: Vec<_> = ["Place", "IC", "Levels", "Factories", "Status", "Started"].into_iter().map(|head| DetailColumn { head: head.into(), unit: None }).collect();
    if rows.iter().all(|r| matches!(r.cells.get(3), Some(DetailCell::Figure(v)) if v.is_absent())) {
        columns.remove(3);
        for row in &mut rows {
            row.cells.remove(3);
        }
    }
    Some(Detail::Table(DetailTable { title: PROJECTS.into(), columns, rows }))
}

fn text_cell(t: &widget_data::model::Table, row: usize, column: Option<usize>) -> Option<String> {
    match column.map(|c| t.cell(row, c)) {
        Some(Cell::Text(text)) => text.text().map(|t| t.as_str().to_owned()),
        _ => None,
    }
}

fn civilian_parts(options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<(Parts, u64), views::Blocked> {
    use dataset::parts::{NAME, PAINT, PARENT, PART};
    let t = &state.table;
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    let slot = match views::series::Labels::of(beside).slots(tag).as_slice() {
        [slot] => *slot,
        [] => return Err(views::common::country_absent()),
        _ => return Err(views::common::shared_tag()),
    };
    let (to, part, parent, name, paint) = (t.column(views::pairs::TO), t.column(PART.key), t.column(PARENT.key), t.column(NAME.key), t.column(PAINT.key));
    let rows: Vec<usize> = (0..t.len()).filter(|&i| to.and_then(|c| t.cell(i, c).value()).and_then(Value::measured).is_some_and(|v| v.trunc() == i128::from(slot))).collect();
    if rows.is_empty() {
        return Err(views::not_recorded(format!("The recording holds no civilian factory IC for {tag} at this hour")));
    }
    if t.column(civilian_use::IC).is_none() || t.column(&views::totals::banked(civilian_use::IC)).is_none() {
        return Err(views::not_recorded("The recording holds no civilian factory IC at this hour"));
    }
    let who = |row: usize| {
        let named = match name.map(|c| t.cell(row, c)) {
            Some(Cell::Text(text)) => text.clone(),
            _ => TextValue::NotRecorded(reason("The recording holds no name for this part")),
        };
        match paint.map(|c| t.cell(row, c)) {
            Some(Cell::Paint(p)) => Who::new(named, *p),
            _ => Who::unpainted(named),
        }
    };
    let mut whole = Value::NotRecorded(reason("The recording holds no whole for this country at this hour."));
    let mut by_parent: BTreeMap<String, Vec<(String, Part)>> = BTreeMap::new();
    for &row in &rows {
        let value = views::totals::ic_at(state, row, civilian_use::IC, hour);
        match text_cell(t, row, part) {
            None => whole = value,
            Some(key) if !matches!(value, Value::Zero) => {
                let parent = text_cell(t, row, parent).unwrap_or_default();
                let path = if parent.is_empty() { key.clone() } else { format!("{parent}/{key}") };
                by_parent.entry(parent).or_default().push((path, Part::new(key, who(row), value)));
            }
            Some(_) => {}
        }
    }
    fn nest(path: &str, by_parent: &mut BTreeMap<String, Vec<(String, Part)>>) -> Vec<Part> {
        let Some(level) = by_parent.remove(path) else { return Vec::new() };
        level.into_iter().map(|(path, part)| { let children = nest(&path, by_parent); part.children(children) }).collect()
    }
    let parts = nest("", &mut by_parent);
    let mut out = Parts::new(breakdown::decimals(options, &IC_DECIMALS), whole);
    out.parts = parts;
    Ok((out, slot))
}

fn construction_ic(parts: &mut Parts, options: &Options, beside: &Beside<'_>) {
    let position = parts.parts.iter().position(|part| part.key == civilian_use::CONSTRUCTION);
    let spending = match beside.of(&CONSTRUCTION) {
        Some(Side::Read(state)) => breakdown::read(&CONSTRUCTION_IC, options, state).ok(),
        _ => None,
    };
    let Some(spent) = spending.filter(|s| s.whole.exact().is_some() || s.whole.measured().is_some_and(|v| !v.is_zero())) else {
        if let Some(index) = position {
            parts.parts[index].who = Who::named("Construction (Allocated)", Paint::Series(0));
        }
        return;
    };
    let construction = Part::new(civilian_use::CONSTRUCTION, Who::named("Construction", Paint::Series(0)), spent.whole)
        .title(CONSTRUCTION_IC_TITLE)
        .children(spent.parts);
    match position {
        Some(index) => parts.parts[index] = construction,
        None => parts.parts.insert(0, construction),
    }
    parts.whole = Value::sum(parts.parts.iter().map(|part| &part.value)).unwrap_or_else(|_| Value::NotRecorded(reason("The parts could not be added.")));
}

pub(crate) const SPLIT_NOT_RECORDED: &str = "This recording holds no split of these factories by line: it was made before the recorder read them";

fn unsplit(parts: &mut [Part]) {
    for top in parts.iter_mut().filter(|top| top.key == civilian_use::CONSTRUCTION || top.key == civilian_use::NATIONAL_PROJECTS) {
        if top.children.is_empty() && top.value.measured().is_some_and(|v| !v.is_zero()) {
            top.children.push(Part::new(civilian_use::UNSPLIT, Who::unpainted(TextValue::NotRecorded(reason(SPLIT_NOT_RECORDED))), top.value.clone()));
        }
    }
}

pub fn building(form: Form, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    let (mut parts, slot) = civilian_parts(options, state, beside, hour)?;
    construction_ic(&mut parts, options, beside);
    unsplit(&mut parts.parts);
    let (listed, missing) = projects(beside, slot, hour);
    parts.diagnostic = missing.map(|reason| (LOG.name, reason));
    let mut details = Vec::new();
    if let Some(construction) = parts.parts.iter_mut().find(|top| top.key == civilian_use::CONSTRUCTION) {
        for work in &mut construction.children {
            let repairs = work.key == civilian_use::REPAIR;
            for ty in &mut work.children {
                let Some(name) = name_text(ty) else { continue };
                let purpose = if repairs { "Repairs" } else { "Construction" };
                ty.title = Some(format!("{name} {purpose}"));
                if let Some(detail) = projects_detail(&listed, &name, repairs) {
                    details.push((Some(format!("{}{PATH}{}{PATH}{}", construction.key, work.key, ty.key)), detail));
                }
            }
        }
    }
    parts.details = details;
    let basis = options.country(COUNTRY.name).unwrap_or("").to_owned();
    breakdown::build(&BUILDING, &Setup { form, basis: &basis, hierarchy: "use" }, options, parts, hour)
}

macro_rules! forms {
    ($parts:ident, $ring:ident, $mosaic:ident, $call:expr) => {
        fn $parts(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
            $call(Form::Parts, options, state, beside, hour)
        }
        fn $ring(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
            $call(Form::Ring, options, state, beside, hour)
        }
        fn $mosaic(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
            $call(Form::Mosaic, options, state, beside, hour)
        }
    };
}

forms!(factory_parts, factory_ring, factory_mosaic, factory);
forms!(dockyard_parts, dockyard_ring, dockyard_mosaic, dockyard);
forms!(building_parts, building_ring, building_mosaic, building);

const FACTORY_BASE: View = View {
    kind: "military-factory-spending",
    view: "parts",
    title: FACTORY_TITLE,
    label: "Parts",
    family: Family::Breakdown,
    reads: FACTORY_READS,
    options: &[COUNTRY, SCOPE, COUNT_CONVERSIONS, IC_DECIMALS, LABELS_ON_BAR, views::flow::SINCE],
    choose: Some(Choose { option: COUNTRY.name, prompt: FACTORY_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(factory_parts)),
};

pub static FACTORY_PARTS: View = FACTORY_BASE;
pub(crate) static FACTORY_RING: View = View { view: "ring", label: "Ring", options: &[COUNTRY, SCOPE, COUNT_CONVERSIONS, IC_DECIMALS, LABELS_ON_RING, breakdown::SHOW_LEGEND, views::chart::HIDDEN, views::flow::SINCE], program: Program::Stamped(views::Stamped::Breakdown(factory_ring)), ..FACTORY_BASE };
pub(crate) static FACTORY_MOSAIC: View = View { view: "mosaic", label: "Mosaic", options: &[COUNTRY, SCOPE, COUNT_CONVERSIONS, IC_DECIMALS, views::chart::LEGEND, views::chart::HIDDEN, views::flow::SINCE], program: Program::Stamped(views::Stamped::Breakdown(factory_mosaic)), ..FACTORY_BASE };

const DOCKYARD_BASE: View = View {
    kind: "dockyard-spending",
    view: "parts",
    title: DOCKYARD_TITLE,
    label: "Parts",
    family: Family::Breakdown,
    reads: DOCKYARD_READS,
    options: &[COUNTRY, COUNT_REFITS, IC_DECIMALS, LABELS_ON_BAR, views::flow::SINCE],
    choose: Some(Choose { option: COUNTRY.name, prompt: DOCKYARD_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(dockyard_parts)),
};

pub(crate) static DOCKYARD_PARTS: View = DOCKYARD_BASE;
pub(crate) static DOCKYARD_RING: View = View { view: "ring", label: "Ring", options: &[COUNTRY, COUNT_REFITS, IC_DECIMALS, LABELS_ON_RING, breakdown::SHOW_LEGEND, views::chart::HIDDEN, views::flow::SINCE], program: Program::Stamped(views::Stamped::Breakdown(dockyard_ring)), ..DOCKYARD_BASE };
pub(crate) static DOCKYARD_MOSAIC: View = View { view: "mosaic", label: "Mosaic", options: &[COUNTRY, COUNT_REFITS, IC_DECIMALS, views::chart::LEGEND, views::chart::HIDDEN, views::flow::SINCE], program: Program::Stamped(views::Stamped::Breakdown(dockyard_mosaic)), ..DOCKYARD_BASE };

const BUILDING_BASE: View = View {
    kind: "construction-spending",
    view: "parts",
    title: BUILDING_TITLE,
    label: "Parts",
    family: Family::Breakdown,
    reads: BUILDING_READS,
    options: &[COUNTRY, IC_DECIMALS, LABELS_ON_BAR],
    choose: Some(Choose { option: COUNTRY.name, prompt: BUILDING_CHOOSE }),
    program: Program::Breakdown(building_parts),
};

pub(crate) static BUILDING_PARTS: View = BUILDING_BASE;
pub(crate) static BUILDING_RING: View = View { view: "ring", label: "Ring", options: &[COUNTRY, IC_DECIMALS, LABELS_ON_RING, breakdown::SHOW_LEGEND, views::chart::HIDDEN], program: Program::Breakdown(building_ring), ..BUILDING_BASE };
pub(crate) static BUILDING_MOSAIC: View = View { view: "mosaic", label: "Mosaic", options: &[COUNTRY, IC_DECIMALS, views::chart::LEGEND, views::chart::HIDDEN], program: Program::Breakdown(building_mosaic), ..BUILDING_BASE };
