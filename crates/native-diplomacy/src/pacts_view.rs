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
        b.empty(label);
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
