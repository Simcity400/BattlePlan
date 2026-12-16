use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::State;
use dataset::categories::{Category, Factory};
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{self, Breakdown, HOLDERS, LABELS, Labels, Lines, Look};
use views::table::{Shown as Col, TableLook};
use views::{Beside, Choices, Family, Gain, OptionKind, OptionSpec, Options, Param, Population, Program, Read, Side, Slice, Stepping, Unset, View};
use widget_models::bars::{BarsModel, Bind, Measure, Parts};
use widget_data::drill::Into;
use widget_data::frame::Total;
use widget_data::model::{Cell, Column, Paint, RowKey, Table, Valid};
use widget_data::{Direction, Drillable, Fixed, Format, HeldOption, NumberFormat, Text, TextValue, Value};
use widget_models::table::TableModel;
use widget_models::time_chart::TimeChartModel;

use crate::detail::produced::{PRODUCED_MODELS, TYPE_KEY};
use crate::produced::{ABSENT, AMOUNT, COUNT as COUNT_PARAM, MEASURE as MEASURE_PARAM, PRODUCED, REFITS as REFITS_PARAM};
use crate::produced_tree::{self, Counting, Level, Node, Produced, Purpose, Scope, shown};
use crate::produced_types::TYPES;

pub const IC: &str = "ic";
pub const UNITS: &str = "units";
pub const TOTAL: &str = "total";

pub const COUNT: OptionSpec = OptionSpec { name: "count", label: "Count", kind: OptionKind::Choice { choices: &[(IC, "IC"), (UNITS, "Units")], default: IC } };
pub const SHIPS_COUNT: OptionSpec = OptionSpec { name: "count", label: "Count", kind: OptionKind::Choice { choices: &[(IC, "IC"), (UNITS, "Ships")], default: IC } };
pub const CONVERSIONS: OptionSpec = OptionSpec { name: "conversions", label: "Count Conversions", kind: OptionKind::Toggle { default: true } };
pub const REFITS: OptionSpec = OptionSpec { name: "refits", label: "Count Refits", kind: OptionKind::Toggle { default: true } };
pub const PERIOD: OptionSpec = OptionSpec {
    name: "period",
    label: "Period",
    kind: OptionKind::Choice { choices: &[("day", "Per Day"), ("week", "Per Week"), ("month", "Per Month"), (TOTAL, "Since Recording Start")], default: TOTAL },
};
pub const SPLIT: OptionSpec = OptionSpec { name: "split", label: "Split Bars", kind: OptionKind::Toggle { default: true } };

pub const ONE_TYPE: &str = "One Equipment Type At A Time";
pub const ONE_SHIP_TYPE: &str = "One Ship Type At A Time";
pub const UNITS_APART: &str = "Units of different types aren’t added together.";
pub const SHIPS_APART: &str = "Ships of different types aren’t added together.";
pub const COUNT_IC: &str = "Count IC";
pub const NEW_ONLY: &str = "New Production Only";
pub const NEW_SHIPS_ONLY: &str = "New Ships Only";
pub const ALWAYS_BY_DESIGN: &str = "Always By Design";
pub const DRILL_PATH: &str = "@path";
pub const NOTHING_CONVERTS: &str = "Nothing Here Can Be Converted";
pub const NOTHING_REFITS: &str = "Nothing Here Can Be Refit";
pub const IC_WITH_CONVERSIONS: &str = "IC With Conversions Only";
pub const IC_WITH_REFITS: &str = "IC With Refits Only";
pub const SPLIT_CATEGORY: &str = "Not By Category For This Type";

const IC_UNIT: &str = "IC";

pub struct Widget {
    pub kind: &'static str,
    pub title: &'static str,
    pub factory: Factory,
    pub unit: &'static str,
    pub count: OptionSpec,
    pub purpose: OptionSpec,
    pub one_type: &'static str,
    pub apart: &'static str,
    pub new_only: &'static str,
    pub series_only: &'static str,
}

pub static EQUIPMENT: Widget = Widget { kind: "equipment-produced", title: "Equipment Produced", factory: Factory::Military, unit: "Units", count: COUNT, purpose: CONVERSIONS, one_type: ONE_TYPE, apart: UNITS_APART, new_only: NEW_ONLY, series_only: IC_WITH_CONVERSIONS };
pub static SHIPS: Widget = Widget { kind: "ships-produced", title: "Ships Produced", factory: Factory::Dockyards, unit: "Ships", count: SHIPS_COUNT, purpose: REFITS, one_type: ONE_SHIP_TYPE, apart: SHIPS_APART, new_only: NEW_SHIPS_ONLY, series_only: IC_WITH_REFITS };

pub fn widget(kind: &str) -> Option<&'static Widget> {
    [&EQUIPMENT, &SHIPS].into_iter().find(|w| w.kind == kind)
}

fn belongs(w: &'static Widget, options: &Options, beside: &Beside<'_>) -> &'static Widget {
    let Some(drill) = options.drill().filter(|d| d.root > 0) else { return w };
    let token = drill.path.first().and_then(|id| id.strip_prefix(produced_tree::TOKEN));
    let factory = token.and_then(|t| token_lookup(types_state(beside))(t)).and_then(|(_, category)| category).map(Category::factory);
    match factory {
        Some(Factory::Dockyards) if w.factory != Factory::Dockyards => &SHIPS,
        Some(Factory::Military) if w.factory != Factory::Military => &EQUIPMENT,
        _ => w,
    }
}

