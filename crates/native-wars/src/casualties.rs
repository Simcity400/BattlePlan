use std::collections::HashSet;

use dataset::rows::reason;
use dataset::{ART, NAME, PAINT, State, TAG};
use game_model::casualties::{LabelEntry, disambiguate_labels, taken_total};
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_models::bars::{BarsBuilder, BarsModel, Head, RatioTone, Who};
use widget_data::date::format_day;
use widget_data::model::{Cell, Paint, RowKey, Table, Valid};
use widget_data::value::{Direction, Place, compare_shown, keep_places, ranks_zero};
use widget_data::{Fixed, Format, Text, TextValue, Value};

use crate::casualty_totals::{CASUALTY_TOTALS, DEALT, LAST_HOUR, NOT_SUMMED, TAKEN, UNKNOWN, UNKNOWN_NOT_RECORDED};

pub const INCLUDE_UNKNOWN: OptionSpec = OptionSpec {
    name: "includeUnknown",
    label: "Include Casualties From Unknown Attackers",
    kind: OptionKind::Toggle { default: false },
};

pub const OPTIONS: &[OptionSpec] = &[INCLUDE_UNKNOWN, TOP, FOLLOW, COUNTRIES];
pub const BUTTERFLY_OPTIONS: &[OptionSpec] = &[INCLUDE_UNKNOWN, TOP, FOLLOW, COUNTRIES, views::chart::RATIO];
pub const COUNTRY_HEAD: &str = "Country";
const READS: &[Read] = &[Read { dataset: &CASUALTY_TOTALS, params: &[] }];
const NO_ROW: &str = "The recording holds no reading for this country at this hour.";
const NO_NAME: &str = "This recording does not hold this name";
const LOWER_BOUND: &str = "known only as a lower bound";

fn whole(cell: &Cell) -> Option<i32> {
    cell.value().and_then(Value::measured).and_then(|f| i32::try_from(f.trunc()).ok())
}

fn value_of(cell: &Cell, fallback: &str) -> Value {
    cell.value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(fallback)))
}

fn combine_taken(taken: &Value, unknown: &Value, include_unknown: bool) -> Value {
    if !include_unknown {
        return taken.clone();
    }
    if matches!(taken, Value::NotRecorded(_) | Value::NotApplicable(_) | Value::Pending(_)) {
        return taken.clone();
    }
    if matches!(unknown, Value::NotRecorded(_) | Value::NotApplicable(_) | Value::Pending(_)) {
        return unknown.clone();
    }
    let t = taken.measured().and_then(|f| i64::try_from(f.trunc()).ok());
    let u = unknown.measured().and_then(|f| i64::try_from(f.trunc()).ok());
    let Some(sum) = taken_total(t, u, true) else {
        return Value::NotRecorded(reason(UNKNOWN_NOT_RECORDED));
    };
    let fixed = Fixed::integer(sum);
    match taken {
        Value::Partial { reason: why, bound, .. } => Value::partial(fixed, why.clone(), *bound),
        _ => Value::known(fixed),
    }
}

struct Entry {
    key: RowKey,
    tag: Option<String>,
    base_name: TextValue,
    paint: Option<Paint>,
    art: Option<widget_data::Art>,
    last_hour: Option<i32>,
    taken: Value,
    dealt: Value,
    rank: Value,
}

fn matches_country(key: &str, tag: Option<&str>, want: &str) -> bool {
    if key == want {
        return true;
    }
    if want.contains('#') {
        return key.split_once('@').is_some_and(|(base, _)| base == want);
    }
    key.split_once('#').is_some_and(|(base, _)| base == want) || tag.is_some_and(|t| t.split_once('#').map_or(t, |(base, _)| base) == want)
}

fn base_name_str(text: &TextValue, key: &RowKey) -> String {
    text.text().map_or_else(|| key.as_str().to_owned(), |t| t.as_str().to_owned())
}

