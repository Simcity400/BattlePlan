use std::collections::{BTreeMap, HashMap};

use dataset::State;
use dataset::categories::{Category, Factory};
use dataset::parts::{ART, NAME, VALUE};
use dataset::rows::reason;
use replay_data::rows::EquipmentDomain;
use views::breakdown::{self, LABELS_ON_BAR, LABELS_ON_RING, Look, Part, Setup};
use views::common::COUNTRY;
use views::{Choose, Family, OptionKind, OptionSpec, Options, Param, Program, Read, View, When};
use widget_models::breakdown::{BreakdownModel, Form, Who, child_key};
use widget_data::model::{Cell, RowKey, Table, Valid};
use widget_data::{Bound, Fixed, Format, NumberFormat, TextValue, Value};

use crate::losses::{IC, LOSSES, SOURCE, UNREAD_COMBAT_LOG, UNREAD_DESTRUCTION};
use crate::produced_view::{self, COUNT};
use crate::spending_views::{CATEGORY_NOT_RECORDED, Cat, categories_of, category_of, production_parts};

pub const SCOPE: OptionSpec = OptionSpec {
    name: "scope",
    label: views::MEASURE,
    kind: OptionKind::Measure { choices: &[("all", "Land & Air"), ("land", "Land"), ("air", "Air")], default: "all" },
};
pub const SPLIT_BY: OptionSpec = OptionSpec {
    name: "splitBy",
    label: "Split By",
    kind: OptionKind::Choice { choices: &[("branch", "Equipment"), ("cause", "Cause")], default: "branch" },
};
pub(crate) const LAND_SOURCE: OptionSpec = OptionSpec {
    name: "land-source",
    label: "Land Losses",
    kind: OptionKind::Choice { choices: &[("destruction", "Every Destruction"), ("combat-log", "Game's Combat Log")], default: "destruction" }
        .shown_when(When::one_of(SCOPE.name, &["all", "land"])),
};

const READS: &[Read] = &[Read { dataset: &LOSSES, params: &[(SOURCE.name, Param::Option(LAND_SOURCE.name)), ("rows", Param::Owned(COUNTRY.name))] }];
const FIXED_READS: &[Read] = &[Read { dataset: &LOSSES, params: &[(SOURCE.name, Param::Fixed(SOURCE.default)), ("rows", Param::Owned(COUNTRY.name))] }];
const CHOOSE: &str = "Choose a country to see its equipment losses.";
const NONE: &str = "Equipment losses hold no country";
const EQUIPMENT: Look = Look::country("Equipment Losses", "Lost", CHOOSE, NONE).unit("IC").nothing("No Equipment Losses");
const AIR: Look = Look::country("Air Equipment Losses", "Lost", CHOOSE, NONE).unit("IC").nothing("No Air Equipment Losses");
const NAVAL: Look = Look::country("Naval Equipment Losses", "Lost", CHOOSE, NONE).unit("Dockyard IC").nothing("No Naval Equipment Losses");

pub(crate) const FORMED_WITHOUT_IC: &str = "This recording's equipment losses were written without their production cost";
const UNKNOWN_BRANCH: &str = "Some losses have no recorded production category and cannot be assigned to a branch.";
pub const UNITS: &str = "Units";
pub(crate) const AVERAGE_COST: &str = "Average Production Cost";
const CONVOY: &str = "Convoy";

fn text(t: &Table, row: usize, column: Option<usize>) -> Option<String> {
    column.and_then(|c| t.cell(row, c).text()).and_then(TextValue::text).map(|s| s.as_str().to_owned())
}

pub fn unpriced(units: &str) -> String {
    format!("{units} lost units have no recorded production cost; the total counts only priced units")
}

struct Group {
    who: Who,
    title: String,
    lifted: bool,
    types: BTreeMap<String, (String, Vec<Part>)>,
}