pub fn greyed(kind: &str, option: &str, choice: Option<&str>, chosen: &dyn Fn(&str) -> Option<String>) -> Option<&'static str> {
    let w = widget(kind)?;
    let path = chosen(DRILL_PATH).unwrap_or_default();
    let ids: Vec<&str> = path.split('/').filter(|id| !id.is_empty()).collect();
    let typed = ids.iter().any(|id| id.starts_with(produced_tree::TYPE) || id.starts_with(produced_tree::TOKEN));
    let converted = ids.iter().any(|id| id.strip_prefix(produced_tree::PURPOSE).is_some_and(|p| p != produced_tree::NEW));
    let designs = ids.iter().any(|id| id.starts_with(produced_tree::PURPOSE));
    let (count, period, split) = (option == w.count.name, option == PERIOD.name, option == SPLIT.name);
    match choice {
        Some(UNITS) if count && !typed => Some(w.one_type),
        Some(UNITS) if count && converted => Some(w.new_only),
        Some(p) if period && p != TOTAL && !typed => Some(w.one_type),
        Some(p) if period && p != TOTAL && designs => Some(ALWAYS_BY_DESIGN),
        Some(p) if period && p != TOTAL && (chosen(w.count.name).as_deref() == Some(UNITS) || chosen(w.purpose.name).as_deref() == Some("off")) => Some(w.series_only),
        None if split && designs => Some(ALWAYS_BY_DESIGN),
        _ => None,
    }
}

const PURPOSE_TOGGLE_EQ: Param = Param::Toggle { option: CONVERSIONS.name, on: "with", off: "without" };
const PURPOSE_TOGGLE_SHIPS: Param = Param::Toggle { option: REFITS.name, on: "with", off: "without" };
const SERIES_EQ: &[(&str, Param)] = &[(COUNT_PARAM.name, Param::Option("count")), (REFITS_PARAM.name, PURPOSE_TOGGLE_EQ), (MEASURE_PARAM.name, Param::Option("period"))];
const SERIES_SHIPS: &[(&str, Param)] = &[(COUNT_PARAM.name, Param::Option("count")), (REFITS_PARAM.name, PURPOSE_TOGGLE_SHIPS), (MEASURE_PARAM.name, Param::Option("period"))];
const MODELS: Read = Read { dataset: &PRODUCED_MODELS, params: &[] };
const TYPES_EQ: Read = Read { dataset: &TYPES, params: &[(REFITS_PARAM.name, PURPOSE_TOGGLE_EQ)] };
const TYPES_SHIPS: Read = Read { dataset: &TYPES, params: &[(REFITS_PARAM.name, PURPOSE_TOGGLE_SHIPS)] };
const READS_EQ: &[Read] = &[Read { dataset: &PRODUCED, params: SERIES_EQ }, MODELS, LABELS, TYPES_EQ];
const READS_SHIPS: &[Read] = &[Read { dataset: &PRODUCED, params: SERIES_SHIPS }, MODELS, LABELS, TYPES_SHIPS];
const LINES_EQ: &[Read] = &[Read { dataset: &PRODUCED, params: SERIES_EQ }, HOLDERS, TYPES_EQ, MODELS];
const LINES_SHIPS: &[Read] = &[Read { dataset: &PRODUCED, params: SERIES_SHIPS }, HOLDERS, TYPES_SHIPS, MODELS];

const RACE_EQ: &[OptionSpec] = &[COUNT, CONVERSIONS, PERIOD, SPLIT, TOP, FOLLOW, COUNTRIES, views::chart::legend_with(SPLIT.name), views::chart::HIDDEN];
const RACE_SHIPS: &[OptionSpec] = &[SHIPS_COUNT, REFITS, PERIOD, SPLIT, TOP, FOLLOW, COUNTRIES, views::chart::legend_with(SPLIT.name), views::chart::HIDDEN];
const MIX_SHOWN: OptionSpec = views::chart::show_as(views::chart::COUNT);
const MIX_EQ: &[OptionSpec] = &[COUNT, CONVERSIONS, PERIOD, TOP, FOLLOW, COUNTRIES, MIX_SHOWN, views::chart::MIX_CHART[1], views::chart::LEGEND, views::chart::HIDDEN];
const MIX_SHIPS: &[OptionSpec] = &[SHIPS_COUNT, REFITS, PERIOD, TOP, FOLLOW, COUNTRIES, MIX_SHOWN, views::chart::MIX_CHART[1], views::chart::LEGEND, views::chart::HIDDEN];
const TABLE_EQ: &[OptionSpec] = &[COUNT, CONVERSIONS, PERIOD, TOP, FOLLOW, COUNTRIES];
const TABLE_SHIPS: &[OptionSpec] = &[SHIPS_COUNT, REFITS, PERIOD, TOP, FOLLOW, COUNTRIES];
const LINES_CHART: [OptionSpec; 8] = [views::chart::WINDOW, views::chart::END_LABELS, views::chart::LOG, views::chart::AXIS, views::chart::AXIS_FROM, views::chart::AXIS_TO, views::chart::LINES_LEGEND, views::chart::HIDDEN];
pub static TYPE_CHOICES: Choices = Choices { dataset: &TYPES, key: crate::produced_types::TOKEN.key, label: dataset::NAME.key, art: Some(dataset::ART.key), group: Some(dataset::categories::CATEGORY.key), choose: "Choose An Equipment Type", find: "Find An Equipment Type", every: None, unset: Unset::Choose };
pub static SHIP_TYPE_CHOICES: Choices = Choices { choose: "Choose A Ship Type", find: "Find A Ship Type", ..TYPE_CHOICES };
pub const TYPE_OPTION: OptionSpec = OptionSpec { name: "type", label: "Equipment Type", kind: OptionKind::Row(&TYPE_CHOICES) };
pub const SHIP_TYPE_OPTION: OptionSpec = OptionSpec { name: "type", label: "Ship Type", kind: OptionKind::Row(&SHIP_TYPE_CHOICES) };
const LINES_OPTIONS_EQ: &[OptionSpec] = &[COUNT, CONVERSIONS, TYPE_OPTION, PERIOD, TOP, FOLLOW, COUNTRIES, LINES_CHART[0], LINES_CHART[1], LINES_CHART[2], LINES_CHART[3], LINES_CHART[4], LINES_CHART[5], LINES_CHART[6], LINES_CHART[7]];
const LINES_OPTIONS_SHIPS: &[OptionSpec] = &[SHIPS_COUNT, REFITS, SHIP_TYPE_OPTION, PERIOD, TOP, FOLLOW, COUNTRIES, LINES_CHART[0], LINES_CHART[1], LINES_CHART[2], LINES_CHART[3], LINES_CHART[4], LINES_CHART[5], LINES_CHART[6], LINES_CHART[7]];

