use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap};

use dataset::stream::Dark;
use dataset::stream_replay::{HistoryEvent, HistoryReplay, Run};
use game_model::civil_wars::{Listing, episode_id, group_episodes, side_order, side_spans};
use views::common::COUNTRIES;
use views::series::{HOLDERS, Holding, Labels};
use views::{Base, Beside, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Side, Slice, Stepping, View};
use widget_data::model::{Darkness, Paint, Valid};
use widget_data::value::Reason;
use widget_data::{Text, TextValue};
use widget_models::timeline::{Gap, Since, TimelineBuilder, TimelineDelta, TimelineModel, Until};

use crate::civil_wars::{CIVIL_WARS, READS_ANNEXATIONS, annexation_of, civil_war_a, civil_war_b};

pub const ENDED: OptionSpec = OptionSpec { name: "ended", label: "Ended Civil Wars", kind: OptionKind::Toggle { default: true } };
pub const OUTCOME_UNSEEN: &str = "This civil war ended in hours the recording did not read in full, so who won is not known";
pub const OUTCOME_UNREAD: &str = "This recording was prepared by an older version of the app, which did not read who won its civil wars; opening it from the library prepares it again";
pub const ENDED_WITHOUT_ANNEXATION: &str = "Ended without annexation";
pub const ENDED_UNWON: &str = "Ended";
const NOW: &str = "Now";

const OPTIONS: &[OptionSpec] = &[COUNTRIES, ENDED];
const READS: &[Read] = &[Read { dataset: &CIVIL_WARS, params: &[] }, HOLDERS];
const NOT_HISTORY: &str = "This timeline reads a history window, and its source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";

fn reason(text: &str) -> Reason {
    dataset::rows::reason(if text.trim().is_empty() { UNREASONED } else { text })
}

fn data_paint(paint: Option<Paint>) -> Option<Paint> {
    match paint {
        Some(Paint::Role(_)) | None => None,
        Some(other) => Some(other),
    }
}

fn darkness(dark: &Dark) -> Darkness {
    match dark {
        Dark::Gap(_) => Darkness::Gap,
        Dark::Blind(_) => Darkness::Blind,
    }
}

fn replay_gains(replay: &mut HistoryReplay, gains: &[(i32, Gain)], after: Option<i32>, through: i32, gaps: &mut Vec<Gap>) {
    for (hour, gain) in gains {
        if after.is_some_and(|after| *hour <= after) || *hour > through {
            continue;
        }
        if let Gain::History { hour, records } = gain {
            for event in replay.hour(*hour, records) {
                match event {
                    HistoryEvent::GapBegins { hour, dark } if gaps.last().is_none_or(|g| g.last.is_some()) => {
                        gaps.push(Gap { first: hour, last: None, kind: dark.darkness(), reason: reason(dark.reason()) });
                    }
                    HistoryEvent::GapEnds { last } => {
                        if let Some(g) = gaps.last_mut().filter(|g| g.last.is_none()) {
                            g.last = Some(last.max(g.first));
                        }
                    }
                    _ => {}
                }
            }
            if let (Some(g), Some(dark)) = (gaps.last_mut().filter(|g| g.last.is_none()), replay.dark()) {
                g.kind = darkness(dark);
            }
        }
    }
}

pub const TAG: &str = "Tag";
const NO_TAG: &str = "This side's country was not known when it joined.";

fn side_tag(countries: &Labels, slot: u64, hour: i32) -> TextValue {
    match countries.tenancy().map(|t| (t, t.at(slot, hour))) {
        Some((t, Holding::One(country))) => Text::new(t.id(country).as_ref()).map_or_else(|_| TextValue::NotRecorded(reason(NO_TAG)), TextValue::Known),
        _ => TextValue::NotRecorded(reason(NO_TAG)),
    }
}

