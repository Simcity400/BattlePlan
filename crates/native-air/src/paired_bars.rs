use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dataset::State;
use dataset::rows::reason;
use dataset::{ART, NAME, PAINT};
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::{Beside, Options, Population};
use widget_models::bars::{BarsBuilder, BarsModel, Head, RatioTone, Who};
use widget_data::model::{Cell, RowKey, Table, Valid};
use widget_data::body::{Empty, NOTHING_RANKED};
use widget_data::value::{Direction, Place, compare_shown, keep_places, ranks_zero};
use widget_data::{Fixed, Format, TextValue, Value, ValueKind};

const NOT_A_VALUE: &str = "This figure was not recorded";
const NO_NAME: &str = "This recording does not hold this name";
const LOWER_BOUND: &str = "known only as a lower bound";
pub const COUNTRY_HEAD: &str = "Country";

pub(crate) struct PairedSpec {
    pub left_col: &'static str,
    pub right_col: &'static str,
    pub rank_col: &'static str,
    pub left_label: &'static str,
    pub right_label: &'static str,
    pub unit: &'static str,
    pub format: Format,
    pub ratio: Option<RatioTone>,
    pub no_row: &'static str,
}

#[derive(Clone)]
enum Pick {
    Row(usize),
    Missing { key: RowKey, value: Value },
}

struct Chosen {
    picks: Vec<Pick>,
    followed: Option<RowKey>,
}

fn incomplete(n: usize, why: &str) -> String {
    if n == 1 {
        format!("The ranking is incomplete: 1 contender is {why}.")
    } else {
        format!("The ranking is incomplete: {n} contenders are {why}.")
    }
}

fn holders(table: &Table, key: &RowKey, qualified: &mut Option<HashMap<Arc<str>, Vec<usize>>>) -> Vec<usize> {
    if let Some(at) = table.position(key) {
        return vec![at];
    }
    let index = qualified.get_or_insert_with(|| {
        let mut index: HashMap<Arc<str>, Vec<usize>> = HashMap::new();
        for (i, row) in table.rows().iter().enumerate() {
            if let Some((tag, _)) = row.key.as_str().split_once('#') {
                index.entry(Arc::from(tag)).or_default().push(i);
            }
        }
        index
    });
    index.get(key.as_str()).cloned().unwrap_or_default()
}

fn ambiguous(table: &Table, key: &RowKey, held: &[usize]) -> Value {
    let names: Vec<&str> = held.iter().map(|&i| table.rows()[i].key.as_str()).collect();
    Value::NotApplicable(reason(&format!(
        "{} is held by {} countries at this hour ({}); choose one of them.",
        key.as_str(),
        held.len(),
        names.join(", ")
    )))
}

fn choose(options: &Options, table: &Table, no_row: &str) -> Chosen {
    let only = options.countries(COUNTRIES.name);
    let follow_key = options.country(FOLLOW.name).map(RowKey::from);
    let only_keys: Vec<RowKey> = only.iter().map(|tag| RowKey::new(Arc::clone(tag))).collect();
    let mut seen: HashSet<&RowKey> = HashSet::new();
    let requested: Vec<&RowKey> = only_keys.iter().chain(follow_key.as_ref()).filter(|key| seen.insert(*key)).collect();
    let mut qualified = None;
    let mut rows: Vec<usize> = Vec::new();
    let mut missing: Vec<Pick> = Vec::new();
    let mut followed = None;
    for key in requested {
        let held = holders(table, key, &mut qualified);
        let resolved = match held.as_slice() {
            [one] => {
                rows.push(*one);
                table.rows()[*one].key.clone()
            }
            [] => {
                missing.push(Pick::Missing { key: key.clone(), value: Value::NotRecorded(reason(no_row)) });
                key.clone()
            }
            many => {
                missing.push(Pick::Missing { key: key.clone(), value: ambiguous(table, key, many) });
                key.clone()
            }
        };
        if follow_key.as_ref() == Some(key) {
            followed = Some(resolved);
        }
    }
    let mut picks: Vec<Pick> = if only_keys.is_empty() {
        (0..table.len()).map(Pick::Row).collect()
    } else {
        rows.sort_unstable();
        rows.dedup();
        rows.into_iter().map(Pick::Row).collect()
    };
    picks.extend(missing);
    Chosen { picks, followed }
}