fn with_label(original: &TextValue, shown: String) -> TextValue {
    let Ok(text) = Text::new(shown) else { return original.clone() };
    match original {
        TextValue::Known(_) => TextValue::Known(text),
        TextValue::Partial { reason: why, bound, .. } => TextValue::Partial { text, reason: why.clone(), bound: *bound },
        other => other.clone(),
    }
}

fn incomplete(n: usize, why: &str) -> String {
    if n == 1 { format!("The ranking is incomplete: 1 contender is {why}.") } else { format!("The ranking is incomplete: {n} contenders are {why}.") }
}

impl Entry {
    fn shown(&self, butterfly: bool) -> impl Iterator<Item = &Value> {
        std::iter::once(&self.rank).chain(butterfly.then_some(&self.taken))
    }
}

fn open_lower_bounds(entries: &[Entry]) -> usize {
    let mut top: Option<(Fixed, usize)> = None;
    for m in entries.iter().filter_map(|e| e.rank.measured()) {
        top = match top {
            Some((t, n)) if m < t => Some((t, n)),
            Some((t, n)) if m == t => Some((t, n + 1)),
            _ => Some((m, 1)),
        };
    }
    let open = |m: Fixed| top.is_some_and(|(t, n)| m < t || n > 1);
    entries
        .iter()
        .filter(|e| e.rank.kind() == widget_data::ValueKind::AtLeast)
        .filter(|e| e.rank.measured().is_some_and(open))
        .count()
}

fn read_entries(table: &Table, include_unknown: bool, by_dealt: bool) -> Result<Vec<Entry>, String> {
    let col = |key: &str| table.column(key).ok_or_else(|| format!("wars.casualty-totals holds no {key} column"));
    let (taken_col, dealt_col, unknown_col) = (col(TAKEN.key)?, col(DEALT.key)?, col(UNKNOWN.key)?);
    let (name_col, paint_col, art_col, tag_col, last_col) = (table.column(NAME.key), table.column(PAINT.key), table.column(ART.key), table.column(TAG.key), table.column(LAST_HOUR.key));
    let mut entries = Vec::with_capacity(table.len());
    for (i, row) in table.rows().iter().enumerate() {
        let base_name = name_col.and_then(|c| table.cell(i, c).text().cloned()).unwrap_or_else(|| TextValue::NotRecorded(reason(NO_NAME)));
        let paint = paint_col.and_then(|c| table.cell(i, c).paint());
        let art = art_col.and_then(|c| table.cell(i, c).art().cloned());
        let tag = tag_col.and_then(|c| table.cell(i, c).text()).and_then(TextValue::text).map(|t| t.as_str().to_owned());
        let last_hour = last_col.and_then(|c| whole(table.cell(i, c)));
        let raw_taken = value_of(table.cell(i, taken_col), NOT_SUMMED);
        let raw_unknown = value_of(table.cell(i, unknown_col), UNKNOWN_NOT_RECORDED);
        let taken = combine_taken(&raw_taken, &raw_unknown, include_unknown);
        let dealt = value_of(table.cell(i, dealt_col), NOT_SUMMED);
        let rank = if by_dealt { dealt.clone() } else { raw_taken };
        entries.push(Entry { key: row.key.clone(), tag, base_name, paint, art, last_hour, taken, dealt, rank });
    }
    Ok(entries)
}

fn pick_follow(entries: &[Entry], want: &str) -> Option<RowKey> {
    let mut matches: Vec<&Entry> = entries.iter().filter(|e| matches_country(e.key.as_str(), e.tag.as_deref(), want)).collect();
    if matches.is_empty() {
        return None;
    }
    matches.sort_by(|a, b| a.last_hour.is_some().cmp(&b.last_hour.is_some()).then_with(|| b.last_hour.cmp(&a.last_hour)).then_with(|| a.key.cmp(&b.key)));
    Some(matches[0].key.clone())
}

