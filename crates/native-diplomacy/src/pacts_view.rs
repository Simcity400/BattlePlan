use std::collections::BTreeMap;

use dataset::stream::{Dark, Record};
use dataset::stream_replay::{HistoryEvent, HistoryReplay, Run};
use game_model::diplomacy::{incoming_first_pact, is_mutual_pact, pact_kind_order};
use views::common::COUNTRY;
use views::series::{LABELS, Labels};
use views::{Base, Beside, Choices, Choose, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Side, Slice, Stepping, Unset, View};
use widget_data::model::{Darkness, Paint, Valid};
use widget_data::value::Reason;
use widget_data::{Text, TextValue};
use widget_models::timeline::{Gap, Since, TimelineBuilder, TimelineDelta, TimelineModel, Until};

use crate::pacts::{PACT_KINDS, PACTS, pact_expires, pact_first, pact_kind, pact_second};

pub const CHOOSE: &str = "Choose a country to see its diplomatic agreements.";
pub const EXPIRES: &str = "Expires";
pub const ENDED: OptionSpec = OptionSpec { name: "ended", label: "Ended Agreements", kind: OptionKind::Toggle { default: true } };

pub static KIND_CHOICES: Choices = Choices {
    dataset: &PACT_KINDS,
    key: "",
    label: dataset::NAME.key,
    art: None,
    group: None,
    choose: "Choose Kinds",
    find: "Find An Agreement Kind",
    every: None,
    unset: Unset::Every,
};
pub const KINDS: OptionSpec = OptionSpec { name: "kinds", label: "Kinds", kind: OptionKind::Rows(&KIND_CHOICES) };

const OPTIONS: &[OptionSpec] = &[COUNTRY, KINDS, ENDED];
const NO_AGREEMENTS: &str = "No Agreements";

const READS: &[Read] = &[Read { dataset: &PACTS, params: &[] }, LABELS, Read { dataset: &PACT_KINDS, params: &[] }];
const NOT_HISTORY: &str = "This timeline reads a history window, and its source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Dir {
    Mutual,
    Outgoing,
    Incoming,
}

impl Dir {
    const fn slug(self) -> &'static str {
        match self {
            Dir::Mutual => "mut",
            Dir::Outgoing => "out",
            Dir::Incoming => "in",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Dir::Mutual => "Mutual",
            Dir::Outgoing => "Outgoing",
            Dir::Incoming => "Incoming",
        }
    }
}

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

fn since(run: &Run) -> Since {
    if run.held_before { Since::HeldBefore } else { Since::Seen }
}

