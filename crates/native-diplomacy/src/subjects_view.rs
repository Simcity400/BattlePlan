use std::collections::{BTreeMap, BTreeSet};

use dataset::stream_replay::Run;
use views::common::COUNTRIES;
use views::series::{HOLDERS, Holding, Labels};
use views::{Beside, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Side, Slice, Stepping, View, history};
use widget_data::model::{Paint, Valid};
use widget_data::value::Direction;
use widget_data::date::format_day;
use widget_data::{Art, Text, TextValue};
use widget_models::timeline::{Since, TimelineBuilder, TimelineDelta, TimelineModel, Until};

use crate::autonomy_tiers::{self, AUTONOMY_TIERS};
use crate::subjects::{self, SUBJECTS, overlord, subject};

pub const ORDER: OptionSpec = OptionSpec {
    name: "order",
    label: "Overlords",
    kind: OptionKind::Choice { choices: &[("first", "First Subject"), ("subjects", "Most Subjects"), ("name", "Name")], default: "first" },
};
pub(crate) const ORDER_SUBJECTS: OptionSpec =
    OptionSpec { name: "subjects", label: "Subjects", kind: OptionKind::Choice { choices: &[("since", "Date Became Subject"), ("name", "Name")], default: "since" } };
pub(crate) const FORMER: OptionSpec = OptionSpec { name: "ended", label: "Former Subjects", kind: OptionKind::Toggle { default: true } };
pub(crate) const LEVEL_NAMES: OptionSpec = OptionSpec { name: "names", label: "Level Names In Bars", kind: OptionKind::Toggle { default: true } };

pub const LEVEL: &str = "Level";
pub const STATUS: &str = "Status";
pub(crate) const LEVEL_UNNAMED: &str = "No name for this autonomy level at this hour";

const NO_HOLDERS: &str = "This timeline reads no holder history (world.holders), so it cannot filter by country.";
const UNREASONED: &str = "The recording gives no reason.";

struct Who {
    key: String,
    country: Option<usize>,
    name: TextValue,
    paint: Option<Paint>,
    art: Option<Art>,
}

fn who(labels: &Labels, slot: u64, hour: i32) -> Who {
    let data = |paint: Option<Paint>| paint.filter(|p| !matches!(p, Paint::Role(_)));
    match labels.tenancy().map(|t| (t, t.at(slot, hour))) {
        Some((t, Holding::One(country))) => {
            let (name, paint, art) = labels.country_who(country);
            Who { key: format!("c:{}", t.id(country)), country: Some(country), name, paint: data(paint), art }
        }
        Some(_) => {
            let (name, paint, art) = labels.who_at(slot, hour);
            Who { key: format!("s:{slot}"), country: None, name, paint: data(paint), art }
        }
        None => {
            let (name, paint, art) = labels.who(slot);
            Who { key: format!("s:{slot}"), country: None, name, paint: data(paint), art }
        }
    }
}

struct Subject {
    who: Who,
    since: i32,
    ongoing: bool,
    runs: Vec<Run>,
}

struct Levels<'a> {
    table: Option<&'a widget_data::model::Table>,
    why: Option<widget_data::missing::Missing>,
}

impl Levels<'_> {
    fn of<'a>(beside: &Beside<'a>) -> Levels<'a> {
        match beside.of(&AUTONOMY_TIERS) {
            Some(Side::Read(state)) => Levels { table: Some(&state.table), why: state.missing.clone() },
            Some(Side::Without(why)) => Levels { table: None, why: Some(why.clone()) },
            None => Levels { table: None, why: None },
        }
    }

    fn name(&self, part: u32) -> TextValue {
        match part {
            autonomy_tiers::NONE => return TextValue::NotApplicable(dataset::rows::reason(crate::autonomy::NO_AUTONOMY_ROW)),
            autonomy_tiers::UNREAD => return TextValue::NotRecorded(dataset::rows::reason(crate::autonomy::NO_TIER)),
            _ => {}
        }
        let found = self.table.and_then(|t| Some(t.cell(t.position(&autonomy_tiers::row_key(part))?, t.column(dataset::NAME.key)?).text()?.clone()));
        found.unwrap_or_else(|| TextValue::NotRecorded(dataset::rows::reason(self.why.as_ref().map_or(LEVEL_UNNAMED, |why| why.as_str()))))
    }

    fn paint(&self, part: u32) -> Option<Paint> {
        let t = self.table?;
        t.cell(t.position(&autonomy_tiers::row_key(part))?, t.column(dataset::PAINT.key)?).paint()
    }
}

