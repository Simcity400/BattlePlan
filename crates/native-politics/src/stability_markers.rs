use std::collections::BTreeSet;
use std::sync::Arc;

use dataset::Descriptor;
use dataset::stream::Record;
use dataset::stream_replay::Run;
use views::series::{self, Labels, MarkerEntry, MarkerSet};
use views::{Beside, Gain, Options, Side, Slice, WindowSide};
use widget_data::model::{Cell, Darkness, Paint, RowKey};
use dataset::factions::{FACTION_HISTORY, FACTION_NAMES};
use widget_data::{ColourRole, Text, TextValue};

use crate::focus::{self, FOCUS};
use crate::idea_timelines::{self, Names};
use crate::ideas::{self, IDEAS, NAMES};

pub const READS: [views::Read; 7] = [
    views::Read { dataset: &IDEAS, params: &[] },
    views::Read { dataset: &FACTION_HISTORY, params: &[] },
    views::Read { dataset: &NAMES, params: &[] },
    views::Read { dataset: &FOCUS, params: &[] },
    views::Read { dataset: &FACTION_NAMES, params: &[] },
    views::Read { dataset: &crate::parties::PARTIES, params: &[] },
    views::Read { dataset: &crate::government_changes::GOVERNMENT_CHANGES, params: &[] },
];

pub const ENEMY_CAPITULATION: &str = "Enemy capitulation markers: which countries were at war with the country is held only for the recording client's own wars (wars.participants), so no dataset gives every war's sides";
pub const WARS: &str = "War started and capitulation markers: the event feed (politics.feed), which reads every war relation and capitulation, is not in this recording format, and wars.participants and wars.war-labels hold only the recording client's own wars";
pub const REFUSED: [&str; 2] = [ENEMY_CAPITULATION, WARS];

pub const LAW_ADOPTED: &str = "Law adopted";
pub const ADVISOR_APPOINTED: &str = "Advisor appointed";
pub const FOCUS_COMPLETED: &str = "Focus completed";
pub const FACTION_FOUNDED: &str = "Faction founded";
pub const FACTION_JOINED: &str = "Joined faction";
pub const FACTION_LEFT: &str = "Left faction";

const RESTEPPED: &str = "A stability marker's source changed for the chosen country, so the chart is projected again";
const UNREASONED: &str = "The recording gives no reason.";
const LEADER: i64 = 1;

struct Chosen {
    tag: Arc<str>,
    stints: Vec<(u64, i32, i32)>,
    labels: Labels,
}

impl Chosen {
    fn of(options: &Options, beside: &Beside<'_>, first: i32, hour: i32) -> Option<Chosen> {
        let tag = series::single_country_tag(options)?;
        let labels = Labels::of(beside);
        let tenancy = labels.tenancy()?;
        let [country] = tenancy.countries(tag) else { return None };
        let stints = tenancy.stints(*country, first, hour.max(first));
        Some(Chosen { tag: Arc::from(tag), stints, labels })
    }

    fn holds(&self, slot: u64, at: i32) -> bool {
        self.stints.iter().any(|&(held, a, z)| held == slot && a <= at && at <= z)
    }

    fn slots(&self) -> BTreeSet<u64> {
        self.stints.iter().map(|&(slot, ..)| slot).collect()
    }

    fn faction_markers(&self, runs: &[Run], beside: &Beside<'_>, first: i32, hour: i32, out: &mut Vec<MarkerEntry>, gaps: &mut Vec<Band>) {
        let names = match beside.of(&FACTION_NAMES) {
            None => None,
            Some(Side::Without(why)) => {
                gaps.push(whole(first, why));
                None
            }
            Some(Side::Read(state)) => match &state.missing {
                Some(why) => {
                    gaps.push(whole(first, why));
                    None
                }
                None => Some(state),
            },
        };
        let named = |lane: u64, at: i32| -> TextValue {
            let Some(state) = names else { return TextValue::NotRecorded(reason(UNREASONED)) };
            let table = &state.table;
            let faction = format!("faction#{lane}");
            let (Some(name), since) = (table.column(dataset::NAME.key), table.column(dataset::factions::SINCE.key)) else { return TextValue::NotRecorded(reason(UNREASONED)) };
            let prefix = format!("{faction}/at/");
            let dated = (0..table.len())
                .filter(|&row| table.rows()[row].key.as_str().starts_with(&prefix))
                .filter_map(|row| Some((since.and_then(|c| series::int_cell(table.cell(row, c)))?, row)))
                .filter(|&(from, _)| from <= i64::from(at))
                .max();
            let row = dated.map(|(_, row)| row).or_else(|| table.position(&RowKey::new(faction)));
            row.and_then(|row| table.cell(row, name).text().cloned()).unwrap_or_else(|| TextValue::NotRecorded(reason(UNREASONED)))
        };
        let follows = |run: &Run| runs.iter().any(|other| other.key == run.key && other.lane == run.lane && other.end.is_some_and(|end| end.saturating_add(1) == run.start) && !other.unseen);
        let followed = |run: &Run, end: i32| runs.iter().any(|other| other.key == run.key && other.lane == run.lane && other.start == end.saturating_add(1));
        for run in runs.iter().filter(|run| self.holds(run.key, run.start.max(first))) {
            if !run.held_before && run.start >= first && run.start <= hour && !follows(run) {
                let founded = run.id == LEADER && runs.iter().filter(|other| other.lane == run.lane).all(|other| other.start >= run.start && !other.held_before);
                let (prefix, detail) = if founded { ("Founded ", FACTION_FOUNDED) } else { ("Joined ", FACTION_JOINED) };
                out.push(MarkerEntry { key: format!("faction:{}@{}#{}", run.key, run.start, run.lane), hour: run.start, title: titled(prefix, &named(run.lane, run.start)), detail: Some(known(detail)), art: None, paint: Some(Paint::Role(ColourRole::Positive)) });
            }
            if let Some(end) = run.end.filter(|&end| !run.unseen && end.saturating_add(1) <= hour && end >= first && !followed(run, end)) {
                let at = end.saturating_add(1);
                out.push(MarkerEntry { key: format!("faction-left:{}@{}#{}", run.key, at, run.lane), hour: at, title: titled("Left ", &named(run.lane, end)), detail: Some(known(FACTION_LEFT)), art: None, paint: Some(Paint::Role(ColourRole::Warning)) });
            }
        }
    }