fn types_state<'s>(beside: &Beside<'s>) -> Option<&'s State> {
    match beside.of(&TYPES) {
        Some(Side::Read(state)) if state.missing.is_none() => Some(state.as_ref()),
        _ => None,
    }
}

fn token_lookup<'s>(types: Option<&'s State>) -> impl Fn(&str) -> Option<(Arc<str>, Option<Category>)> + 's {
    move |token: &str| {
        let t = &types?.table;
        let row = t.position(&RowKey::new(format!("t#{token}")))?;
        let key = t.column(TYPE_KEY.key).and_then(|c| t.cell(row, c).text()).and_then(TextValue::text)?;
        let category = t.column(dataset::categories::CATEGORY_KEY.key).and_then(|c| t.cell(row, c).text()).and_then(TextValue::text).and_then(|k| Category::of_token(k.as_str()).ok());
        Some((Arc::from(key.as_str()), category))
    }
}

fn type_token(types: Option<&State>, key: &str, category: Category) -> Option<u32> {
    let t = &types?.table;
    let (tk, ck) = (t.column(TYPE_KEY.key)?, t.column(dataset::categories::CATEGORY_KEY.key));
    t.rows().iter().enumerate().find_map(|(row, r)| {
        let same = t.cell(row, tk).text().and_then(TextValue::text).is_some_and(|k| k.as_str() == key);
        let fits = ck.and_then(|c| t.cell(row, c).text()).and_then(TextValue::text).and_then(|k| Category::of_token(k.as_str()).ok()).is_none_or(|c| c == category || c.factory() == category.factory());
        (same && fits).then(|| r.key.as_str().strip_prefix("t#")?.parse().ok()).flatten()
    })
}

pub struct Read2<'p> {
    pub moved: Option<&'static str>,
    pub held: Vec<HeldOption>,
    pub nodes: Vec<Node>,
    pub trail: Vec<Into>,
    pub root: usize,
    pub counting: Counting,
    pub level: Level,
    pub unit: Arc<str>,
    pub world: Value,
    pub share: Option<Arc<str>>,
    pub produced: &'p Produced,
}

fn chosen_countries(options: &Options, produced: &Produced) -> Option<Vec<usize>> {
    let chosen = options.countries(COUNTRIES.name);
    if chosen.is_empty() {
        return None;
    }
    Some(produced.countries.iter().enumerate().filter(|(_, c)| chosen.iter().any(|t| c.key.split('#').next() == Some(&**t))).map(|(at, _)| at).collect())
}

fn percent(share: f64) -> String {
    let p = share * 100.0;
    if p >= 10.0 {
        widget_data::format::percent_text(format_args!("{p:.0}"))
    } else if p >= 1.0 {
        widget_data::format::percent_text((p * 10.0).round() / 10.0)
    } else if p > 0.0 {
        format!("<{}", widget_data::format::percent_text(1))
    } else {
        widget_data::format::percent_text(0)
    }
}

fn units_allowed(node: &Node) -> bool {
    matches!(node, Node::Kind(_) | Node::Purpose(_, Purpose::New))
}

pub fn read<'p>(w: &'static Widget, options: &Options, produced: &'p Produced, beside: &Beside<'_>) -> Result<Read2<'p>, views::Blocked> {
    let saved = w;
    let w = belongs(w, options, beside);
    let moved = (!std::ptr::eq(w, saved)).then_some(w.kind);
    let drill = options.drill();
    let path: Vec<Arc<str>> = drill.map(|d| d.path.clone()).unwrap_or_default();
    let root = drill.map_or(0, |d| d.root);
    let lookup = token_lookup(types_state(beside));
    let resolved = produced.resolve(w.factory, &path, &lookup);
    let steps = match resolved {
        Ok(steps) => steps,
        Err((at, steps)) if at >= root => steps,
        Err(_) => {
            let name = drill.and_then(|d| d.label.clone()).map_or_else(|| path.last().map_or_else(String::new, |id| id.to_string()), |l| l.to_string());
            return Err(views::common::drill_gone(&name));
        }
    };
    let nodes: Vec<Node> = steps.iter().map(|(n, _)| n.clone()).collect();
    let node = nodes.last().cloned().unwrap_or(Node::Top);
    let units = options.choice("count") == UNITS && units_allowed(&node);
    let counting = Counting { factory: w.factory, conversions: options.toggle_or(w.purpose.name, true), units };
    let scope = Scope { produced, counting, countries: chosen_countries(options, produced) };
    let kept = options.kept().cloned().unwrap_or_default();
    let level = scope.level(&nodes, &kept);
    let mut trail = Vec::new();
    for at in 1..steps.len() {
        trail.push(Into { ids: steps[at].1.clone(), name: Arc::from(shown(&produced.name_of(&steps[at].0, w.factory))), title: Arc::from(produced_tree::title_of(produced, &nodes[..=at], w.title)), view: None });
    }
    let root_nodes = {
        let mut ids = 0;
        steps.iter().take_while(|(_, i)| {
            ids += i.len();
            ids <= root
        }).count()
    };
    let every = Scope { produced, counting, countries: None };
    let world = every.whole(&node);
    let share = (!units && nodes.len() > root_nodes).then(|| {
        let base = every.whole(&nodes[root_nodes.saturating_sub(1)]);
        let (a, b) = (world.measured().map_or(0.0, Fixed::approx_f64), base.measured().map_or(0.0, Fixed::approx_f64));
        (b > 0.0).then(|| Arc::from(percent(a / b)))
    }).flatten();
    let unit = Arc::from(if units { w.unit } else { IC_UNIT });
    let held = if scope.reworks(&node) { Vec::new() } else { vec![HeldOption { option: Arc::from(w.purpose.name), why: Arc::from(if w.factory == Factory::Dockyards { NOTHING_REFITS } else { NOTHING_CONVERTS }) }] };
    Ok(Read2 { moved, held, nodes, trail, root: root_nodes, counting, level, unit, world, share, produced })
}