fn status(levels: &Levels<'_>, runs: &[Run], hour: i32) -> TextValue {
    let Some(last) = runs.iter().max_by_key(|run| (run.end.is_none(), run.end, run.start)) else { return TextValue::NotRecorded(dataset::rows::reason(UNREASONED)) };
    let text = match last.end {
        None => {
            let since = subjects::since(last.id);
            let since = (since > 0).then(|| format!("Since {}", format_day(since)));
            let level = levels.name(subjects::level(last.id));
            match (level.text(), since) {
                (Some(level), Some(since)) => format!("{} \u{b7} {since}", level.as_str()),
                (Some(level), None) => level.as_str().to_owned(),
                (None, Some(since)) => since,
                (None, None) => return level,
            }
        }
        Some(end) if last.unseen => format!("Last Recorded {}", format_day(end.min(hour))),
        Some(end) => format!("Ended {}", format_day(end)),
    };
    TextValue::Known(Text::new(text).expect("a dated status"))
}

struct Overlord {
    who: Who,
    first: i32,
    subjects: Vec<Subject>,
    count: usize,
    former: usize,
}

fn chosen(options: &Options, beside: &Beside<'_>, labels: &Labels) -> Result<Option<BTreeSet<usize>>, widget_data::missing::Missing> {
    let selected = options.countries(COUNTRIES.name);
    if selected.is_empty() {
        return Ok(None);
    }
    match beside.of(HOLDERS.dataset) {
        None => return Err(NO_HOLDERS.into()),
        Some(Side::Without(why)) => return Err(why.clone()),
        Some(Side::Read(state)) if state.missing.is_some() => return Err(state.missing.clone().unwrap_or_else(|| UNREASONED.into())),
        Some(Side::Read(_)) => {}
    }
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS)?;
    Ok(Some(selected.iter().flat_map(|tag| tenancy.countries(tag).iter().copied()).collect()))
}

fn overlords(options: &Options, labels: &Labels, chosen: Option<&BTreeSet<usize>>, runs: Vec<Run>) -> Vec<Overlord> {
    let mut by_lord: BTreeMap<String, (Who, i32, BTreeMap<String, Subject>)> = BTreeMap::new();
    for run in runs {
        let lord = who(labels, overlord(run.key), run.start);
        let held = who(labels, subject(run.key), run.start);
        let entry = by_lord.entry(lord.key.clone()).or_insert_with(|| (lord, run.start, BTreeMap::new()));
        entry.1 = entry.1.min(run.start);
        let sub = entry.2.entry(held.key.clone()).or_insert_with(|| Subject { who: held, since: run.start, ongoing: false, runs: Vec::new() });
        sub.since = sub.since.min(run.start);
        sub.ongoing |= run.end.is_none();
        sub.runs.push(run);
    }
    let former = options.toggle(FORMER.name);
    let by_name = options.choice(ORDER_SUBJECTS.name) == "name";
    let mut shown: Vec<Overlord> = Vec::new();
    for (lord, first, subjects) in by_lord.into_values() {
        let involved = chosen.is_none_or(|c| lord.country.into_iter().chain(subjects.values().filter_map(|s| s.who.country)).any(|x| c.contains(&x)));
        let count = subjects.values().filter(|s| s.ongoing).count();
        let mut subjects: Vec<Subject> = subjects.into_values().filter(|s| former || s.ongoing).collect();
        let ended = subjects.iter().filter(|s| !s.ongoing).count();
        if !involved || subjects.is_empty() {
            continue;
        }
        let name = |a: &Subject, b: &Subject| a.who.name.compare(&b.who.name, Direction::Ascending);
        if by_name {
            subjects.sort_by(|a, b| name(a, b).then_with(|| a.who.key.cmp(&b.who.key)));
        } else {
            subjects.sort_by(|a, b| a.since.cmp(&b.since).then_with(|| name(a, b)).then_with(|| a.who.key.cmp(&b.who.key)));
        }
        shown.push(Overlord { who: lord, first, subjects, count, former: ended });
    }
    let first_subject = |a: &Overlord, b: &Overlord| a.first.cmp(&b.first).then_with(|| a.who.key.cmp(&b.who.key));
    match options.choice(ORDER.name) {
        "name" => shown.sort_by(|a, b| a.who.name.compare(&b.who.name, Direction::Ascending).then_with(|| a.who.key.cmp(&b.who.key))),
        "subjects" => shown.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| first_subject(a, b))),
        _ => shown.sort_by(first_subject),
    }
    shown
}