fn until(run: &Run) -> Until {
    if run.unseen { Until::Unseen } else { Until::Seen }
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

fn resolve_chosen(options: &Options, beside: &Beside<'_>, countries: &Labels) -> Result<u32, views::Blocked> {
    let Some(tag) = options.country(COUNTRY.name) else {
        return Err(views::common::choose_country());
    };
    match beside.of(LABELS.dataset) {
        None => return Err(views::not_recorded("This timeline reads no country names (world.countries), so it cannot resolve the chosen country.".to_owned())),
        Some(Side::Without(why)) => return Err(views::not_recorded(why)),
        Some(Side::Read(state)) if state.missing.is_some() => return Err(views::not_recorded(state.missing.as_deref().unwrap_or(UNREASONED).to_owned())),
        Some(Side::Read(_)) => {}
    }
    let slots = countries.slots(tag);
    match slots.as_slice() {
        [] => Err(views::common::country_absent()),
        [slot] => u32::try_from(*slot).map_err(|_| format!("Holder slot for {tag} is out of range.")).map_err(views::not_recorded),
        _ => Err(views::common::shared_tag()),
    }
}

fn sort_text(value: &TextValue) -> &str {
    match value {
        TextValue::Known(text) | TextValue::Partial { text, .. } => text.as_str(),
        TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Pending(why) => why.as_str(),
    }
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, views::Blocked> {
    if !matches!(slice.window.base, Base::History { .. }) {
        return Err(views::not_recorded(NOT_HISTORY));
    }
    let countries = Labels::of(beside);
    let chosen = resolve_chosen(options, beside, &countries)?;
    let include_ended = options.toggle(ENDED.name);
    let kinds: Vec<u32> = options.rows(KINDS.name).iter().filter_map(|key| key.strip_prefix('#')?.parse().ok()).collect();
    let first = slice.window.first;
    let hour = hour.min(slice.through).max(first);

    let mut replay = HistoryReplay::default();
    let mut gaps: Vec<Gap> = Vec::new();
    slice.window.gains(None, hour, |g| replay_gains(&mut replay, g, None, hour, &mut gaps));
    let runs = replay.shown(first).runs;

    let mut grouped: BTreeMap<u32, BTreeMap<(Dir, u32), Vec<Run>>> = BTreeMap::new();
    for run in runs {
        if !include_ended && run.end.is_some() {
            continue;
        }
        let first_slot = pact_first(run.key);
        let second_slot = pact_second(run.key);
        let kind = pact_kind(run.key);
        if !kinds.is_empty() && !kinds.contains(&kind) {
            continue;
        }
        let entry = if is_mutual_pact(kind) {
            if first_slot == chosen {
                Some((Dir::Mutual, second_slot))
            } else if second_slot == chosen {
                Some((Dir::Mutual, first_slot))
            } else {
                None
            }
        } else if first_slot == chosen {
            Some((Dir::Outgoing, second_slot))
        } else if second_slot == chosen {
            Some((Dir::Incoming, first_slot))
        } else {
            None
        };
        if let Some((dir, partner)) = entry {
            grouped.entry(kind).or_default().entry((dir, partner)).or_default().push(run);
        }
    }

    let kind_labels = Labels::from(beside, &PACT_KINDS);
    let kind_note = |kind: u32| -> Option<TextValue> {
        let Some(Side::Read(state)) = beside.of(&PACT_KINDS) else { return None };
        let t = &state.table;
        t.cell(t.position(&widget_data::model::RowKey::new(format!("#{kind}")))?, t.column(dataset::NAME_NOTE.key)?).text().cloned()
    };
    let mut kinds: Vec<(u32, TextValue, Option<Paint>)> = grouped
        .keys()
        .map(|&kind| {
            let (name, paint, _) = kind_labels.who(u64::from(kind));
            (kind, name, data_paint(paint))
        })
        .collect();
    kinds.sort_by(|a, b| {
        pact_kind_order(a.0)
            .cmp(&pact_kind_order(b.0))
            .then_with(|| sort_text(&a.1).cmp(sort_text(&b.1)))
            .then_with(|| a.0.cmp(&b.0))
    });

    let mut b = TimelineBuilder::new(hour, first);
    if kinds.is_empty() {
        let label = Text::new(NO_AGREEMENTS).expect("a fixed label");
        let said = if include_ended { "has made no diplomatic agreement up to this date" } else { "holds no diplomatic agreement in force at this date" };
        let why = options.country(COUNTRY.name).and_then(|tag| countries.tag_name(tag)).filter(|_| gaps.is_empty() && options.rows(KINDS.name).is_empty());
        match why {
            Some(name) => b.empty_because(label, &format!("{name} {said}")),
            None => b.empty(label),
        };
    }
    for g in gaps.into_iter().filter(|g| g.last.is_none_or(|l| l >= first)) {
        b.gap(g.first.max(first), g.last, g.kind, g.reason);
    }

    for (kind, kind_name, kind_paint) in kinds {
        let Some(entries) = grouped.remove(&kind) else {
            continue;
        };
        let active = entries.values().filter(|partner_runs| partner_runs.iter().any(|r| r.end.is_none())).count();
        let kind_key = format!("kind:{kind}");
        let mut group = b.group(&kind_key, kind_name.clone()).opens(true);
        if let Some(note) = kind_note(kind) {
            group = group.note(note);
        }
        if let Ok(sub) = Text::new(format!("{active} in force")) {
            group = group.sub(TextValue::Known(sub));
        }
        if let Some(paint) = kind_paint {
            group.swatch(paint);
        }

        let dirs: &[Dir] = if is_mutual_pact(kind) {
            &[Dir::Mutual]
        } else if incoming_first_pact(kind) {
            &[Dir::Incoming, Dir::Outgoing]
        } else {
            &[Dir::Outgoing, Dir::Incoming]
        };

        for &dir in dirs {
            let mut partners: Vec<(u32, Vec<Run>)> = entries
                .iter()
                .filter(|&(&(d, _), _)| d == dir)
                .map(|(&(_, partner), runs)| (partner, runs.clone()))
                .collect();
            if partners.is_empty() {
                continue;
            }
            if dir != Dir::Mutual {
                let heading_key = format!("kind:{kind}:{}", dir.slug());
                let heading_name = TextValue::Known(Text::new(dir.label()).expect("a fixed heading"));
                b.heading(&heading_key, heading_name).within(&kind_key);
            }
            partners.sort_by_key(|(partner, partner_runs)| {
                let ongoing = partner_runs.iter().any(|r| r.end.is_none());
                let earliest = partner_runs.iter().map(|r| r.start).min().unwrap_or(i32::MAX);
                (!ongoing, earliest, *partner)
            });
            for (partner, mut partner_runs) in partners {
                let lane_key = format!("pact:{kind}:{}:{partner}", dir.slug());
                let (partner_name, partner_paint, partner_art) = countries.who(u64::from(partner));
                let mut lane = b.lane(&lane_key, partner_name).within(&kind_key);
                if let Some(paint) = data_paint(partner_paint) {
                    lane = lane.swatch(paint);
                }
                if let Some(art) = partner_art {
                    lane.flag(art);
                }
                partner_runs.sort_by_key(|r| (r.start, r.id));
                for run in partner_runs {
                    let id = format!("{}@{}#{}", run.key, run.start, run.id);
                    let mut entry = if run.end.is_some_and(|e| e.max(run.start) == run.start) {
                        b.event(&lane_key, &id, run.start)
                    } else {
                        b.run(&lane_key, &id, run.start, run.end.map(|e| e.max(run.start)))
                    };
                    entry = entry.label(kind_name.clone()).since(since(&run)).until(until(&run));
                    if let Some(day) = pact_expires(run.id).and_then(|hour| Text::new(widget_data::date::format_day(hour)).ok()) {
                        entry = entry.fact(EXPIRES, TextValue::Known(day));
                    }
                    if let Some(paint) = kind_paint {
                        entry.paint(paint);
                    }
                }
            }
        }
    }

    b.build().map_err(views::not_built)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let first = slice.window.first;
    let target = hour.min(slice.through).max(first);
    let base = model.hour;
    let countries = Labels::of(beside);
    let chosen = resolve_chosen(options, beside, &countries)?;
    let has_open_gap = model.spec.0.gaps.last().is_some_and(|g| g.last.is_none());
    let quiet = target >= base
        && !has_open_gap
        && gains.iter().filter(|(h, _)| *h > base && *h <= target).all(|(_, gain)| match gain {
            Gain::History { records, .. } => records.iter().all(|record| match record {
                Record::Open { key, .. } | Record::Close { key } => pact_first(*key) != chosen && pact_second(*key) != chosen,
                Record::Dark(_) | Record::Sight { .. } | Record::Seed { .. } => false,
                Record::Set { .. } | Record::Gone { .. } => true,
            }),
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
    kind: "diplomatic-pacts",
    view: "default",
    title: "Diplomatic Agreements",
    group: "Diplomacy",
    label: "Timeline",
    family: Family::Timeline,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Timeline(Stepping { project, step, trailing: |_| None }),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::State;
    use dataset::stream::Decoder;
    use dataset::stream_out::HistoryOut;
    use game_model::diplomacy::{EMBARGO, GUARANTEE, NON_AGGRESSION_PACT};
    use views::{Beside, Gain, OptionValue, Side, Slice, Window};
    use widget_data::model::{Cell, Column, Paint, RowKey, Table};
    use widget_data::{Art, Reason, Text, TextValue};
    use widget_models::timeline::{Kind, L, kind_of};

    use super::*;
    use crate::pacts::{pact_id, pact_key, pact_lane};

    #[test]
    fn diplomatic_pacts_timeline_groups_kinds_directions_steps_and_keeps_missing_named() {
        assert_eq!(DEFAULT.hosted(), Ok(()));
        assert_eq!(DEFAULT.choose.map(|c| c.option), Some("country"));
        assert_eq!(DEFAULT.beside().len(), 2);

        let mut out = HistoryOut::new();
        let mut decoder = Decoder::default();
        let gains: Vec<(i32, Gain)> = (0..=6)
            .map(|hour| {
                out.begin(hour);
                out.lit();
                if hour >= 1 {
                    out.present(pact_key(1, 2, NON_AGGRESSION_PACT), pact_lane(1, 2), if hour < 4 { pact_id(1, 100) } else { pact_id(1, 200) }, hour == 1);
                    out.present(pact_key(1, 2, GUARANTEE), pact_lane(1, 2), 1, hour == 1);
                    out.present(pact_key(1, 9, GUARANTEE), pact_lane(1, 9), 1, hour == 1);
                }
                if (1..=3).contains(&hour) {
                    out.present(pact_key(3, 1, GUARANTEE), pact_lane(3, 1), 1, hour == 1);
                } else {
                    out.absent(pact_key(3, 1, GUARANTEE));
                }
                if hour >= 2 {
                    out.present(pact_key(1, 2, EMBARGO), pact_lane(1, 2), 2, hour == 2);
                    out.present(pact_key(3, 1, EMBARGO), pact_lane(3, 1), 2, hour == 2);
                }
                if hour >= 4 {
                    out.present(pact_key(1, 2, 999_001), pact_lane(1, 2), 4, hour == 4);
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

        let mut kinds = Table::new(PACT_KINDS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        let named = || Cell::Text(TextValue::NotApplicable(Reason::new("The game names this").unwrap()));
        let unnamed = "The game has no name for this kind of agreement; its key is ZQ_GUARANTEE_KEY";
        kinds.push(RowKey::new(format!("#{NON_AGGRESSION_PACT}")), vec![known("Non-Aggression Pact"), Cell::Paint(Paint::Series(0)), named()]).unwrap();
        kinds.push(RowKey::new(format!("#{GUARANTEE}")), vec![known("Guarantee"), Cell::Paint(Paint::Series(1)), known(unnamed)]).unwrap();
        kinds.push(RowKey::new(format!("#{EMBARGO}")), vec![known("Trade Embargo"), Cell::Paint(Paint::Series(5)), named()]).unwrap();
        kinds.push(RowKey::from("#999001"), vec![Cell::Text(TextValue::NotRecorded(Reason::new("Relation mod_treaty: not supported").unwrap())), Cell::Paint(Paint::Series(9)), named()]).unwrap();

        let sides = [Side::Read(Arc::new(State::new(countries))), Side::Read(Arc::new(State::new(kinds)))];
        let beside = Beside::new(DEFAULT.beside(), &sides);

        let none = DEFAULT.options(Vec::new()).unwrap();
        assert_eq!(project(&none, &Slice { window: Arc::clone(&window), through: 6 }, &beside, 6).unwrap_err(), views::common::choose_country());

        let missing_tag = DEFAULT.options(vec![("country".into(), OptionValue::Country(Some(Arc::from("KZZ"))))]).unwrap();
        assert!(project(&missing_tag, &Slice { window: Arc::clone(&window), through: 6 }, &beside, 6).unwrap_err() == views::common::country_absent());

        let opts = DEFAULT.options(vec![("country".into(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();
        let model = project(&opts, &Slice { window: Arc::clone(&window), through: 6 }, &beside, 6).unwrap();

        let lane_keys: Vec<&str> = model.lanes.rows().iter().map(|r| r.key.as_str()).collect();
        assert!(lane_keys.contains(&format!("kind:{NON_AGGRESSION_PACT}").as_str()));
        assert!(!lane_keys.iter().any(|k| k.starts_with(&format!("kind:{NON_AGGRESSION_PACT}:"))), "mutual pacts have no direction headings: {lane_keys:?}");

        let guar_out = lane_keys.iter().position(|k| *k == format!("kind:{GUARANTEE}:out")).expect("guarantee outgoing heading");
        let guar_in = lane_keys.iter().position(|k| *k == format!("kind:{GUARANTEE}:in")).expect("guarantee incoming heading");
        assert!(guar_out < guar_in, "guarantees list outgoing before incoming");

        let emb_in = lane_keys.iter().position(|k| *k == format!("kind:{EMBARGO}:in")).expect("embargo incoming heading");
        let emb_out = lane_keys.iter().position(|k| *k == format!("kind:{EMBARGO}:out")).expect("embargo outgoing heading");
        assert!(emb_in < emb_out, "embargoes list incoming before outgoing");

        assert_eq!(kind_of(&model.lanes.rows()[guar_out]), Some(Kind::Heading));
        let note_of = |kind: u32| model.lanes.cell(model.lanes.position(&RowKey::new(format!("kind:{kind}"))).unwrap(), L::Note.at()).clone();
        assert_eq!(note_of(GUARANTEE), known(unnamed), "a kind the game has no name for carries its key on the heading's hover");
        assert!(matches!(note_of(EMBARGO), Cell::Text(TextValue::NotApplicable(_))), "a kind the game names carries no note to show");

        let nap_lane = format!("pact:{NON_AGGRESSION_PACT}:mut:2");
        let start_at = widget_models::timeline::RUNS.iter().position(|c| *c == widget_models::timeline::col::START).unwrap();
        assert_eq!(model.runs.columns().get(widget_models::timeline::RUNS.len()).map(|c| &*c.label), Some(EXPIRES), "an agreement's end date is a hover fact of its run");
        let mut expires: Vec<(String, Cell)> = model
            .runs
            .rows()
            .filter(|r| r.key.as_str().starts_with(&nap_lane))
            .map(|r| (format!("{:?}", r.cells[start_at]), r.cells[widget_models::timeline::RUNS.len()].clone()))
            .collect();
        expires.sort_by(|a, b| a.0.cmp(&b.0));
        let day = |hour: i32| Cell::Text(TextValue::Known(Text::new(widget_data::date::format_day(hour)).unwrap()));
        assert_eq!(expires.iter().map(|(_, fact)| fact.clone()).collect::<Vec<_>>(), [day(100), day(200)], "a renewed end date splits the run where it changes, each piece with its own date");
        let guarantee = model.runs.rows().find(|r| r.key.as_str().starts_with(&format!("pact:{GUARANTEE}:out:2"))).expect("guarantee run");
        assert!(!matches!(guarantee.cells[widget_models::timeline::RUNS.len()], Cell::Text(_)), "an agreement without an end date shows no Expires row");

        let missing_partner = model.lanes.position(&RowKey::new(format!("pact:{GUARANTEE}:out:9"))).expect("partner 9 lane");
        assert!(matches!(model.lanes.cell(missing_partner, L::Name.at()), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("world.countries holds no country")));

        let modded = model.lanes.position(&RowKey::from("kind:999001")).expect("modded kind group");
        assert!(matches!(model.lanes.cell(modded, L::Name.at()), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("mod_treaty")));

        let active_only = DEFAULT.options(vec![
            ("country".into(), OptionValue::Country(Some(Arc::from("KQA")))),
            ("ended".into(), OptionValue::Toggle(false)),
        ]).unwrap();
        let filtered = project(&active_only, &Slice { window: Arc::clone(&window), through: 6 }, &beside, 6).unwrap();
        assert!(filtered.lanes.position(&RowKey::new(format!("pact:{GUARANTEE}:in:3"))).is_none(), "ended guarantee hidden when ended=false");

        let guarantees = DEFAULT.options(vec![
            ("country".into(), OptionValue::Country(Some(Arc::from("KQA")))),
            ("kinds".into(), OptionValue::Rows(vec![Arc::from(format!("#{GUARANTEE}"))])),
        ]).unwrap();
        let kinds = project(&guarantees, &Slice { window: Arc::clone(&window), through: 6 }, &beside, 6).unwrap();
        let groups: Vec<&str> = kinds.lanes.rows().iter().map(|r| r.key.as_str()).filter(|k| k.starts_with("kind:") && k.matches(':').count() == 1).collect();
        assert_eq!(groups, [format!("kind:{GUARANTEE}")], "only the chosen kinds are drawn");

        let mut stepped = project(&opts, &Slice { window: Arc::clone(&window), through: 3 }, &beside, 3).unwrap();
        step(&opts, &Slice { window: Arc::clone(&window), through: 6 }, &beside, &mut stepped, &gains, 6).unwrap();
        assert_eq!(*stepped, *model, "stepping matches projection");
    }
}