fn sum(parts: &[Part]) -> Value {
    Value::sum(parts.iter().map(|p| &p.value)).unwrap_or_else(|_| Value::NotRecorded(reason(NONE)))
}

impl Group {
    fn into_part(self, key: String) -> Part {
        let counted = |mut equipment: Part, designs: Vec<Part>| {
            if designs.iter().all(|part| part.count.is_some()) {
                equipment.count = Value::sum(designs.iter().filter_map(|part| part.count.as_ref())).ok();
            }
            equipment.children(designs)
        };
        if self.lifted {
            let designs: Vec<Part> = self.types.into_values().flat_map(|(_, designs)| designs).collect();
            return counted(Part::new(key, self.who, sum(&designs)).title(self.title), designs);
        }
        let mut types = Vec::new();
        for (ty, (name, designs)) in self.types {
            types.push(counted(Part::new(ty, Who::plain(&name), sum(&designs)).title(format!("{name} Losses")), designs));
        }
        Part::new(key, self.who, sum(&types)).title(self.title).children(types)
    }
}

fn domain_of(cause: &str, category: &str) -> Option<EquipmentDomain> {
    if matches!(cause, "sunk-ships" | "sunk-convoys") {
        return Some(EquipmentDomain::Naval);
    }
    match Category::of_token(category).ok()? {
        Category::Air => Some(EquipmentDomain::Air),
        Category::Land | Category::Armor => Some(EquipmentDomain::Land),
        Category::CapitalShips | Category::ScreenShips | Category::OtherShips => Some(EquipmentDomain::Naval),
    }
}