    fn idea_markers(&self, runs: &[Run], names: &Names<'_>, first: i32, hour: i32, out: &mut Vec<MarkerEntry>) {
        for run in runs.iter().filter(|run| !run.held_before && run.start >= first && run.start <= hour && self.holds(run.lane, run.start)) {
            let idea = ideas::run_idea(run.key);
            let character = ideas::advisor_character_id(run.id);
            let kind = names.text(&self.tag, idea, character, ideas::KIND_AT);
            let (prefix, detail) = match kind.text().map(Text::as_str) {
                Some(ideas::LAW) => ("Law: ", LAW_ADOPTED),
                Some(ideas::ADVISOR) => ("Advisor: ", ADVISOR_APPOINTED),
                _ => continue,
            };
            let name = names.text(&self.tag, idea, character, ideas::NAME_AT);
            let art = names.art(&self.tag, idea, character);
            out.push(MarkerEntry { key: format!("idea:{}@{}#{}", run.key, run.start, run.id), hour: run.start, title: titled(prefix, &name), detail: Some(known(detail)), art, paint: None });
        }
    }

    fn focus_markers(&self, beside: &Beside<'_>, first: i32, hour: i32, out: &mut Vec<MarkerEntry>, gaps: &mut Vec<Band>) {
        let state = match beside.of(&FOCUS) {
            None => return,
            Some(Side::Without(why)) => return gaps.push(whole(first, why)),
            Some(Side::Read(state)) => state,
        };
        if let Some(why) = &state.missing {
            return gaps.push(whole(first, why));
        }
        let table = &state.table;
        for (slot, ..) in self.stints.iter().filter(|&&(_, _, z)| z >= hour) {
            let Some(tag) = self.labels.tag(*slot) else { continue };
            let Some(current) = table.position(&RowKey::new(format!("{tag}#{slot}/current"))) else { continue };
            let listed = match table.cell(current, focus::LISTED_AT) {
                Cell::Value(value) => value.measured().and_then(|v| u32::try_from(v.trunc()).ok()),
                _ => None,
            };
            let Some(listed) = listed else {
                let why = table.cell(current, focus::LISTED_AT).value().and_then(|v| v.reason()).map_or(UNREASONED, |r| r.as_str()).to_owned();
                gaps.push(whole(first, &Arc::from(why)));
                continue;
            };
            for ordinal in 0..listed {
                let Some(row) = table.position(&RowKey::new(format!("{tag}#{slot}/done/{ordinal}"))) else { continue };
                let Some(at) = series::int_cell(table.cell(row, focus::COMPLETED_AT)).and_then(|v| i32::try_from(v).ok()) else { continue };
                if at < first || at > hour || !self.holds(*slot, at) {
                    continue;
                }
                let name = table.cell(row, focus::NAME_AT).text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(UNREASONED)));
                let art = match table.cell(row, focus::ART_AT) {
                    Cell::Art(art) => Some(art.clone()),
                    _ => None,
                };
                out.push(MarkerEntry { key: format!("focus:{slot}:{ordinal}"), hour: at, title: titled("Focus: ", &name), detail: Some(known(FOCUS_COMPLETED)), art, paint: None });
            }
        }
    }

    fn quiet_runs(&self, beside: &Beside<'_>, descriptor: &Descriptor, slot_of: fn(u64) -> u64, base: i32, hour: i32) -> bool {
        let Some(WindowSide::Read(slice)) = beside.window(descriptor) else { return true };
        if slice.window.read > base {
            return false;
        }
        let slots = self.slots();
        slice.window.gains(Some(base), hour.min(slice.through), |gains| {
            gains.iter().filter(|(at, _)| *at > base).all(|(_, gain)| match gain {
                Gain::History { records, .. } => records.iter().all(|record| match record {
                    Record::Open { key, .. } | Record::Close { key } => !slots.contains(&slot_of(*key)),
                    Record::Dark(_) | Record::Sight { .. } | Record::Seed { .. } => false,
                    Record::Set { .. } | Record::Gone { .. } => true,
                }),
                Gain::Series(_) | Gain::Log { .. } => true,
            })
        })
    }

    fn focus_keys(&self, beside: &Beside<'_>, first: i32, hour: i32) -> (BTreeSet<String>, usize) {
        let mut markers = Vec::new();
        let mut gaps = Vec::new();
        self.focus_markers(beside, first, hour, &mut markers, &mut gaps);
        (markers.into_iter().map(|m| m.key).collect(), gaps.len())
    }
}