fn count_text(count: usize, former: usize) -> TextValue {
    let text = match (count, former > 0) {
        (0, false) => "No subjects".to_owned(),
        (0, true) => "No current subjects".to_owned(),
        (n, false) => widget_data::format::counted(n, "subject", "subjects"),
        (n, true) => widget_data::format::counted(n, "current subject", "current subjects"),
    };
    let text = if former > 0 { format!("{text} \u{b7} {former} former") } else { text };
    TextValue::Known(Text::new(text).expect("a fixed count"))
}

pub fn timeline(options: &Options, beside: &Beside<'_>, slice: &Slice, hour: i32) -> Result<Valid<TimelineModel>, views::Blocked> {
    let (runs, gaps, hour) = history::runs(slice, hour).map_err(views::not_recorded)?;
    let labels = Labels::of(beside);
    let levels = Levels::of(beside);
    let named = options.toggle(LEVEL_NAMES.name);
    let chosen = chosen(options, beside, &labels).map_err(views::not_recorded)?;
    let mut b = TimelineBuilder::new(hour, slice.window.first);
    for g in gaps {
        b.gap(g.first, g.last, g.kind, g.reason);
    }
    for lord in overlords(options, &labels, chosen.as_ref(), runs) {
        let group = format!("o:{}", lord.who.key);
        let mut g = b.group(&group, lord.who.name).sub(count_text(lord.count, lord.former)).opens(true);
        if let Some(paint) = lord.who.paint {
            g = g.swatch(paint);
        }
        if let Some(art) = lord.who.art {
            g.flag(art);
        }
        for held in lord.subjects {
            let lane = format!("{group}:{}", held.who.key);
            let said = status(&levels, &held.runs, hour);
            let mut l = b.lane(&lane, held.who.name.clone()).within(&group).sub(said.clone());
            if let Some(paint) = held.who.paint {
                l = l.swatch(paint);
            }
            if let Some(art) = held.who.art {
                l.flag(art);
            }
            for run in held.runs {
                let end = run.end.map(|e| e.max(run.start));
                let id = format!("{}@{}#{}", run.key, run.start, run.id);
                let r = if end == Some(run.start) { b.event(&lane, &id, run.start) } else { b.run(&lane, &id, run.start, end) };
                let part = subjects::level(run.id);
                let level = levels.name(part);
                let r = r.since(if run.held_before { Since::HeldBefore } else { Since::Seen }).until(if run.unseen { Until::Unseen } else { Until::Seen });
                let r = if named && level.text().is_some() { r.label(level) } else { r.fact(LEVEL, level) };
                let r = r.fact(STATUS, said.clone());
                if let Some(paint) = levels.paint(part) {
                    r.paint(paint);
                }
            }
        }
    }
    b.build().map_err(views::not_built)
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, views::Blocked> {
    timeline(options, beside, slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let target = hour.min(slice.through).max(slice.window.first);
    let base = model.hour;
    let quiet = target >= base
        && !model.spec.0.gaps.last().is_some_and(|g| g.last.is_none())
        && !Labels::of(beside).tenancy().is_some_and(|t| t.changes_in(base, target))
        && gains.iter().filter(|(h, _)| *h > base && *h <= target).all(|(_, gain)| matches!(gain, Gain::History { records, .. } if records.is_empty()));
    if quiet {
        return (model.apply(&TimelineDelta { hour: (target != base).then_some(target), ..TimelineDelta::default() }).map_err(|e| e.to_string())).map_err(views::not_recorded);
    }
    *model = timeline(options, beside, slice, target)?;
    Ok(())
}

pub static DEFAULT: View = View {
    kind: "subjects",
    view: "default",
    title: "Subjects",
    label: "Timeline",
    family: Family::Timeline,
    reads: &[Read { dataset: &SUBJECTS, params: &[] }, HOLDERS, Read { dataset: &AUTONOMY_TIERS, params: &[] }],
    options: &[COUNTRIES, ORDER, ORDER_SUBJECTS, FORMER, LEVEL_NAMES],
    choose: None,
    program: Program::Timeline(Stepping { project, step, trailing: |_| None }),
};