fn project(look: Look, scope: Option<EquipmentDomain>, form: Form, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    views::recorded(state)?;
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    let t = &state.table;
    let owners: Vec<&RowKey> = t.rows().iter().map(|r| &r.key).filter(|k| {
        let owner = k.as_str();
        !owner.contains('/') && (owner == tag || breakdown::tag_of(owner) == tag)
    }).collect();
    let owner = match owners.as_slice() {
        [] => return Err(views::not_recorded(format!("{NONE} {tag} at this hour"))),
        [one] => one.as_str(),
        _ => return Err(views::common::shared_tag()),
    };
    let (name_col, value_col, art_col, ic_col) = (t.column(NAME.key), t.column(VALUE), t.column(ART.key), t.column(IC.key));
    let names: HashMap<&str, String> = t.rows().iter().enumerate().filter_map(|(i, r)| text(t, i, name_col).map(|n| (r.key.as_str(), n))).collect();
    let cats = categories_of(state);
    let by_cause = options.choice(SPLIT_BY.name) == "cause";
    let by_units = options.choice(COUNT.name) == produced_view::UNITS;
    let mut groups: BTreeMap<(usize, String), Group> = BTreeMap::new();
    let mut first_seen = HashMap::new();
    let mut unpriced_units = Fixed::ZERO;
    let mut priced_bound = Bound::AtLeast;
    let mut missing = None;
    let prefix = format!("{owner}/");
    for (i, r) in t.rows().iter().enumerate() {
        let Some(rest) = r.key.as_str().strip_prefix(&prefix) else { continue };
        let Some(value) = value_col.and_then(|c| t.cell(i, c).value()) else { continue };
        let Some(units) = value.measured() else {
            let relevant = match rest {
                "sunk-ships" | "sunk-convoys" => scope == Some(EquipmentDomain::Naval),
                UNREAD_DESTRUCTION => scope != Some(EquipmentDomain::Naval)
                    && !(scope == Some(EquipmentDomain::Land) && options.choice(LAND_SOURCE.name) == "combat-log"),
                UNREAD_COMBAT_LOG => matches!(scope, None | Some(EquipmentDomain::Land)),
                _ => false,
            };
            if relevant {
                missing = value.reason().cloned();
            }
            continue;
        };
        if units.is_zero() {
            continue;
        }
        let parts: Vec<&str> = rest.split('/').collect();
        let (cause, ty, design, cat) = match parts.as_slice() {
            [cause, ty, design] => {
                let type_key = format!("{owner}/{cause}/{ty}");
                (*cause, *ty, *design, category_of(&cats, &[r.key.as_str().to_owned(), type_key]))
            }
            ["sunk-convoys"] => ("sunk-convoys", "convoy", "convoy", cats.get(r.key.as_str())),
            _ => continue,
        };
        let (order, key, name, art) = cat.cloned().unwrap_or_else(Cat::unknown).parts();
        let Some(domain) = domain_of(cause, &key) else {
            missing.get_or_insert_with(|| reason(UNKNOWN_BRANCH));
            continue;
        };
        if !scope.map_or(domain != EquipmentDomain::Naval, |wanted| domain == wanted) {
            continue;
        }
        let amount = if by_units {
            value.clone()
        } else {
            let ic = match ic_col {
                Some(c) => t.cell(i, c).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NONE))),
                None => Value::NotRecorded(reason(FORMED_WITHOUT_IC)),
            };
            if ic.measured().is_none() {
                unpriced_units = unpriced_units.checked_add(units).unwrap_or(unpriced_units);
            } else if matches!(ic, Value::Partial { bound: Bound::Partial, .. }) {
                priced_bound = Bound::Partial;
            }
            ic
        };
        let type_name = if cause == "sunk-convoys" { CONVOY } else { names.get(format!("{owner}/{cause}/{ty}").as_str()).map_or(ty, String::as_str) };
        let group = if by_cause {
            let next = first_seen.len();
            let at = *first_seen.entry(cause).or_insert(next);
            groups.entry((at, cause.to_owned())).or_insert_with(|| {
                let label = names.get(format!("{owner}/{cause}").as_str()).map_or(cause, String::as_str);
                let title = match label {
                    "In Combat" => "Losses In Combat".to_owned(),
                    "By Attrition" => "Losses By Attrition".to_owned(),
                    _ => label.to_owned(),
                };
                Group { who: Who::plain(label), title, lifted: false, types: BTreeMap::new() }
            })
        } else {
            let factory = if domain == EquipmentDomain::Naval { Factory::Dockyards } else { Factory::Military };
            let lifted = cat.is_some_and(Cat::lumps_types);
            let (key, name, art) = if lifted { (format!("{key}:{type_name}"), widget_data::Text::new(type_name).map_or(name, TextValue::Known), art_col.and_then(|c| t.cell(i, c).art()).cloned()) } else { (key, name, art) };
            groups.entry((order, child_key(factory.label(), &key))).or_insert_with(|| {
                let label = name.text().map_or(CATEGORY_NOT_RECORDED, |t| t.as_str());
                let title = format!("{label} Losses");
                let mut who = Who::unpainted(name);
                who.art = art;
                Group { who, title, lifted, types: BTreeMap::new() }
            })
        };
        let (_, designs) = group.types.entry(ty.to_owned()).or_insert_with(|| (type_name.to_owned(), Vec::new()));
        if let Some(part) = designs.iter_mut().find(|part| part.key == design) {
            part.value = Value::sum([&part.value, &amount]).unwrap_or_else(|_| Value::NotRecorded(reason(NONE)));
            if let Some(count) = &mut part.count {
                *count = Value::sum([&*count, value]).unwrap_or_else(|_| Value::NotRecorded(reason(NONE)));
            }
        } else {
            let mut who = if cause == "sunk-convoys" {
                Who::plain(CONVOY)
            } else {
                Who::unpainted(name_col.and_then(|c| t.cell(i, c).text()).cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(NONE))))
            };
            if let Some(Cell::Art(a)) = art_col.map(|c| t.cell(i, c)) {
                who.art = Some(a.clone());
            }
            let mut part = Part::new(design, who, amount);
            part.count = (!by_units).then(|| value.clone());
            designs.push(part);
        }
    }
    let parts: Vec<Part> = groups.into_iter().map(|((_, key), group)| group.into_part(key)).collect();
    let total = sum(&parts);
    let whole = if let Some(value) = total.measured() && !unpriced_units.is_zero() {
        let units = widget_data::fact::printed(&Value::known(unpriced_units), &Format::Integer).drawn;
        Value::partial(value, reason(&unpriced(&units)), priced_bound)
    } else if let Some(why) = missing && let Some(value) = total.exact() {
        if parts.is_empty() { Value::NotRecorded(why) } else { Value::partial(value, why, Bound::AtLeast) }
    } else {
        total
    };
    let look = if by_units { look.unit(UNITS) } else { look };
    let format = if by_units { Format::Integer } else { Format::Number(NumberFormat::new(0)) };
    let nothing = match scope {
        Some(EquipmentDomain::Air) => "No Air Equipment Losses",
        Some(EquipmentDomain::Land) => "No Land Equipment Losses",
        Some(EquipmentDomain::Naval) => "No Naval Equipment Losses",
        None => "No Equipment Losses",
    };
    let mut out = production_parts(format, whole, parts, nothing);
    out.count_label = (!by_units).then_some((UNITS, Some(AVERAGE_COST)));
    let hierarchy = if by_cause { "cause" } else { "branch" };
    let basis = format!("{tag}:{scope:?}:{}:{}", options.choice(LAND_SOURCE.name), options.choice(COUNT.name));
    breakdown::build(&look, &Setup { form, basis: &basis, hierarchy }, options, out, hour)
}