fn worded(name: TextValue, words: impl Fn(&str) -> String) -> TextValue {
    match name {
        TextValue::Known(text) => match Text::new(words(text.as_str())) {
            Ok(joined) => TextValue::Known(joined),
            Err(_) => TextValue::Known(text),
        },
        TextValue::Partial { text, reason, bound } => match Text::new(words(text.as_str())) {
            Ok(joined) => TextValue::Partial { text: joined, reason, bound },
            Err(_) => TextValue::Partial { text, reason, bound },
        },
        other => other,
    }
}

fn known(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason(UNREASONED)), TextValue::Known)
}

fn outcome(episode: &Episode, annexations: &[(u32, u32, i32)], countries: &Labels) -> TextValue {
    if episode.unseen {
        return TextValue::NotRecorded(reason(OUTCOME_UNSEEN));
    }
    if !episode.reads_annexations {
        return TextValue::NotRecorded(reason(OUTCOME_UNREAD));
    }
    let side = |slot: u32| episode.sides.iter().find(|side| side.slot == slot);
    let out: BTreeSet<u32> = annexations
        .iter()
        .filter(|&&(annexer, annexed, hour)| side(annexer).is_some() && side(annexed).is_some_and(|side| side.first <= hour && hour <= side.last.saturating_add(1)))
        .map(|&(_, annexed, _)| annexed)
        .collect();
    let remaining: Vec<u32> = episode.order.iter().copied().filter(|slot| !out.contains(slot)).collect();
    match remaining.as_slice() {
        _ if out.is_empty() => known(ENDED_WITHOUT_ANNEXATION),
        [winner] => worded(countries.who_at(u64::from(*winner), episode.last).0, |name| format!("Won by {name}")),
        _ => known(ENDED_UNWON),
    }
}

fn dates(episode: &Episode) -> TextValue {
    let start = widget_data::date::format_day(episode.first);
    let start = if episode.held_before { format!("< {start}") } else { start };
    let end = if episode.ongoing { NOW.to_owned() } else { widget_data::date::format_day(episode.last.max(episode.first)) };
    known(&format!("{start} \u{2013} {end}"))
}

struct Episode {
    id: String,
    first: i32,
    last: i32,
    ongoing: bool,
    held_before: bool,
    unseen: bool,
    reads_annexations: bool,
    order: Vec<u32>,
    sides: Vec<SideEntry>,
}

