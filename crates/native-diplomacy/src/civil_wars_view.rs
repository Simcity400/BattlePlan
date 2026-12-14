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
        let (empty, why) = if filter_countries.is_some() && matched_total == 0 {
            ("No Civil Wars For These Countries", countries.names_of(selected).map(|names| format!("No civil war has broken out in {names}")))
        } else if matched_total > 0 {
            ("No Ongoing Civil Wars", Some("Every civil war the recording holds has ended".to_owned()))
        } else {
            ("No Civil Wars Yet", Some("No civil war has broken out".to_owned()))
        };
        let label = Text::new(empty).expect("a fixed sentence");
        match why.filter(|_| gaps.is_empty()) {
            Some(why) => b.empty_because(label, &why),
            None => b.empty(label),
        };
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::State;
    use dataset::stream::Decoder;
    use dataset::stream_out::HistoryOut;
    use views::{Beside, Gain, OptionValue, Side, Slice, Window};
    use widget_data::model::{Cell, Column, Paint, RowKey, Table};
    use widget_data::{Art, Text, TextValue};
    use widget_models::timeline::{Kind, L, kind_of, run_key};

    use super::*;
    use crate::civil_wars::{READS_ANNEXATIONS, annexation_key, civil_war_key};

    fn history(hours: i32, each: impl Fn(i32, &mut HistoryOut)) -> (Arc<Window>, Vec<(i32, Gain)>) {
        let mut out = HistoryOut::new();
        let mut decoder = Decoder::default();
        let gains: Vec<(i32, Gain)> = (0..=hours)
            .map(|hour| {
                out.begin(hour);
                each(hour, &mut out);
                let mut bytes = Vec::new();
                if hour == 0 {
                    out.take(&mut Vec::new());
                    out.seed(&mut bytes);
                } else {
                    out.take(&mut bytes);
                }
                (hour, Gain::History { hour, records: decoder.hour(hour, &bytes).unwrap() })
            })
            .collect();
        (Window::new(views::Base::History { from: 0 }, 0, hours, gains.clone()), gains)
    }

    fn known(s: &str) -> Cell {
        Cell::Text(TextValue::Known(Text::new(s).unwrap()))
    }

    fn four_countries() -> State {
        let mut countries = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        for (key, name, tag, paint) in [("KQA#1", "Qarn Union", "KQA", 1), ("KQB#2", "Bexmark", "KQB", 2), ("KQC#3", "Zedland", "KQC", 3), ("KQD#4", "Vexia", "KQD", 4)] {
            countries.push(RowKey::from(key), vec![known(name), Cell::Paint(Paint::Series(paint)), Cell::Art(Art::new(format!("flag/{tag}"), tag)), known(tag)]).unwrap();
        }
        State::new(countries)
    }

    #[test]
    fn an_ended_civil_war_is_won_by_the_side_that_annexed_every_other_and_says_so_when_none_was_annexed() {
        let (window, _) = history(8, |hour, out| {
            if hour == 6 {
                out.dark(Dark::Gap(Arc::from("No session of this branch was recorded at this hour")));
                return;
            }
            out.lit();
            let mut listing = |key: u64, lane: u64, hours: std::ops::RangeInclusive<i32>| {
                if hours.contains(&hour) {
                    out.present(key, lane, READS_ANNEXATIONS, hour == *hours.start());
                } else {
                    out.absent(key);
                }
            };
            listing(civil_war_key(1, 2), 1, 1..=2);
            listing(civil_war_key(1, 3), 1, 1..=3);
            listing(civil_war_key(2, 3), 2, 1..=2);
            listing(civil_war_key(4, 9), 4, 4..=5);
            for (at, annexer, annexed) in [(3, 1, 2), (4, 1, 3)] {
                if hour == at {
                    out.present(annexation_key(annexer, annexed), u64::from(annexer), 0, true);
                } else {
                    out.absent(annexation_key(annexer, annexed));
                }
            }
        });
        let sides = [Side::Read(Arc::new(dataset::testing::holders_of(&four_countries(), 0)))];
        let beside = Beside::new(DEFAULT.beside(), &sides);
        let model = project(&DEFAULT.options(Vec::new()).unwrap(), &Slice { window, through: 8 }, &beside, 8).unwrap();
        let lane = |key: &str| model.lanes.position(&RowKey::from(key)).unwrap_or_else(|| panic!("lane {key}"));
        let text = |key: &str, column: L| model.lanes.cell(lane(key), column.at()).text().cloned();
        let known_text = |s: &str| Some(TextValue::Known(Text::new(s).unwrap()));
        assert_eq!(text("cw:1:1", L::Outcome), known_text("Won by Qarn Union"), "the side that annexed both others won");
        let sub = text("cw:1:1", L::Sub).and_then(|t| t.text().map(|t| t.as_str().to_owned())).unwrap_or_default();
        assert!(sub.contains('\u{2013}') && !sub.contains("Won by"), "the outcome is said once, in its own column; the line under the sides gives the dates: {sub}");
        assert!(model.lanes.position(&RowKey::from("cw:0:1")).is_none() && model.lanes.rows().iter().all(|row| !row.key.as_str().contains(&annexation_key(1, 2).to_string())), "an annexation is no war of its own");
        assert!(matches!(text("cw:4:4", L::Outcome), Some(TextValue::NotRecorded(why)) if why.as_str() == OUTCOME_UNSEEN), "a war whose end the recording did not read has no known outcome, and says why");
    }

    #[test]
    fn a_civil_war_that_ended_with_no_annexation_says_so_and_one_from_an_older_index_says_why_it_has_no_outcome() {
        for (id, want) in [(READS_ANNEXATIONS, None), (0, Some(OUTCOME_UNREAD))] {
            let (window, _) = history(4, |hour, out| {
                out.lit();
                if (1..=2).contains(&hour) {
                    out.present(civil_war_key(1, 2), 1, id, hour == 1);
                } else {
                    out.absent(civil_war_key(1, 2));
                }
            });
            let sides = [Side::Read(Arc::new(dataset::testing::holders_of(&four_countries(), 0)))];
            let beside = Beside::new(DEFAULT.beside(), &sides);
            let model = project(&DEFAULT.options(Vec::new()).unwrap(), &Slice { window, through: 4 }, &beside, 4).unwrap();
            let at = model.lanes.position(&RowKey::from("cw:1:1")).expect("the war");
            let outcome = model.lanes.cell(at, L::Outcome.at()).text().cloned();
            match want {
                None => assert_eq!(outcome, Some(TextValue::Known(Text::new(ENDED_WITHOUT_ANNEXATION).unwrap())), "the war's end was read and no side was annexed"),
                Some(why) => assert!(matches!(outcome, Some(TextValue::NotRecorded(said)) if said.as_str() == why), "an index written before outcomes were read says so"),
            }
        }
    }

    #[test]
    fn civil_wars_timeline_groups_sides_filters_steps_and_keeps_missing_named() {
        assert_eq!(DEFAULT.hosted(), Ok(()));
        assert!(DEFAULT.choose.is_none());
        assert_eq!(DEFAULT.beside().len(), 1);
        assert_eq!(DEFAULT.group, "Politics");
        assert_eq!(DEFAULT.kind, "civil-wars");
        assert_eq!(DEFAULT.view, "default");

        let mut out = HistoryOut::new();
        let mut decoder = Decoder::default();
        let gains: Vec<(i32, Gain)> = (0..=6)
            .map(|hour| {
                out.begin(hour);
                out.lit();
                if (1..=2).contains(&hour) {
                    out.present(civil_war_key(1, 2), 1, 0, hour == 1);
                } else {
                    out.absent(civil_war_key(1, 2));
                }
                if (2..=3).contains(&hour) {
                    out.present(civil_war_key(2, 3), 2, 0, hour == 2);
                } else {
                    out.absent(civil_war_key(2, 3));
                }
                if hour >= 4 {
                    out.present(civil_war_key(4, 9), 4, 0, hour == 4);
                }
                let mut bytes = Vec::new();
                if hour == 0 {
                    out.take(&mut Vec::new());
                    out.seed(&mut bytes);
                } else {
                    out.take(&mut bytes);
                }
                (hour, Gain::History { hour, records: decoder.hour(hour, &bytes).unwrap() })
            })
            .collect();
        let window = Window::new(views::Base::History { from: 0 }, 0, 6, gains.clone());

        let known = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
        let mut countries = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        countries.push(RowKey::from("KQA#1"), vec![known("Qarn Union"), Cell::Paint(Paint::Series(1)), Cell::Art(Art::new("flag/KQA", "KQA")), known("KQA")]).unwrap();
        countries.push(RowKey::from("KQB#2"), vec![known("Bexmark"), Cell::Paint(Paint::Series(2)), Cell::Art(Art::new("flag/KQB", "KQB")), known("KQB")]).unwrap();
        countries.push(RowKey::from("KQC#3"), vec![known("Zedland"), Cell::Paint(Paint::Series(3)), Cell::Art(Art::new("flag/KQC", "KQC")), known("KQC")]).unwrap();
        countries.push(RowKey::from("KQD#4"), vec![known("Vexia"), Cell::Paint(Paint::Series(4)), Cell::Art(Art::new("flag/KQD", "KQD")), known("KQD")]).unwrap();
        let countries = State::new(countries);
        let sides = [Side::Read(Arc::new(dataset::testing::holders_of(&countries, 0)))];
        let beside = Beside::new(DEFAULT.beside(), &sides);

        let opts = DEFAULT.options(Vec::new()).unwrap();
        let model = project(&opts, &Slice { window: Arc::clone(&window), through: 6 }, &beside, 6).unwrap();

        let lane_keys: Vec<&str> = model.lanes.rows().iter().map(|r| r.key.as_str()).collect();
        let pos_b = lane_keys.iter().position(|k| *k == "cw:4:4").expect("ongoing war B group");
        let pos_a = lane_keys.iter().position(|k| *k == "cw:1:1").expect("ended 3-way war A group");
        assert!(pos_b < pos_a, "ongoing civil wars sort before ended ones: {lane_keys:?}");
        assert_eq!(kind_of(&model.lanes.rows()[pos_b]), Some(Kind::Group));
        assert_eq!(kind_of(&model.lanes.rows()[pos_a]), Some(Kind::Group));
        assert_eq!(model.lanes.cell(pos_a, L::Name.at()).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Qarn Union"), "a civil war is named by the country it broke out in, the widget already saying it is a civil war");
        assert!(matches!(model.lanes.cell(pos_a, L::Outcome.at()), Cell::Text(TextValue::NotRecorded(why)) if why.as_str() == OUTCOME_UNREAD), "an ended war from an index that read no annexations keeps its outcome not recorded, saying why");
        assert!(model.lanes.cell(pos_b, L::Sub.at()).text().and_then(TextValue::text).is_some_and(|t| t.as_str().ends_with("\u{2013} Now")), "an ongoing war runs to now");

        assert!(model.lanes.position(&RowKey::from("cw:1:1:s:1")).is_some());
        assert!(model.lanes.position(&RowKey::from("cw:1:1:s:2")).is_some());
        assert!(model.lanes.position(&RowKey::from("cw:1:1:s:3")).is_some());
        assert!(model.runs.row(&run_key("cw:1:1", "war")).is_some());
        let missing_side = model.lanes.position(&RowKey::from("cw:4:4:s:9")).expect("side 9 lane");
        assert!(matches!(model.lanes.cell(missing_side, L::Name.at()), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("No country held this")));
        let tag = |m: &TimelineModel, lane: &str, id: &str| m.runs.row(&run_key(lane, id)).map(|r| r.cells[widget_models::timeline::RUNS.len()].clone());
        assert_eq!(model.runs.columns().get(widget_models::timeline::RUNS.len()).map(|c| &*c.label), Some(TAG), "a side's tag is a hover fact of its run");
        assert_eq!(tag(&model, "cw:1:1:s:1", "s:1"), Some(known("KQA")));
        assert!(matches!(tag(&model, "cw:4:4:s:9", "s:9"), Some(Cell::Text(TextValue::NotRecorded(_)))), "a side no one country held has no tag, never a guessed one");

        let mut moved = (*Arc::new(dataset::testing::holders_of(&countries, 0))).clone();
        let mut table = Table::new(moved.table.columns().to_vec());
        let n = |v: i64| Cell::Value(widget_data::Value::known(widget_data::Fixed::from(v)));
        for row in moved.table.rows() {
            let mut cells = row.cells.clone();
            if row.key.as_str() == "KQA#1@0" {
                cells[5] = n(3);
                table.push(RowKey::from("KQA#1@3"), cells).unwrap();
            } else {
                table.push(row.key.clone(), cells).unwrap();
            }
        }
        table.push(RowKey::from("KQZ#1@0"), vec![known("Ortavia"), Cell::Paint(Paint::Series(5)), Cell::Empty, known("KQZ"), n(1), n(0), n(2)]).unwrap();
        moved.table = table;
        let held = [Side::Read(Arc::new(moved))];
        let earlier = project(&opts, &Slice { window: Arc::clone(&window), through: 6 }, &Beside::new(DEFAULT.beside(), &held), 6).unwrap();
        let at = earlier.lanes.position(&RowKey::from("cw:1:1")).expect("war A");
        assert_eq!(earlier.lanes.cell(at, L::Name.at()).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Ortavia"), "a war begun while KQZ held slot 1 is named for KQZ, not for KQA who took the slot later");
        let side = earlier.lanes.position(&RowKey::from("cw:1:1:s:1")).expect("side 1");
        assert_eq!(earlier.lanes.cell(side, L::Name.at()).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Ortavia"));
        assert_eq!(tag(&earlier, "cw:1:1:s:1", "s:1"), Some(known("KQZ")), "the tag is the one the side held when it joined");

        let ongoing_only = DEFAULT.options(vec![("ended".into(), OptionValue::Toggle(false))]).unwrap();
        let filtered = project(&ongoing_only, &Slice { window: Arc::clone(&window), through: 6 }, &beside, 6).unwrap();
        assert!(filtered.lanes.position(&RowKey::from("cw:4:4")).is_some());
        assert!(filtered.lanes.position(&RowKey::from("cw:1:1")).is_none(), "ended civil war hidden when ended=false");

        let by_country = DEFAULT.options(vec![("countries".into(), OptionValue::Countries(vec![Arc::from("KQA")]))]).unwrap();
        let filtered_country = project(&by_country, &Slice { window: Arc::clone(&window), through: 6 }, &beside, 6).unwrap();
        assert!(filtered_country.lanes.position(&RowKey::from("cw:1:1")).is_some());
        assert!(filtered_country.lanes.position(&RowKey::from("cw:4:4")).is_none());

        let mut stepped = project(&opts, &Slice { window: Arc::clone(&window), through: 3 }, &beside, 3).unwrap();
        step(&opts, &Slice { window: Arc::clone(&window), through: 6 }, &beside, &mut stepped, &gains, 6).unwrap();
        assert_eq!(*stepped, *model, "stepping across war opening matches projection");

        let mut quiet = project(&opts, &Slice { window: Arc::clone(&window), through: 5 }, &beside, 5).unwrap();
        step(&opts, &Slice { window: Arc::clone(&window), through: 6 }, &beside, &mut quiet, &gains, 6).unwrap();
        assert_eq!(*quiet, *model, "stepping across quiet hour matches projection");
    }
}