fn models_arc<'s>(beside: &Beside<'s>) -> Result<&'s Arc<State>, widget_data::missing::Missing> {
    match beside.of(&PRODUCED_MODELS) {
        Some(Side::Read(state)) => Ok(state),
        Some(Side::Without(why)) => Err(why.clone()),
        None => Err(PRODUCED_MODELS.name.into()),
    }
}

fn series_exact(types: Option<&State>, key: &str, category: Category) -> Option<u32> {
    let token = type_token(types, key, category)?;
    let own = token_lookup(types)(&token.to_string()).and_then(|(_, c)| c);
    own.is_none_or(|c| c == category).then_some(token)
}

fn periodic(r: &mut Read2<'_>, options: &Options, series: &State, beside: &Beside<'_>) {
    if options.choice(PERIOD.name) == TOTAL || r.counting.units || !r.counting.conversions {
        return;
    }
    let Node::Kind(k) = r.level.node else { return };
    let kind = &r.produced.kinds[k];
    let Some(token) = series_exact(types_state(beside), &kind.key, kind.category) else { return };
    let t = &series.table;
    let (Some(part), Some(amount)) = (t.column(series::PART), t.column(AMOUNT.key)) else { return };
    let mut rows = Vec::new();
    for row in t.rows().iter().filter(|row| row.cells[part].int().and_then(|p| u32::try_from(p).ok()) == Some(token)) {
        let holder = row.key.as_str().rsplit_once(':').map_or(row.key.as_str(), |(country, _)| country);
        let Some(country) = r.produced.countries.iter().position(|c| *c.key == *holder) else { continue };
        let value = row.cells[amount].value().cloned().unwrap_or_else(|| Value::NotRecorded(dataset::rows::reason(ABSENT)));
        let figures = produced_tree::Figures { total: value.clone(), units: value.clone(), new: value, conversions: Value::Zero, parts: Vec::new(), main_design: None };
        rows.push((country, figures));
    }
    let values: Vec<Value> = rows.iter().map(|(_, f)| f.total.clone()).collect();
    r.world = Value::sum(values.iter()).unwrap_or_else(|_| Value::NotRecorded(dataset::rows::reason(ABSENT)));
    r.level.rows = rows;
    r.level.parts.clear();
    r.share = None;
}

fn drillable(r: &Read2<'_>, keys: &[Arc<str>]) -> Drillable {
    let parts = r
        .level
        .parts
        .iter()
        .zip(keys)
        .filter_map(|(p, key)| {
            let title = p.title.clone()?;
            Some((Arc::clone(key), Into { ids: p.steps.clone(), name: Arc::from(shown(&p.name)), title: Arc::from(title), view: None }))
        })
        .collect();
    Drillable { trail: r.trail.clone(), parts, share: r.share.clone(), held: r.held.clone(), moved: r.moved.map(Arc::from) }
}

fn total(r: &Read2<'_>, hidden: impl Fn(usize) -> bool) -> Total {
    let gone = (0..r.level.parts.len()).filter(|&at| hidden(at));
    let left = gone.flat_map(|at| r.level.rows.iter().filter_map(move |(_, f)| f.parts.get(at))).try_fold(r.world.clone(), |acc, v| acc.difference(v));
    let value = left.unwrap_or_else(|_| Value::NotRecorded(dataset::rows::reason(ABSENT)));
    Total { value, format: Format::Integer, unit: Some(Arc::clone(&r.unit)), out: None }
}

const SHADES: [f32; 5] = [0.0, 0.5, 0.25, 0.7, 0.38];

fn shade(n: usize) -> f32 {
    let mut held: Vec<f32> = SHADES.to_vec();
    while held.len() <= n {
        let mut sorted = held.clone();
        sorted.sort_by(f32::total_cmp);
        let widest = sorted.windows(2).max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0]))).map_or(0.0, |w| (w[0] + w[1]) / 2.0);
        held.push(widest);
    }
    held[n]
}

fn part_paints(r: &Read2<'_>, country_paint: &dyn Fn(usize) -> Option<Paint>, kept: &widget_data::drill::Kept) -> (Vec<Option<Paint>>, Vec<(Arc<str>, u8)>) {
    let mut taken: Vec<u8> = r.level.parts.iter().filter(|p| p.owner.is_none()).filter_map(|p| kept.colour(&p.id)).collect();
    let mut colours: Vec<(Arc<str>, u8)> = Vec::new();
    let mut owned: Vec<(usize, usize)> = Vec::new();
    let paints = r
        .level
        .parts
        .iter()
        .map(|p| {
            if let Some(owner) = p.owner {
                let n = owned.iter().find(|(o, _)| *o == owner).map_or(0, |(_, n)| *n);
                match owned.iter_mut().find(|(o, _)| *o == owner) {
                    Some((_, k)) => *k += 1,
                    None => owned.push((owner, 1)),
                }
                return country_paint(owner).map(|paint| match paint {
                    Paint::Recorded(c) => Paint::Recorded(c.with_alpha(1.0 - shade(n))),
                    other => other,
                });
            }
            let slot = kept.colour(&p.id).unwrap_or_else(|| {
                let free = (0..=u8::MAX).find(|s| !taken.contains(s)).unwrap_or(0);
                taken.push(free);
                free
            });
            colours.push((Arc::clone(&p.id), slot));
            Some(Paint::Series(slot))
        })
        .collect();
    (paints, colours)
}

fn merged(before: &widget_data::drill::Kept, now: Vec<(Arc<str>, u8)>) -> Vec<(Arc<str>, u8)> {
    let earlier: Vec<(Arc<str>, u8)> = before.colours.iter().filter(|(id, _)| !now.iter().any(|(k, _)| k == id)).cloned().collect();
    let mut out = now;
    out.extend(earlier);
    out
}

fn labelled(labels: &Labels, produced: &Produced, country: usize) -> (TextValue, Option<Paint>, Option<widget_data::Art>) {
    let c = &produced.countries[country];
    let (name, paint, art) = labels.who(c.slot);
    let name = if name.text().is_some() { name } else { c.name.clone() };
    (name, paint, art)
}