fn project(butterfly: bool, options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let include_unknown = options.toggle(INCLUDE_UNKNOWN.name);
    let all = read_entries(&state.table, include_unknown, butterfly).map_err(views::not_recorded)?;
    let chosen = options.countries(COUNTRIES.name);
    let follow_opt = options.country(FOLLOW.name);
    let mut selected: Vec<Entry> = Vec::new();
    let mut followed_key: Option<RowKey> = None;
    if !chosen.is_empty() {
        let mut seen: HashSet<RowKey> = HashSet::new();
        for want in chosen {
            let mut found = false;
            for entry in &all {
                if matches_country(entry.key.as_str(), entry.tag.as_deref(), want) && seen.insert(entry.key.clone()) {
                    selected.push(Entry {
                        key: entry.key.clone(),
                        tag: entry.tag.clone(),
                        base_name: entry.base_name.clone(),
                        paint: entry.paint,
                        art: entry.art.clone(),
                        last_hour: entry.last_hour,
                        taken: entry.taken.clone(),
                        dealt: entry.dealt.clone(),
                        rank: entry.rank.clone(),
                    });
                    found = true;
                }
            }
            if !found && seen.insert(RowKey::from(&**want)) {
                let missing = Value::NotRecorded(reason(NO_ROW));
                selected.push(Entry {
                    key: RowKey::from(&**want),
                    tag: Some(want.to_string()),
                    base_name: TextValue::from_option(Some(&**want), reason(NO_ROW)),
                    paint: None,
                    art: None,
                    last_hour: None,
                    taken: missing.clone(),
                    dealt: missing.clone(),
                    rank: missing,
                });
            }
        }
        if let Some(want) = follow_opt {
            followed_key = pick_follow(&selected, want).or_else(|| pick_follow(&all, want));
            if let Some(key) = &followed_key
                && seen.insert(key.clone())
                && let Some(entry) = all.iter().find(|e| &e.key == key)
            {
                selected.push(Entry {
                    key: entry.key.clone(),
                    tag: entry.tag.clone(),
                    base_name: entry.base_name.clone(),
                    paint: entry.paint,
                    art: entry.art.clone(),
                    last_hour: entry.last_hour,
                    taken: entry.taken.clone(),
                    dealt: entry.dealt.clone(),
                    rank: entry.rank.clone(),
                });
            }
        }
    } else {
        selected = all;
        if let Some(want) = follow_opt {
            followed_key = pick_follow(&selected, want);
        }
    }

    let mut unranked: Option<String> = match (&population.refused, population.unplaced) {
        (Some(why), _) => Some(why.as_str().to_owned()),
        (None, 0) => None,
        (None, n) => Some(incomplete(usize::try_from(n).unwrap_or(usize::MAX), "not placed")),
    };
    if unranked.is_none() {
        let missing = selected.iter().filter(|e| matches!(e.rank, Value::NotRecorded(_) | Value::Pending(_))).count();
        if missing > 0 {
            unranked = Some(incomplete(missing, "not recorded"));
        }
    }
    if unranked.is_none() {
        let open = open_lower_bounds(&selected);
        if open > 0 {
            unranked = Some(incomplete(open, LOWER_BOUND));
        }
    }

    selected.sort_by(|a, b| {
        let name_a = base_name_str(&a.base_name, &a.key);
        let name_b = base_name_str(&b.base_name, &b.key);
        compare_shown((a.shown(butterfly), &name_a, &a.key), (b.shown(butterfly), &name_b, &b.key), Direction::Descending)
    });

    let everyone_zero = selected.iter().all(|e| e.shown(butterfly).all(Value::is_zero));
    let mut nothing = None;
    if chosen.is_empty() && options.count(TOP.name).is_some() && !everyone_zero && !ranks_zero(Direction::Descending, selected.iter().map(|e| &e.rank)) {
        nothing = keep_places(&mut selected, widget_data::body::NOTHING_RANKED, |e| followed_key.as_ref() == Some(&e.key), |e| Place::of(e.shown(butterfly)));
    }

    if chosen.is_empty()
        && let Some(limit) = options.count(TOP.name).map(|n| n as usize)
        && limit > 0
        && limit < selected.len()
    {
        let extra = followed_key
            .as_ref()
            .and_then(|key| selected.iter().position(|e| &e.key == key))
            .filter(|&pos| pos >= limit)
            .map(|pos| selected.remove(pos));
        selected.truncate(limit);
        if let Some(entry) = extra {
            selected.push(entry);
        }
    }

    let bases: Vec<String> = selected.iter().map(|e| base_name_str(&e.base_name, &e.key)).collect();
    let dates: Vec<Option<String>> = selected.iter().map(|e| e.last_hour.map(format_day)).collect();
    let ordinals: Vec<String> = (1..=selected.len()).map(|n| n.to_string()).collect();
    let label_entries: Vec<LabelEntry<'_>> = (0..selected.len()).map(|i| LabelEntry { label: bases[i].as_str(), departed_date: dates[i].as_deref(), fallback_suffix: ordinals[i].as_str() }).collect();
    let labels = disambiguate_labels(&label_entries);

    let mut b = if butterfly {
        let mut b = BarsBuilder::butterfly(hour, TAKEN.label, DEALT.label, Format::Integer);
        b.name_header(COUNTRY_HEAD);
        if options.toggle(views::chart::RATIO.name) {
            b.ratio(RatioTone::HigherIsBetter, views::chart::RATIO_DECIMALS);
        }
        b.ordered_by(Head::Right);
        match options.count(TOP.name).filter(|_| chosen.is_empty()) {
            Some(n) => b.foot(&widget_models::bars::top_by(n, DEALT.label)),
            None => b.foot(&widget_models::bars::chosen_by(DEALT.label)),
        };
        b
    } else {
        BarsBuilder::race(hour, TAKEN.label, Format::Integer)
    };
    b.unit("Casualties");
    if let Some(why) = &unranked {
        b.unranked(why);
    }
    if !butterfly {
        if !include_unknown {
            b.sorted(Direction::Descending);
        }
        b.ranked();
    }
    if let Some(key) = &followed_key {
        b.follow(key.as_str());
    }
    b.emphasis(options.emphasis());
    if let Some(nothing) = nothing {
        b.empty_state(nothing);
    }
    for (entry, label) in selected.into_iter().zip(labels) {
        let name = with_label(&entry.base_name, label);
        let who = match entry.paint {
            Some(paint) => Who::new(name, paint),
            None => Who::unpainted(name),
        };
        let who = match entry.art {
            Some(art) => who.art(art),
            None => who,
        };
        let row = if butterfly {
            b.sides_row(entry.key.as_str(), who, entry.taken, entry.dealt)
        } else {
            b.row(entry.key.as_str(), who, entry.taken)
        };
        let country_tag = entry.tag.as_deref().unwrap_or_else(|| entry.key.as_str());
        row.country(country_tag.split_once('#').map_or(country_tag, |(base, _)| base));
    }
    b.build().map_err(views::not_built)
}

fn project_butterfly(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    project(true, options, state, population, beside, hour)
}

fn project_race(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    project(false, options, state, population, beside, hour)
}

pub static BUTTERFLY: View = View {
    kind: "casualties",
    view: "butterfly",
    title: "Casualties",
    group: "Army",
    label: "Butterfly",
    family: Family::Bars,
    reads: READS,
    options: BUTTERFLY_OPTIONS,
    choose: None,
    program: Program::BarsAt(project_butterfly),
};

pub static RACE: View = View {
    kind: "casualties",
    view: "race",
    title: "Casualties",
    group: "Army",
    label: "Race",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::BarsAt(project_race),
};