struct SideEntry {
    slot: u32,
    first: i32,
    last: i32,
    ongoing: bool,
    held_before: bool,
    unseen: bool,
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, views::Blocked> {
    if !matches!(slice.window.base, Base::History { .. }) {
        return Err(views::not_recorded(NOT_HISTORY));
    }
    let countries = Labels::of(beside);
    let selected = options.countries(COUNTRIES.name);
    let filter_countries: Option<BTreeSet<usize>> = if selected.is_empty() {
        None
    } else {
        match beside.of(HOLDERS.dataset) {
            None => return Err(views::not_recorded("This timeline reads no holder history (world.holders), so it cannot filter by country.".to_owned())),
            Some(Side::Without(why)) => return Err(views::not_recorded(why)),
            Some(Side::Read(state)) if state.missing.is_some() => return Err(views::not_recorded(state.missing.as_deref().unwrap_or(UNREASONED).to_owned())),
            Some(Side::Read(_)) => {}
        }
        let tenancy = countries.tenancy().ok_or("This timeline reads no holder history (world.holders), so it cannot filter by country.").map_err(views::not_recorded)?;
        Some(selected.iter().flat_map(|tag| tenancy.countries(tag).iter().copied()).collect())
    };

    let include_ended = options.toggle(ENDED.name);
    let first = slice.window.first;
    let hour = hour.min(slice.through).max(first);

    let mut replay = HistoryReplay::default();
    let mut gaps: Vec<Gap> = Vec::new();
    slice.window.gains(None, hour, |g| replay_gains(&mut replay, g, None, hour, &mut gaps));
    let (annexed, runs): (Vec<Run>, Vec<Run>) = replay.shown(first).runs.into_iter().partition(|run| annexation_of(run.key).is_some());
    let annexations: Vec<(u32, u32, i32)> = annexed.iter().filter_map(|run| annexation_of(run.key).map(|(annexer, annexed)| (annexer, annexed, run.start))).collect();

    let mut listings = Vec::with_capacity(runs.len());
    let mut meta: HashMap<(u32, u32, i32), Run> = HashMap::with_capacity(runs.len());
    for run in runs {
        let a = civil_war_a(run.key);
        let b = civil_war_b(run.key);
        let listing = Listing { a, b, first: run.start, last: run.end.unwrap_or(hour).max(run.start) };
        meta.insert((a, b, run.start), run);
        listings.push(listing);
    }

    let mut matched_total = 0usize;
    let mut episodes: Vec<Episode> = Vec::new();
    for group in group_episodes(listings) {
        let spans = side_spans(&group);
        let order = side_order(&spans);
        if let Some(allowed) = &filter_countries {
            let held = |slot: u32| countries.tenancy().is_some_and(|t| matches!(t.at(u64::from(slot), spans[&slot].0), Holding::One(c) if allowed.contains(&c)));
            if !order.iter().any(|&slot| held(slot)) {
                continue;
            }
        }
        let war_first = group.iter().map(|l| l.first).min().unwrap_or(first);
        let war_last = group.iter().map(|l| l.last).max().unwrap_or(war_first);
        let group_runs: Vec<(Listing, Run)> = group.iter().filter_map(|&l| Some((l, *meta.get(&(l.a, l.b, l.first))?))).collect();
        let ongoing = group_runs.iter().any(|(_, r)| r.end.is_none());
        matched_total += 1;
        if !include_ended && !ongoing {
            continue;
        }
        let held_before = group_runs.iter().filter(|(l, _)| l.first == war_first).all(|(_, r)| r.held_before);
        let unseen = !ongoing && group_runs.iter().filter(|(l, _)| l.last == war_last).all(|(_, r)| r.unseen);
        let reads_annexations = group_runs.iter().all(|(_, r)| r.id == READS_ANNEXATIONS);
        let lead = order.first().copied().unwrap_or(0);
        let id = episode_id(war_first, lead);
        let sides = order
            .iter()
            .map(|&slot| {
                let (side_first, side_last) = spans[&slot];
                let side_ongoing = group_runs.iter().any(|(l, r)| (l.a == slot || l.b == slot) && r.end.is_none());
                let side_held_before = group_runs.iter().filter(|(l, _)| (l.a == slot || l.b == slot) && l.first == side_first).all(|(_, r)| r.held_before);
                let side_unseen = !side_ongoing && group_runs.iter().filter(|(l, _)| (l.a == slot || l.b == slot) && l.last == side_last).all(|(_, r)| r.unseen);
                SideEntry { slot, first: side_first, last: side_last, ongoing: side_ongoing, held_before: side_held_before, unseen: side_unseen }
            })
            .collect();
        episodes.push(Episode { id, first: war_first, last: war_last, ongoing, held_before, unseen, reads_annexations, order, sides });
    }

    episodes.sort_by(|a, b| (!a.ongoing).cmp(&(!b.ongoing)).then_with(|| Reverse(a.first).cmp(&Reverse(b.first))).then_with(|| a.id.cmp(&b.id)));

    let mut b = TimelineBuilder::new(hour, first);
    if episodes.is_empty() {
        let empty = if filter_countries.is_some() && matched_total == 0 {
            "No Civil Wars For These Countries"
        } else if matched_total > 0 {
            "No Ongoing Civil Wars"
        } else {
            "No Civil Wars Yet"
        };
        b.empty(Text::new(empty).expect("a fixed sentence"));
    }
    for g in gaps.into_iter().filter(|g| g.last.is_none_or(|l| l >= first)) {
        b.gap(g.first.max(first), g.last, g.kind, g.reason);
    }

    for episode in episodes {
        let war_key = format!("cw:{}", episode.id);
        let lead = episode.order.first().copied().unwrap_or(0);
        let (lead_name, lead_paint, lead_art) = countries.who_at(u64::from(lead), episode.first);
        let lead_paint = data_paint(lead_paint);
        let title = lead_name;
        let outcome = if episode.ongoing { known("Ongoing") } else { outcome(&episode, &annexations, &countries) };
        let sub = dates(&episode);

        let ended = (!episode.ongoing).then(|| episode.last.max(episode.first));
        let mut group = b.group(&war_key, title.clone()).sub(sub).sub_days(episode.first, ended).outcome(outcome).opens(episode.ongoing);
        if let Some(paint) = lead_paint {
            group = group.swatch(paint);
        }
        if let Some(art) = lead_art {
            group = group.flag(art);
        }
        if let Some(&second) = episode.order.get(1) {
            let (second_name, _, second_art) = countries.who_at(u64::from(second), episode.first);
            group.pair(second_name, second_art);
        }

        let war_end = (!episode.ongoing).then_some(episode.last.max(episode.first));
        let mut war_run = if war_end == Some(episode.first) {
            b.event(&war_key, "war", episode.first)
        } else {
            b.run(&war_key, "war", episode.first, war_end)
        };
        war_run = war_run
            .label(title)
            .since(if episode.held_before { Since::HeldBefore } else { Since::Seen })
            .until(if episode.unseen { Until::Unseen } else { Until::Seen });
        if let Some(paint) = lead_paint {
            war_run.paint(paint);
        }

        for side in episode.sides {
            let side_key = format!("{war_key}:s:{}", side.slot);
            let (side_name, side_paint, side_art) = countries.who_at(u64::from(side.slot), side.first);
            let side_paint = data_paint(side_paint);
            let mut lane = b.lane(&side_key, side_name.clone()).within(&war_key);
            if let Some(paint) = side_paint {
                lane = lane.swatch(paint);
            }
            if let Some(art) = side_art {
                lane.flag(art);
            }
            let side_end = (!side.ongoing).then_some(side.last.max(side.first));
            let side_id = format!("s:{}", side.slot);
            let mut run = if side_end == Some(side.first) {
                b.event(&side_key, &side_id, side.first)
            } else {
                b.run(&side_key, &side_id, side.first, side_end)
            };
            run = run
                .label(side_name)
                .fact(TAG, side_tag(&countries, u64::from(side.slot), side.first))
                .since(if side.held_before { Since::HeldBefore } else { Since::Seen })
                .until(if side.unseen { Until::Unseen } else { Until::Seen });
            if let Some(paint) = side_paint {
                run.paint(paint);
            }
        }
    }

    b.build().map_err(views::not_built)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let first = slice.window.first;
    let target = hour.min(slice.through).max(first);
    let base = model.hour;
    let has_open_gap = model.spec.0.gaps.last().is_some_and(|g| g.last.is_none());
    let quiet = target >= base
        && !has_open_gap
        && gains.iter().filter(|(h, _)| *h > base && *h <= target).all(|(_, gain)| match gain {
            Gain::History { records, .. } => records.is_empty(),
            Gain::Series(_) | Gain::Log { .. } => false,
        });
    if quiet {
        let delta = TimelineDelta { hour: (target != base).then_some(target), ..TimelineDelta::default() };
        return model.apply(&delta).map_err(views::not_built);
    }
    *model = project(options, slice, beside, target)?;
    Ok(())
}

pub static DEFAULT: View = View {
    kind: "civil-wars",
    view: "default",
    title: "Civil Wars",
    group: "Politics",
    label: "Timeline",
    family: Family::Timeline,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Timeline(Stepping { project, step, trailing: |_| None }),
};