fn country_table(r: &Read2<'_>, labels: &Labels, paints: &[Option<Paint>], keys: &[Arc<str>], value_of: impl Fn(&produced_tree::Figures) -> Value) -> Table {
    let mut columns = vec![
        Column::new(dataset::NAME.key, "Country"),
        Column::new(dataset::PAINT.key, "Paint"),
        Column::new(dataset::ART.key, "Flag"),
        Column::new(dataset::TAG.key, "Tag"),
        Column::new("value", &*r.unit).format(Format::Integer),
    ];
    for (n, (part, key)) in r.level.parts.iter().zip(keys).enumerate() {
        let paint = paints.get(n).copied().flatten();
        let label = match &part.group {
            Some(group) => format!("{group}: {}", shown(&part.name)),
            None => shown(&part.name),
        };
        let mut column = Column::new(&**key, label).format(Format::Integer);
        if let Some(p) = paint {
            column = column.paint(p);
        }
        columns.push(column);
    }
    let mut table = Table::new(columns);
    for (country, figures) in &r.level.rows {
        let c = &r.produced.countries[*country];
        let (name, paint, art) = labelled(labels, r.produced, *country);
        let tag = c.key.split('#').next().unwrap_or("");
        let mut cells = vec![
            Cell::Text(name),
            paint.map_or(Cell::Empty, Cell::Paint),
            art.map_or(Cell::Empty, Cell::Art),
            Text::new(tag).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t))),
            Cell::Value(value_of(figures)),
        ];
        cells.extend(figures.parts.iter().map(|v| Cell::Value(v.clone())));
        let _ = table.push(RowKey::new(c.key.to_string()), cells);
    }
    table
}

fn part_keys(r: &Read2<'_>) -> Vec<Arc<str>> {
    r.level.parts.iter().map(|p| Arc::from(format!("part:{}", p.id))).collect()
}

fn counted<'a>(r: &'a Read2<'_>) -> impl Fn(&produced_tree::Figures) -> Value + 'a {
    move |f| if r.counting.units { f.units.clone() } else { f.total.clone() }
}

fn designs(r: &Read2<'_>) -> bool {
    matches!(r.level.node, Node::Purpose(..))
}

fn with_drill(model: Valid<BarsModel>, r: &Read2<'_>, keys: &[Arc<str>]) -> Result<Valid<BarsModel>, views::Blocked> {
    let mut model = model.into_model();
    model.spec.0.drill = Some(drillable(r, keys));
    model.spec.0.total = Some(total(r, |at| widget_models::bars::parts::hidden(&model.spec.0.hidden, &model.spec.0.named_parts, &keys[at])));
    Valid::new(model).map_err(|e| e.to_string()).map_err(views::not_recorded)
}

fn bars(w: &'static Widget, mix: bool, options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    let produced = Produced::read_cached(models_arc(beside).map_err(views::not_recorded)?, hour).map_err(views::not_recorded)?;
    let mut r = read(w, options, &produced, beside)?;
    periodic(&mut r, options, state, beside);
    let labels = Labels::of(beside);
    let paint_of = |country: usize| labelled(&labels, &produced, country).1;
    let kept = options.kept().cloned().unwrap_or_default();
    let (paints, colours) = part_paints(&r, &paint_of, &kept);
    let opened: Vec<Arc<str>> = r.level.opened_id.iter().cloned().collect();
    let keys = part_keys(&r);
    let table = with_hover_facts(country_table(&r, &labels, &paints, &keys, counted(&r)), &r, w);
    let parts = Parts::Columns(keys.clone());
    let split = !r.level.parts.is_empty() && (designs(&r) || options.toggle_or(SPLIT.name, true) && !(r.counting.units && matches!(r.level.node, Node::Kind(_))));
    let bind = match (mix, split) {
        (true, _) => views::common::mixed(Bind::shares("value", parts), options),
        (false, true) => Bind { ranks: true, ..views::common::countries(Bind::new(Measure::RaceParts { value: Arc::from("value"), parts }), options) },
        (false, false) => Bind { ranks: true, ..views::common::countries(Bind::race("value"), options) },
    };
    let own_parts = designs(&r).then(|| r.level.parts.iter().zip(&keys).filter_map(|(p, key)| Some((Arc::clone(key), p.art.clone()?))).collect());
    let kept = widget_data::drill::Kept { opened, colours: merged(&kept, colours) };
    let facts = HOVER_FACTS.iter().filter(|key| table.column(key).is_some()).map(|key| Arc::from(*key)).collect();
    let secondary = (!mix && table.column(BESIDE).is_some()).then(|| (Some(Arc::from(SAID)), Some(Arc::from(BESIDE))));
    let (readout, readout_note) = secondary.unwrap_or_default();
    let bind = Bind { unit: Some(Arc::clone(&r.unit)), format: Some(Format::Integer), own_parts, kept: Some(kept), facts, readout, readout_note, ..bind };
    let Population { refused, unplaced, breakdown } = population.clone();
    let model = widget_models::bars::project_population(&views::common::followed(bind, options, beside), &table, &widget_models::bars::Population { refused, unplaced, breakdown }, hour).map_err(|e| e.to_string()).map_err(views::not_recorded)?;
    with_drill(model, &r, &keys)
}

const WORLD_SHARE: &str = "Share Of The World";
const AVERAGE_COST: &str = "Average Production Cost";
const HOVER_FACTS: [&str; 4] = ["share", "other", "per-unit", "main"];
const SAID: &str = "said";
const BESIDE: &str = "beside";

fn printed(value: &Value) -> Cell {
    Text::new(widget_data::fact::printed(value, &Format::Integer).drawn).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)))
}