type Band = (i32, Option<i32>, Darkness, Arc<str>);

fn whole(first: i32, why: &Arc<str>) -> Band {
    (first, None, Darkness::Blind, Arc::clone(why))
}

fn reason(text: &str) -> widget_data::value::Reason {
    dataset::rows::reason(if text.trim().is_empty() { UNREASONED } else { text })
}

fn known(text: &str) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason(UNREASONED)), TextValue::Known)
}

fn titled(prefix: &str, name: &TextValue) -> TextValue {
    match name {
        TextValue::Known(text) => known(&format!("{prefix}{}", text.as_str())),
        TextValue::Partial { text, reason, bound } => match Text::new(format!("{prefix}{}", text.as_str())) {
            Ok(text) => TextValue::Partial { text, reason: reason.clone(), bound: *bound },
            Err(_) => name.clone(),
        },
        other => other.clone(),
    }
}

fn runs_of(beside: &Beside<'_>, descriptor: &Descriptor, first: i32, hour: i32, gaps: Option<&mut Vec<Band>>) -> Option<Vec<Run>> {
    match beside.window(descriptor) {
        None => None,
        Some(WindowSide::Without(why)) => {
            if let Some(gaps) = gaps {
                gaps.push(whole(first, why));
            }
            None
        }
        Some(WindowSide::Read(slice)) => {
            let (runs, dark) = idea_timelines::replay(slice, hour);
            if let Some(gaps) = gaps {
                gaps.extend(dark.into_iter().map(|g| (g.first, g.last, g.kind, Arc::from(g.reason.as_str()))));
            }
            Some(runs)
        }
    }
}

fn faction_slot(key: u64) -> u64 {
    key
}

fn idea_slot(key: u64) -> u64 {
    u64::from(ideas::run_slot(key))
}

pub fn markers(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> MarkerSet {
    let first = slice.window.first;
    let Some(chosen) = Chosen::of(options, beside, first, hour) else { return MarkerSet::default() };
    for refused in REFUSED {
        widget_data::missing::met(refused, None, None);
    }
    let mut out = Vec::new();
    let mut gaps: Vec<Band> = Vec::new();
    if let Some(runs) = runs_of(beside, &FACTION_HISTORY, first, hour, Some(&mut gaps)) {
        chosen.faction_markers(&runs, beside, first, hour, &mut out, &mut gaps);
    }
    if let Some(runs) = runs_of(beside, &IDEAS, first, hour, Some(&mut gaps)) {
        let unnamed = match beside.of(&NAMES) {
            Some(Side::Without(why)) => Some(why),
            Some(Side::Read(state)) => state.missing.as_ref(),
            None => None,
        };
        if let Some(why) = unnamed {
            gaps.push(whole(first, why));
        }
        chosen.idea_markers(&runs, &Names::of(beside), first, hour, &mut out);
    }
    chosen.focus_markers(beside, first, hour, &mut out, &mut gaps);
    out.extend(crate::ruling_party_view::markers(options, slice, beside, hour).markers);
    MarkerSet { markers: out, gaps }
}

pub fn quiet(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &widget_models::time_chart::TimeChartModel, hour: i32) -> Result<(), String> {
    let first = slice.window.first;
    let base = model.hour();
    let Some(chosen) = Chosen::of(options, beside, first, hour) else { return Ok(()) };
    let runs_quiet = chosen.quiet_runs(beside, &IDEAS, idea_slot, base, hour) && chosen.quiet_runs(beside, &FACTION_HISTORY, faction_slot, base, hour);
    let held: BTreeSet<String> = model.markers.rows().map(|row| row.key.as_str()).filter(|key| key.starts_with("focus:")).map(str::to_owned).collect();
    let (now, focus_gaps) = chosen.focus_keys(beside, first, hour);
    let governed = model.markers.rows().filter(|row| row.key.as_str().starts_with("government:")).count();
    if !runs_quiet || now != held || focus_gaps > 0 || crate::ruling_party_view::markers(options, slice, beside, hour).markers.len() != governed {
        return Err(RESTEPPED.to_owned());
    }
    Ok(())
}