pub fn losses(form: Form, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    let scope = match options.choice(SCOPE.name) {
        "land" => Some(EquipmentDomain::Land),
        "air" => Some(EquipmentDomain::Air),
        _ => None,
    };
    project(EQUIPMENT, scope, form, options, state, hour)
}

fn air(form: Form, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    project(AIR, Some(EquipmentDomain::Air), form, options, state, hour)
}

fn naval(form: Form, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    project(NAVAL, Some(EquipmentDomain::Naval), form, options, state, hour)
}

macro_rules! forms {
    ($parts:ident, $ring:ident, $mosaic:ident, $kind:literal, $look:ident, $reads:ident, $project:ident, [$($option:ident),*]) => {
        pub static $parts: View = View {
            kind: $kind,
            view: "parts",
            title: $look.title,
            label: "Parts",
            family: Family::Breakdown,
            reads: $reads,
            options: &[COUNTRY, $($option,)* LABELS_ON_BAR],
            choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
            program: Program::Stamped(views::Stamped::Breakdown(|o, s, _, _, h| $project(Form::Parts, o, s, h))),
        };
        pub static $ring: View = View {
            view: "ring",
            label: "Ring",
            options: &[COUNTRY, $($option,)* LABELS_ON_RING, breakdown::SHOW_LEGEND, views::chart::HIDDEN],
            program: Program::Stamped(views::Stamped::Breakdown(|o, s, _, _, h| $project(Form::Ring, o, s, h))),
            ..$parts
        };
        pub static $mosaic: View = View {
            view: "mosaic",
            label: "Mosaic",
            options: &[COUNTRY, $($option,)* views::chart::LEGEND, views::chart::HIDDEN],
            program: Program::Stamped(views::Stamped::Breakdown(|o, s, _, _, h| $project(Form::Mosaic, o, s, h))),
            ..$parts
        };
    };
}

forms!(PARTS, RING, MOSAIC, "equipment-losses", EQUIPMENT, READS, losses, [SCOPE, COUNT, SPLIT_BY, LAND_SOURCE]);
forms!(AIR_PARTS, AIR_RING, AIR_MOSAIC, "air-equipment-losses", AIR, FIXED_READS, air, [SPLIT_BY]);
forms!(NAVAL_PARTS, NAVAL_RING, NAVAL_MOSAIC, "naval-equipment-losses", NAVAL, FIXED_READS, naval, [SPLIT_BY]);