fn with_hover_facts(table: Table, r: &Read2<'_>, w: &Widget) -> Table {
    let at_type = matches!(r.level.node, Node::Kind(_));
    let world = r.world.measured().map(Fixed::approx_f64).filter(|w| *w > 0.0);
    let mut columns = table.columns().to_vec();
    columns.push(Column::new("share", WORLD_SHARE));
    let other_unit = if r.counting.units { IC_UNIT } else { w.unit };
    if at_type {
        columns.extend([
            Column::new("other", other_unit).format(Format::Integer),
            Column::new("per-unit", AVERAGE_COST).format(Format::Number(NumberFormat::new(2))),
            Column::new("main", MAIN_DESIGN),
            Column::new(SAID, "Readout"),
            Column::new(BESIDE, "Readout Note"),
        ]);
    }
    let mut out = Table::new(columns);
    for (row, (_, f)) in table.rows().iter().zip(&r.level.rows) {
        let mut cells: Vec<Cell> = row.cells.to_vec();
        let mine = counted(r)(f).measured().map(Fixed::approx_f64);
        let share = world.zip(mine).and_then(|(world, mine)| Text::new(percent(mine / world)).ok());
        cells.push(share.map_or(Cell::Empty, |s| Cell::Text(TextValue::Known(s))));
        if at_type {
            let other = if r.counting.units { f.total.clone() } else { f.units.clone() };
            let beside = other.measured().and_then(|_| Text::new(format!("{} {other_unit}", widget_data::fact::printed(&other, &Format::Integer).drawn)).ok());
            cells.extend([
                Cell::Value(other),
                Cell::Value(per_unit(f)),
                f.main_design.map(|d| r.produced.designs[d].name.clone()).map_or(Cell::Empty, Cell::Text),
                printed(&counted(r)(f)),
                beside.map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t))),
            ]);
        }
        let _ = out.push(row.key.clone(), cells);
    }
    out
}

const ABOVE_TYPE: &[Col] = &[Col::Figure("value"), Col::Family("part:")];
const AT_TYPE: &[Col] = &[Col::Figure("value"), Col::Figure("other"), Col::Figure("per-unit"), Col::Figure("new"), Col::Figure("conversions"), Col::Text("main")];
const AT_DESIGNS: &[Col] = &[Col::Figure("value"), Col::Text("main")];
const LOOK_ABOVE: TableLook = TableLook { who: "Country", countries: true, shown: ABOVE_TYPE, sort: Some(("value", Direction::Descending)), ranked: true, absent: ABSENT, missing: "Produced models were not read", empty: "No Production", noun: None, words: &[], tones: &[], every_bar: false };
const LOOK_TYPE: TableLook = TableLook { shown: AT_TYPE, ..LOOK_ABOVE  };
const LOOK_DESIGNS: TableLook = TableLook { shown: AT_DESIGNS, ..LOOK_ABOVE  };
const LOOK_PERIOD: TableLook = TableLook { shown: &[Col::Figure("value")], ..LOOK_ABOVE  };
const PER_UNIT: &str = "IC Per Unit";
const PER_UNIT_DECIMALS: i128 = 100;
const MAIN_DESIGN: &str = "Main Design";

fn per_unit(f: &produced_tree::Figures) -> Value {
    let (Some(ic), Some(units)) = (f.new.measured(), f.units.measured()) else { return Value::NotRecorded(dataset::rows::reason(ABSENT)) };
    if units.is_zero() {
        return Value::Zero;
    }
    let scale = |s: u8| 10_i128.checked_pow(u32::from(s));
    let hundredths = scale(units.scale())
        .zip(scale(ic.scale()))
        .and_then(|(su, si)| ic.units().checked_mul(PER_UNIT_DECIMALS)?.checked_mul(su)?.checked_div(units.units().checked_mul(si)?));
    hundredths.and_then(|h| Fixed::new(h, 2).ok()).map_or_else(|| Value::NotRecorded(dataset::rows::reason(ABSENT)), Value::known)
}

fn table(w: &'static Widget, options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let produced = Produced::read_cached(models_arc(beside).map_err(views::not_recorded)?, hour).map_err(views::not_recorded)?;
    let mut r = read(w, options, &produced, beside)?;
    let w = belongs(w, options, beside);
    periodic(&mut r, options, state, beside);
    let at_type = matches!(r.level.node, Node::Kind(_));
    let keys = part_keys(&r);
    let labels = Labels::of(beside);
    let mut t = country_table(&r, &labels, &[], &keys, counted(&r));
    if at_type || designs(&r) {
        let factory = produced.factory_of(&r.level.node).unwrap_or(w.factory);
        let conv = Purpose::Conversions.name(factory);
        let new = Purpose::New.name(factory);
        let other_label = if r.counting.units { IC_UNIT } else { w.unit };
        let mut columns: Vec<Column> = t.columns().iter().filter(|c| !c.key.starts_with("part:")).cloned().collect();
        columns.extend([
            Column::new("other", other_label).format(Format::Integer),
            Column::new("per-unit", PER_UNIT).format(Format::Number(NumberFormat::new(2))),
            Column::new("new", new).format(Format::Integer),
            Column::new("conversions", conv).format(Format::Integer),
            Column::new("main", MAIN_DESIGN),
        ]);
        let mut out = Table::new(columns);
        for (row, (_, f)) in t.rows().iter().zip(&r.level.rows) {
            let mut cells: Vec<Cell> = row.cells.iter().take(5).cloned().collect();
            let main = f.main_design.map(|d| produced.designs[d].name.clone()).map_or(Cell::Empty, Cell::Text);
            cells.extend([
                Cell::Value(if r.counting.units { f.total.clone() } else { f.units.clone() }),
                Cell::Value(per_unit(f)),
                Cell::Value(f.new.clone()),
                Cell::Value(f.conversions.clone()),
                main,
            ]);
            let _ = out.push(row.key.clone(), cells);
        }
        t = out;
    }
    let look = if designs(&r) {
        &LOOK_DESIGNS
    } else if at_type && options.choice(PERIOD.name) != TOTAL {
        &LOOK_PERIOD
    } else if at_type {
        &LOOK_TYPE
    } else {
        &LOOK_ABOVE
    };
    let state = State::new(t);
    let model = views::table::table(look, options, &state, population, beside, hour)?;
    Valid::new(model.into_model().drilled(drillable(&r, &keys), total(&r, |_| false))).map_err(|e| e.to_string()).map_err(views::not_recorded)
}

fn lines_look(options: &Options, unit: &'static str) -> Look {
    match options.choice("count") == UNITS {
        true => Look { measure: unit, format: Format::Integer, decimals: AMOUNT.decimals, step: true, absent: ABSENT },
        false => Look { measure: IC_UNIT, format: Format::Integer, decimals: AMOUNT.decimals, step: true, absent: ABSENT },
    }
}

