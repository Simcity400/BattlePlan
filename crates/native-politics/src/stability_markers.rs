use std::collections::BTreeSet;
use std::sync::Arc;

use dataset::Descriptor;
use dataset::stream::Record;
use dataset::stream_replay::Run;
use views::series::{self, Labels, LogWindow, MarkerEntry, MarkerSet};
use views::{Beside, Gain, Options, Side, Slice, WindowSide};
use widget_core::model::{Cell, Darkness, Paint, RowKey};
use widget_core::{ColourRole, Text, TextValue};

use crate::feed::{self, FEED_LOG};
use crate::focus::{self, FOCUS};
use crate::idea_timelines::{self, Names};
use crate::ideas::{self, IDEAS, NAMES};

pub const READS: [views::Read; 5] = [
    views::Read { dataset: &FEED_LOG, params: &[] },
    views::Read { dataset: &IDEAS, params: &[] },
    views::Read { dataset: &dataset::factions::FACTION_HISTORY, params: &[] },
    views::Read { dataset: &NAMES, params: &[] },
    views::Read { dataset: &FOCUS, params: &[] },
];

pub const RULING_PARTY: &str = crate::ruling_party_view::GOVERNMENT_CHANGE;
pub const ENEMY_CAPITULATION: &str = "Enemy capitulation markers: which countries were at war with the country is held only for the recording client's own wars (wars.participants), so no dataset gives every war's sides";
pub const REFUSED: [&str; 2] = [RULING_PARTY, ENEMY_CAPITULATION];

pub const LAW_ADOPTED: &str = "Law adopted";
pub const ADVISOR_APPOINTED: &str = "Advisor appointed";
pub const FOCUS_COMPLETED: &str = "Focus completed";
pub const WAR_STARTED: &str = "War started";
pub const CAPITULATION: &str = "Capitulation";
pub const FACTION_FOUNDED: &str = "Faction founded";
pub const FACTION_JOINED: &str = "Joined faction";
pub const FACTION_LEFT: &str = "Left faction";

const RESTEPPED: &str = "A stability marker's source changed for the chosen country, so the chart is projected again";
const UNREASONED: &str = "The recording gives no reason.";
const LEADER: i64 = 1;

pub struct Chosen {
    tag: Arc<str>,
    stints: Vec<(u64, i32, i32)>,
    labels: Labels,
}

impl Chosen {
    pub fn of(options: &Options, beside: &Beside<'_>, first: i32, hour: i32) -> Option<Chosen> {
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

    fn feed_marker(&self, id: u64, cells: &[Cell], factions: Option<&[Run]>) -> Option<MarkerEntry> {
        let date = cells.get(feed::column::DATE).and_then(series::int_cell).and_then(|v| i32::try_from(v).ok())?;
        let kind = cells.get(feed::column::KIND).and_then(Cell::text).and_then(TextValue::text)?;
        let slot_of = |at: usize| cells.get(at).and_then(Cell::int).and_then(|v| u64::try_from(v).ok());
        let actor = slot_of(feed::column::ACTOR).filter(|&slot| self.holds(slot, date));
        let target = slot_of(feed::column::TARGET).filter(|&slot| self.holds(slot, date));
        let (title, detail, paint) = match kind.as_str() {
            feed::WAR_STARTED => {
                let other = match (actor, target) {
                    (Some(_), _) => feed::column::TARGET,
                    (None, Some(_)) => feed::column::ACTOR,
                    (None, None) => return None,
                };
                let named = slot_of(other).map(|slot| self.labels.who_at(slot, date).0).and_then(|name| name.text().cloned());
                let title = match named {
                    Some(name) => known(&format!("War with {} began", name.as_str())),
                    None => known("War began"),
                };
                (title, WAR_STARTED, ColourRole::Negative)
            }
            feed::CAPITULATED => {
                actor?;
                (known(feed::CAPITULATED), CAPITULATION, ColourRole::Negative)
            }
            feed::FACTION_JOINED | feed::FACTION_LEFT => {
                let slot = actor?;
                let faction = cells.get(feed::column::EVENT).and_then(Cell::text).cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(UNREASONED)));
                if kind.as_str() == feed::FACTION_LEFT {
                    (titled("Left ", &faction), FACTION_LEFT, ColourRole::Warning)
                } else if factions.is_some_and(|runs| founded(runs, slot, date)) {
                    (titled("Founded ", &faction), FACTION_FOUNDED, ColourRole::Positive)
                } else {
                    (titled("Joined ", &faction), FACTION_JOINED, ColourRole::Positive)
                }
            }
            _ => return None,
        };
        Some(MarkerEntry { key: format!("feed:{id}"), hour: date, title, detail: Some(known(detail)), art: None, paint: Some(Paint::Role(paint)) })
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

fn reason(text: &str) -> widget_core::value::Reason {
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

fn founded(runs: &[Run], slot: u64, date: i32) -> bool {
    let Some(own) = runs.iter().find(|run| run.key == slot && run.start == date && !run.held_before && run.id == LEADER) else { return false };
    runs.iter().filter(|run| run.lane == own.lane).all(|run| run.start >= date && !run.held_before)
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
        widget_core::missing::met(refused, None, None);
    }
    let mut out = Vec::new();
    let mut gaps: Vec<Band> = Vec::new();
    let factions = runs_of(beside, &dataset::factions::FACTION_HISTORY, first, hour, None);
    match series::log_window(beside, &FEED_LOG, hour) {
        LogWindow::None => {}
        LogWindow::Without(why) => gaps.push(whole(first, &why)),
        LogWindow::Page(page) => {
            out.extend(page.rows.iter().filter_map(|row| chosen.feed_marker(row.occurrence.id, &row.occurrence.cells, factions.as_deref())));
            gaps.extend(series::log_marker_gaps(&page));
        }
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
    MarkerSet { markers: out, gaps }
}

pub fn quiet(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &widget_time_chart::TimeChartModel, hour: i32) -> Result<Option<Chosen>, String> {
    let first = slice.window.first;
    let base = model.hour();
    let Some(chosen) = Chosen::of(options, beside, first, hour) else { return Ok(None) };
    let runs_quiet = chosen.quiet_runs(beside, &IDEAS, idea_slot, base, hour) && chosen.quiet_runs(beside, &dataset::factions::FACTION_HISTORY, faction_slot, base, hour);
    let held: BTreeSet<String> = model.markers.rows().map(|row| row.key.as_str()).filter(|key| key.starts_with("focus:")).map(str::to_owned).collect();
    let (now, focus_gaps) = chosen.focus_keys(beside, first, hour);
    if !runs_quiet || now != held || focus_gaps > 0 {
        return Err(RESTEPPED.to_owned());
    }
    Ok(Some(chosen))
}

pub fn step_feed(chosen: Option<&Chosen>, at: i32, birth: &dataset::log::Birth) -> Option<MarkerEntry> {
    let _ = at;
    chosen?.feed_marker(birth.id, &birth.cells, None)
}