fn value_of(cell: &Cell) -> Value {
    cell.value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NOT_A_VALUE)))
}

fn who(table: &Table, row: usize, name: Option<usize>, paint: Option<usize>, art: Option<usize>) -> Who {
    let name = name.and_then(|c| table.cell(row, c).text().cloned()).unwrap_or_else(|| TextValue::NotRecorded(reason(NO_NAME)));
    let who = match paint.and_then(|c| table.cell(row, c).paint()) {
        Some(paint) => Who::new(name, paint),
        None => Who::unpainted(name),
    };
    match art.and_then(|c| table.cell(row, c).art().cloned()) {
        Some(art) => who.art(art),
        None => who,
    }
}

fn absent_who(key: &RowKey, no_row: &str) -> Who {
    Who::unpainted(TextValue::from_option(Some(key.as_str()), reason(no_row)))
}

fn key_of<'a>(table: &'a Table, pick: &'a Pick) -> &'a RowKey {
    match pick {
        Pick::Row(i) => &table.rows()[*i].key,
        Pick::Missing { key, .. } => key,
    }
}

fn measure_of<'a>(table: &'a Table, col: usize, fallback: &'a Value, pick: &'a Pick) -> &'a Value {
    match pick {
        Pick::Row(i) => table.cell(*i, col).value().unwrap_or(fallback),
        Pick::Missing { value, .. } => value,
    }
}

fn name_of<'a>(table: &'a Table, name: Option<usize>, pick: &'a Pick) -> &'a str {
    match pick {
        Pick::Row(i) => name.and_then(|c| table.cell(*i, c).text()).and_then(TextValue::text).map_or("", |t| t.as_str()),
        Pick::Missing { key, .. } => key.as_str(),
    }
}

fn sides<'a>(table: &'a Table, cols: [usize; 2], fallback: &'a Value, pick: &'a Pick) -> [&'a Value; 2] {
    cols.map(|col| measure_of(table, col, fallback, pick))
}

fn order(options: &Options, table: &Table, cols @ [rank_col, _]: [usize; 2], name: Option<usize>, chosen: Chosen) -> (Vec<Pick>, Option<Empty>) {
    let fallback = Value::NotApplicable(reason(NOT_A_VALUE));
    let cmp = |a: &Pick, b: &Pick| compare_shown((sides(table, cols, &fallback, a), name_of(table, name, a), key_of(table, a)), (sides(table, cols, &fallback, b), name_of(table, name, b), key_of(table, b)), Direction::Descending);
    let Chosen { mut picks, followed } = chosen;
    let top = if options.countries(COUNTRIES.name).is_empty() { options.count(TOP.name) } else { None };
    let mut empty = None;
    if top.is_some() && !ranks_zero(Direction::Descending, picks.iter().map(|p| measure_of(table, rank_col, &fallback, p))) {
        empty = keep_places(&mut picks, NOTHING_RANKED, |p| followed.as_ref() == Some(key_of(table, p)), |p| Place::of(sides(table, cols, &fallback, p)));
    }
    let Some(top) = top.map(|t| t as usize).filter(|&t| t > 0 && t < picks.len()) else {
        picks.sort_by(cmp);
        return (picks, empty);
    };
    let followed = followed.and_then(|f| picks.iter().find(|p| *key_of(table, p) == f).cloned());
    picks.select_nth_unstable_by(top - 1, cmp);
    let (head, _) = picks.split_at_mut(top);
    head.sort_by(cmp);
    picks.truncate(top);
    if let Some(f) = followed.filter(|f| !picks.iter().any(|p| key_of(table, p) == key_of(table, f))) {
        picks.push(f);
    }
    (picks, None)
}

fn unread(table: &Table, col: usize, picks: &[Pick]) -> usize {
    picks
        .iter()
        .filter(|p| match p {
            Pick::Row(i) => table.cell(*i, col).value().is_none_or(|v| matches!(v, Value::NotRecorded(_) | Value::Pending(_))),
            Pick::Missing { value, .. } => matches!(value, Value::NotRecorded(_) | Value::Pending(_)),
        })
        .count()
}