pub const TOTALS_UNKEPT: &str = "This recording was made before factory totals were kept for each country";

fn root_total(w: &Widget, options: &Options) -> Option<u32> {
    let root = options.drill().is_none_or(|d| d.path.is_empty());
    (root && options.choice("count") != UNITS && options.toggle_or(w.purpose.name, true)).then(|| crate::produced::factory_total(w.factory))
}

fn totals_kept(w: &Widget, options: &Options, slice: &Slice, hour: i32) -> Result<(), String> {
    if root_total(w, options).is_none() {
        return Ok(());
    }
    let Some(values) = slice.window.values_at(hour) else { return Ok(()) };
    let part = |key: &u64| *key as u32;
    let totals = values.keys().any(|key| [crate::produced::MILITARY_TOTAL, crate::produced::DOCKYARD_TOTAL].contains(&part(key)));
    let whole = values.keys().any(|key| part(key) == crate::produced::WHOLE);
    if whole && !totals { Err(TOTALS_UNKEPT.to_owned()) } else { Ok(()) }
}

fn lines_of(w: &Widget, options: &Options, beside: &Beside<'_>, hour: i32) -> Result<Lines, views::Blocked> {
    use views::{Ask, Blocked};
    use widget_data::body::{Action, Pick};
    let level = options.drill().and_then(|d| d.label.clone()).map_or_else(String::new, |label| label.to_string());
    let leave = |why: &str| Err(Blocked::Choose(Ask::titled(why).offering(views::common::leave(&level))));
    let purposed = |why: &str| Err(Blocked::Choose(Ask::titled(why).offering(Action::Pick(Pick::toggle(w.purpose.name, true, w.purpose.label)))));
    let units = options.choice("count") == UNITS;
    let counted = |label: &str, why: Option<&str>| {
        let ask = Ask::titled(label).offering(Action::Pick(Pick::new(w.count.name, IC, COUNT_IC)));
        let _ = why;
        Err(Blocked::Choose(ask))
    };
    let path = options.drill().map(|d| d.path.as_slice()).unwrap_or_default();
    let category = path.iter().find_map(|id| id.strip_prefix(produced_tree::CATEGORY)).and_then(|key| Category::of_token(key).ok());
    let typed = if w.factory == Factory::Dockyards { &SHIP_TYPE_CHOICES } else { &TYPE_CHOICES };
    let picked: Option<u32> = match options.row("type").filter(|_| path.is_empty() && !units && options.toggle_or(w.purpose.name, true)) {
        None => None,
        Some(chosen) => match token_lookup(types_state(beside))(chosen).filter(|(_, of)| of.is_none_or(|of| of.factory() == w.factory)).and_then(|_| chosen.parse().ok()) {
            Some(token) => Some(token),
            None => return Err(Blocked::Choose(Ask::titled(w.one_type).offering(Action::Choose(typed.choose)))),
        },
    };
    let token = match path.last().map(|id| &**id) {
        None if picked.is_some() => picked,
        None if root_total(w, options).is_some() => root_total(w, options),
        None if units => return counted(w.one_type, Some(w.apart)),
        None => return purposed(w.series_only),
        Some(id) if id.starts_with(produced_tree::PURPOSE) => return leave(ALWAYS_BY_DESIGN),
        Some(id) if (id.starts_with(produced_tree::TYPE) || id.starts_with(produced_tree::TOKEN)) && units => return counted(w.series_only, None),
        Some(id) if (id.starts_with(produced_tree::TYPE) || id.starts_with(produced_tree::TOKEN)) && !options.toggle_or(w.purpose.name, true) => return purposed(w.series_only),
        Some(id) if id.starts_with(produced_tree::TOKEN) => id.strip_prefix(produced_tree::TOKEN).and_then(|t| t.parse().ok()),
        Some(id) if id.starts_with(produced_tree::TYPE) => {
            let key = id.strip_prefix(produced_tree::TYPE).unwrap_or_default();
            let types = types_state(beside);
            match category {
                Some(category) if type_token(types, key, category).is_some() && series_exact(types, key, category).is_none() => return leave(SPLIT_CATEGORY),
                Some(category) => type_token(types, key, category),
                None => type_token(types, key, if w.factory == Factory::Dockyards { Category::CapitalShips } else { Category::Land }),
            }
        }
        _ if units => return counted(w.one_type, Some(w.apart)),
        _ => match (category, options.row("type")) {
            (Some(category), Some(chosen)) if token_lookup(types_state(beside))(chosen).is_some_and(|(_, of)| of.is_none_or(|of| of == category)) => chosen.parse().ok(),
            _ => return Err(Blocked::Choose(Ask::titled(w.one_type).offering(Action::Choose(typed.choose)))),
        },
    };
    let label = options.drill().and_then(|d| d.label.clone()).map_or_else(String::new, |l| l.to_string());
    token.map(|token| Lines::part(options, beside, token).broken_down(designs_of(beside, token, hour))).ok_or_else(|| views::common::drill_gone(&label))
}

pub const UNNAMED_DESIGN: &str = "Unnamed Design";

fn designs_of(beside: &Beside<'_>, token: u32, hour: i32) -> Breakdown {
    let mut breakdown = Breakdown { from: crate::produced_designs::DESIGN, format: Format::Integer, decimals: AMOUNT.decimals, names: BTreeMap::new() };
    let Some((key, _)) = token_lookup(types_state(beside))(&token.to_string()) else { return breakdown };
    let Some(Side::Read(models)) = beside.of(&PRODUCED_MODELS) else { return breakdown };
    let Ok(produced) = Produced::read(models, hour) else { return breakdown };
    let mut named: BTreeMap<u32, &str> = BTreeMap::new();
    for design in &produced.designs {
        let kind = &produced.kinds[design.kind];
        if *kind.key != *key {
            continue;
        }
        let Some(part) = crate::produced_designs::design_part(design.variant) else { continue };
        named.entry(part).or_insert_with(|| design.name.text().map_or(UNNAMED_DESIGN, Text::as_str));
    }
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for (part, name) in named {
        let n = seen.entry(name).or_default();
        *n += 1;
        breakdown.names.insert(part, Arc::from(if *n == 1 { name.to_owned() } else { format!("{name} ({n})") }));
    }
    breakdown
}

fn project_lines(w: &'static Widget, options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    let to = belongs(w, options, beside);
    totals_kept(to, options, slice, hour).map_err(views::not_recorded)?;
    let model = series::chart(&lines_look(options, to.unit), &lines_of(to, options, beside, hour)?, slice, hour)?;
    if std::ptr::eq(to, w) {
        return Ok(model);
    }
    let mut model = model.into_model();
    model.spec.0.moved = Some(Arc::from(to.kind));
    Valid::new(model).map_err(|e| e.to_string()).map_err(views::not_recorded)
}

fn step_lines(w: &'static Widget, options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let to = belongs(w, options, beside);
    totals_kept(to, options, slice, hour).map_err(views::not_recorded)?;
    series::step(&lines_look(options, to.unit), &lines_of(to, options, beside, hour)?, slice, model, gains, hour)
}

fn race_eq(o: &Options, s: &State, p: &Population, b: &Beside<'_>, h: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    bars(&EQUIPMENT, false, o, s, p, b, h)
}
fn race_ships(o: &Options, s: &State, p: &Population, b: &Beside<'_>, h: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    bars(&SHIPS, false, o, s, p, b, h)
}
fn mix_eq(o: &Options, s: &State, p: &Population, b: &Beside<'_>, h: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    bars(&EQUIPMENT, true, o, s, p, b, h)
}
fn mix_ships(o: &Options, s: &State, p: &Population, b: &Beside<'_>, h: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    bars(&SHIPS, true, o, s, p, b, h)
}
fn table_eq(o: &Options, s: &State, p: &Population, b: &Beside<'_>, h: i32) -> Result<Valid<TableModel>, views::Blocked> {
    table(&EQUIPMENT, o, s, p, b, h)
}
fn table_ships(o: &Options, s: &State, p: &Population, b: &Beside<'_>, h: i32) -> Result<Valid<TableModel>, views::Blocked> {
    table(&SHIPS, o, s, p, b, h)
}
fn lines_eq(o: &Options, s: &Slice, b: &Beside<'_>, h: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    project_lines(&EQUIPMENT, o, s, b, h)
}
fn lines_ships(o: &Options, s: &Slice, b: &Beside<'_>, h: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    project_lines(&SHIPS, o, s, b, h)
}
fn step_eq(o: &Options, s: &Slice, b: &Beside<'_>, m: &mut Valid<TimeChartModel>, g: &[(i32, Gain)], h: i32) -> Result<(), views::Blocked> {
    step_lines(&EQUIPMENT, o, s, b, m, g, h)
}
fn step_ships(o: &Options, s: &Slice, b: &Beside<'_>, m: &mut Valid<TimeChartModel>, g: &[(i32, Gain)], h: i32) -> Result<(), views::Blocked> {
    step_lines(&SHIPS, o, s, b, m, g, h)
}

pub static RACE: View = View { kind: "equipment-produced", view: "race", title: "Equipment Produced", group: "Economy", label: "Race", family: Family::Bars, reads: READS_EQ, options: RACE_EQ, choose: None, program: Program::BarsAt(race_eq) };
pub static LINES: View = View {
    kind: "equipment-produced",
    view: "lines",
    title: "Equipment Produced",
    group: "Economy",
    label: "Lines",
    family: Family::TimeChart,
    reads: LINES_EQ,
    options: LINES_OPTIONS_EQ,
    choose: None,
    program: Program::TimeChart(Stepping { project: lines_eq, step: step_eq, trailing: views::chart::trailing }),
};
pub static MIX: View = View { kind: "equipment-produced", view: "mix", title: "Equipment Produced", group: "Economy", label: "Mix", family: Family::Bars, reads: READS_EQ, options: MIX_EQ, choose: None, program: Program::BarsAt(mix_eq) };
pub static TABLE: View = View { kind: "equipment-produced", view: "table", title: "Equipment Produced", group: "Economy", label: "Table", family: Family::Table, reads: READS_EQ, options: TABLE_EQ, choose: None, program: Program::Table(table_eq) };

pub static SHIPS_RACE: View = View { kind: "ships-produced", view: "race", title: "Ships Produced", group: "Economy", label: "Race", family: Family::Bars, reads: READS_SHIPS, options: RACE_SHIPS, choose: None, program: Program::BarsAt(race_ships) };
pub static SHIPS_LINES: View = View {
    kind: "ships-produced",
    view: "lines",
    title: "Ships Produced",
    group: "Economy",
    label: "Lines",
    family: Family::TimeChart,
    reads: LINES_SHIPS,
    options: LINES_OPTIONS_SHIPS,
    choose: None,
    program: Program::TimeChart(Stepping { project: lines_ships, step: step_ships, trailing: views::chart::trailing }),
};
pub static SHIPS_MIX: View = View { kind: "ships-produced", view: "mix", title: "Ships Produced", group: "Economy", label: "Mix", family: Family::Bars, reads: READS_SHIPS, options: MIX_SHIPS, choose: None, program: Program::BarsAt(mix_ships) };
pub static SHIPS_TABLE: View = View { kind: "ships-produced", view: "table", title: "Ships Produced", group: "Economy", label: "Table", family: Family::Table, reads: READS_SHIPS, options: TABLE_SHIPS, choose: None, program: Program::Table(table_ships) };

#[cfg(test)]
mod tests {
    #[test]
    fn every_design_of_a_country_takes_its_own_shade() {
        let shades: Vec<f32> = (0..64).map(super::shade).collect();
        assert_eq!(shades[..5], super::SHADES, "the first five keep the shades they had");
        for (at, shade) in shades.iter().enumerate() {
            assert!(shades[..at].iter().all(|earlier| (earlier - shade).abs() > f32::EPSILON), "design {at} takes a shade no earlier design of its country holds: {shades:?}");
            assert!((0.0..=0.7).contains(shade), "within the span the first five cover");
        }
    }
}