fn lower_bounds(table: &Table, col: usize, picks: &[Pick]) -> usize {
    let mut top: Option<(Fixed, usize)> = None;
    for pick in picks {
        let Pick::Row(i) = pick else { continue };
        let Some(m) = table.cell(*i, col).value().and_then(Value::measured) else { continue };
        top = match top {
            Some((t, n)) if m < t => Some((t, n)),
            Some((t, n)) if m == t => Some((t, n + 1)),
            _ => Some((m, 1)),
        };
    }
    let open = |m: Fixed| top.is_some_and(|(t, n)| m < t || n > 1);
    picks
        .iter()
        .filter_map(|pick| match pick {
            Pick::Row(i) => table.cell(*i, col).value(),
            Pick::Missing { .. } => None,
        })
        .filter(|v| v.kind() == ValueKind::AtLeast && v.measured().is_some_and(open))
        .count()
}

pub(crate) fn project(spec: &PairedSpec, options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let table = &state.table;
    let col = |key: &str| table.column(key).ok_or_else(|| format!("the dataset holds no column {key:?}"));
    let (l, r, rank) = (col(spec.left_col).map_err(views::not_recorded)?, col(spec.right_col).map_err(views::not_recorded)?, col(spec.rank_col).map_err(views::not_recorded)?);
    let (name, paint, art) = (table.column(NAME.key), table.column(PAINT.key), table.column(ART.key));

    let chosen = choose(options, table, spec.no_row);
    let follow = chosen.followed.clone();

    let mut unranked: Option<String> = match (&population.refused, population.unplaced) {
        (Some(why), _) => Some(why.as_str().to_owned()),
        (None, 0) => None,
        (None, n) => Some(incomplete(usize::try_from(n).unwrap_or(usize::MAX), "not placed")),
    };
    if unranked.is_none() {
        let missing = unread(table, rank, &chosen.picks);
        if missing > 0 {
            unranked = Some(incomplete(missing, "not recorded"));
        }
    }
    if unranked.is_none() {
        let open = lower_bounds(table, rank, &chosen.picks);
        if open > 0 {
            unranked = Some(incomplete(open, LOWER_BOUND));
        }
    }

    let other = if rank == l { r } else { l };
    let (picks, nothing) = order(options, table, [rank, other], name, chosen);

    let mut builder = BarsBuilder::butterfly(hour, spec.left_label, spec.right_label, spec.format.clone());
    builder.name_header(COUNTRY_HEAD);
    if let Some(tone) = spec.ratio.filter(|_| options.toggle(views::chart::RATIO.name)) {
        builder.ratio(tone, views::chart::RATIO_DECIMALS);
    }
    let rank_label = match spec.rank_col {
        c if c == spec.left_col => {
            builder.ordered_by(Head::Left);
            Some(spec.left_label)
        }
        c if c == spec.right_col => {
            builder.ordered_by(Head::Right);
            Some(spec.right_label)
        }
        _ => None,
    };
    if let Some(label) = rank_label {
        let foot = match options.count(TOP.name).filter(|_| options.countries(COUNTRIES.name).is_empty()) {
            Some(n) => {
                builder.counted_of(n, n);
                widget_models::bars::top_by(n, label)
            }
            None => widget_models::bars::chosen_by(label),
        };
        builder.foot(&format!("{foot} \u{b7} {}", spec.unit));
    }
    builder.unit(spec.unit);
    if let Some(why) = &unranked {
        builder.unranked(why);
    }
    if let Some(followed) = &follow {
        builder.follow(followed.as_str());
    }
    builder.emphasis(options.emphasis());
    if let Some(nothing) = nothing {
        builder.empty_state(nothing);
    }

    let followed_who = views::common::followed_who(options, beside);
    for pick in picks {
        match pick {
            Pick::Row(i) => {
                let row = &table.rows()[i];
                let mut country = who(table, i, name, paint, art);
                country.paint = widget_data::series::country_paint(options.country_colours(), row.key.as_str()).or(country.paint);
                builder.sides_row(row.key.as_str(), country, value_of(&row.cells[l]), value_of(&row.cells[r]));
            }
            Pick::Missing { key, value } => {
                let who = followed_who.clone().filter(|_| follow.as_ref() == Some(&key)).unwrap_or_else(|| absent_who(&key, spec.no_row));
                builder.sides_row(key.as_str(), who, value.clone(), value);
            }
        }
    }

    builder.build().map_err(views::not_built)
}
