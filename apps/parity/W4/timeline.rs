use crate::drive::{Made, Next, drive};
use crate::fit::a_name;
use crate::given::{Given, reason};
use crate::marks::an_art;
use crate::p::Draws;
use std::sync::Arc;
use widget_core::legend_at::LegendAt;
use widget_core::model::{Darkness, Paint};
use widget_core::value::Text;
use widget_core::{Art, Bound, TextValue};
use widget_models::timeline::model::{Since, TimelineBuilder, TimelineModel, Tone, Until};
use widget_timeline::Timeline;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Lane,
    Group,
    Heading,
}
#[derive(Clone)]
struct Lane {
    key: String,
    name: TextValue,
    kind: Kind,
    sub: Option<TextValue>,
    sub_icon: Option<Art>,
    sub_days: Option<(i32, Option<i32>)>,
    sub_name: Option<TextValue>,
    parent: Option<String>,
    opens: Option<bool>,
    flag: Option<Art>,
    icon: Option<Art>,
    swatch: Option<Paint>,
    pair: Option<(TextValue, Option<Art>)>,
    outcome: Option<TextValue>,
    blank: Option<TextValue>,
    detail: Option<(String, String)>,
}
#[derive(Clone)]
struct Run {
    lane: String,
    id: String,
    start: i32,
    end: Option<i32>,
    event: bool,
    label: Option<TextValue>,
    paint: Option<Paint>,
    since: Since,
    until: Until,
    icon: Option<Art>,
    tone: Option<Tone>,
    facts: Vec<(String, TextValue)>,
}
#[derive(Clone)]
pub struct Draft {
    hour: i32,
    first: i32,
    trailing: Option<u32>,
    compact: bool,
    plated: bool,
    gaps: Vec<(i32, Option<i32>, Darkness)>,
    legend: Vec<(TextValue, Option<Paint>)>,
    empty: Option<String>,
    placed: LegendAt,
    hidden: Vec<String>,
    lanes: Vec<Lane>,
    runs: Vec<Run>,
    paints: Vec<Paint>,
}

fn words(d: &mut Draws, text: &str) -> TextValue {
    let known = |t: &str| Text::new(t).ok();
    match (d.below(22), known(text)) {
        (0, _) | (_, None) => TextValue::NotRecorded(reason("no name")),
        (1, _) => TextValue::NotApplicable(reason("none")),
        (2, _) => TextValue::Pending(reason("soon")),
        (3, Some(text)) => TextValue::Partial { text, reason: reason("half"), bound: Bound::Partial },
        (_, Some(text)) => TextValue::Known(text),
    }
}
fn a_paint(d: &mut Draws) -> Paint {
    if d.one_in(2) { Paint::Series(d.below(9) as u8) } else { Paint::rgb([d.below(5) as u8 * 50, d.below(5) as u8 * 50, d.below(5) as u8 * 50]) }
}
fn a_flag(d: &mut Draws) -> Art {
    Art::new(format!("asset:/flag-chain/1/p{}", d.below(11)), "FLG")
}
fn a_run(d: &mut Draws, draft: &Draft, lane: &Lane, id: usize, start: i32) -> Run {
    let event = d.one_in(5);
    let span = i64::from(draft.hour - start);
    let part = [1, 3, 20, 400][d.below(4) as usize];
    let end = if event { Some(start) } else if d.one_in(5) { None } else { Some(start + d.below((span / part).max(0) as u64 + 1) as i32) };
    let name = a_name(d);
    let label = match d.below(5) {
        0 | 1 => None,
        2 => Some(lane.name.clone()),
        3 => lane.sub_name.clone().or_else(|| Some(TextValue::Known(Text::new("Phase \u{b7} Two").unwrap()))),
        _ => Some(words(d, &name)),
    };
    let mut facts = Vec::new();
    for label in ["Leader", "Losses"] {
        if d.one_in(4) {
            facts.push((label.to_owned(), words(d, "1,234 men")));
        }
    }
    Run {
        lane: lane.key.clone(),
        id: format!("r{id}"),
        start,
        end,
        event,
        label,
        paint: if d.one_in(4) { None } else { Some(draft.paints[d.below(draft.paints.len() as u64) as usize]) },
        since: [Since::Seen, Since::Seen, Since::HeldBefore, Since::By][d.below(4) as usize],
        until: if end.is_some() && d.one_in(5) { Until::Unseen } else { Until::Seen },
        icon: d.one_in(4).then(|| an_art(d)),
        tone: d.one_in(3).then(|| [Tone::Full, Tone::Light, Tone::Lighter, Tone::Outline][d.below(4) as usize]),
        facts,
    }
}
fn a_draft(d: &mut Draws, hour: i32) -> Draft {
    let span = [0, 6, 90, 900, 9000, 70_000][d.below(6) as usize];
    let first = hour - span - d.below(span as u64 / 3 + 1) as i32;
    let mut gaps = Vec::new();
    if span > 40 && !d.one_in(3) {
        let mut at = first + d.below(span as u64 / 2) as i32;
        for _ in 0..d.below(4) {
            let last = at + d.below(span as u64 / 8 + 1) as i32;
            if last >= hour {
                gaps.push((at, d.one_in(2).then_some(hour), Darkness::Gap));
                break;
            }
            gaps.push((at, Some(last), [Darkness::Gap, Darkness::Gap, Darkness::Varies, Darkness::Blind, Darkness::Load][d.below(5) as usize]));
            at = last + 1 + d.below(span as u64 / 5 + 1) as i32;
            if at >= hour {
                break;
            }
        }
    }
    let mut paints: Vec<Paint> = Vec::new();
    for _ in 0..1 + d.below(6) {
        let paint = a_paint(d);
        if !paints.contains(&paint) {
            paints.push(paint);
        }
    }
    let mut legend = Vec::new();
    if !d.one_in(3) {
        for paint in &paints {
            if !d.one_in(4) {
                let name = a_name(d);
                legend.push((words(d, &name), Some(*paint)));
            }
        }
        if d.one_in(4) {
            legend.push((words(d, "Other"), None));
        }
    }
    let mut hidden = Vec::new();
    for paint in &paints {
        if d.one_in(8) {
            hidden.push(match paint {
                Paint::Series(n) => format!("series:{n}"),
                Paint::Recorded(c) => format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()),
                _ => String::new(),
            });
        }
    }
    let mut draft = Draft {
        hour,
        first,
        trailing: d.one_in(4).then(|| [24, 400, 9000][d.below(3) as usize]),
        compact: d.one_in(6),
        plated: d.one_in(5),
        gaps,
        legend,
        empty: d.one_in(3).then(|| "No Wars Yet".to_owned()),
        placed: [LegendAt::Top, LegendAt::Top, LegendAt::Bottom, LegendAt::Side][d.below(4) as usize],
        hidden,
        lanes: Vec::new(),
        runs: Vec::new(),
        paints,
    };
    let count = [0, 1, 3, 8, 30][d.below(5) as usize];
    let count = count + d.below(count + 1);
    let style = d.below(4);
    let shapes = (d.one_in(2), d.one_in(2), d.one_in(3), d.one_in(3));
    let mut parent: Option<String> = None;
    for i in 0..count {
        let kind = if d.one_in(6) { Kind::Group } else if d.one_in(9) { Kind::Heading } else { Kind::Lane };
        let base = a_name(d);
        let opens = if kind == Kind::Group { !d.one_in(5) } else { d.one_in(12) };
        let sub_name = d.one_in(8).then(|| words(d, "Phase One"));
        let more = a_name(d);
        let subs = [base.clone(), format!("{more} \u{b7} 12 Jan 1940 \u{b7} And More Words"), "3 May 1941 \u{2013} 4 Jun 1942".to_owned()];
        let chosen = d.below(3) as usize;
        let sub = (shapes.0 && !d.one_in(4)).then(|| words(d, &subs[chosen]));
        let lane = Lane {
            key: format!("A{i}"),
            name: words(d, &base),
            kind,
            sub_icon: (sub.is_some() && d.one_in(4)).then(|| an_art(d)),
            sub_days: (sub.is_some() && d.one_in(3)).then(|| (first + d.below(span as u64 + 1) as i32, d.one_in(2).then_some(hour))),
            sub,
            sub_name,
            parent: if kind != Kind::Heading && !d.one_in(4) { parent.clone() } else { None },
            opens: opens.then(|| !d.one_in(3)),
            flag: (style == 0 && !d.one_in(12) || style == 1 && d.one_in(3)).then(|| a_flag(d)),
            icon: (style == 2 || d.one_in(9)).then(|| an_art(d)),
            swatch: d.one_in(6).then(|| draft.paints[0]),
            pair: (shapes.1 && d.one_in(2)).then(|| (words(d, &more), (style < 2).then(|| a_flag(d)))),
            outcome: (shapes.2 && !d.one_in(3)).then(|| words(d, "White Peace After A Long War")),
            blank: (shapes.3 && !d.one_in(3)).then(|| words(d, "At Peace")),
            detail: d.one_in(3).then(|| ("war".to_owned(), format!("w{i}"))),
        };
        if opens {
            parent = Some(lane.key.clone());
        } else if d.one_in(6) {
            parent = None;
        }
        if kind != Kind::Heading && !(kind == Kind::Group && d.one_in(2)) {
            let runs = [0, 1, 1, 2, 5, 40][d.below(6) as usize];
            for id in 0..runs {
                let start = first + d.below((hour - first) as u64 + 1) as i32;
                draft.runs.push(a_run(d, &draft, &lane, id, start));
            }
        }
        draft.lanes.push(lane);
    }
    draft
}
fn extended(d: &mut Draws, draft: &Draft, more: i32) -> Draft {
    let mut out = draft.clone();
    out.hour = draft.hour + more;
    if let Some(last) = out.gaps.last_mut()
        && last.1.is_none()
        && d.one_in(2)
    {
        last.1 = Some(draft.hour);
    }
    for run in &mut out.runs {
        if run.end.is_none() && d.one_in(6) {
            run.end = Some(draft.hour + d.below(more as u64 + 1) as i32);
        }
    }
    let lanes: Vec<Lane> = out.lanes.iter().filter(|l| l.kind == Kind::Lane).cloned().collect();
    if !lanes.is_empty() && d.one_in(3) {
        let lane = &lanes[d.below(lanes.len() as u64) as usize];
        let start = draft.hour + 1 + d.below(more as u64) as i32;
        let run = a_run(d, &out, lane, 1000 + out.runs.len(), start);
        out.runs.push(run);
    }
    out
}
fn build(draft: &Draft) -> TimelineModel {
    let mut b = TimelineBuilder::new(draft.hour, draft.first);
    if let Some(hours) = draft.trailing {
        b.trailing(hours);
    }
    if draft.compact {
        b.compact();
    }
    if draft.plated {
        b.plated_art();
    }
    if let Some(x) = &draft.empty {
        b.empty(Text::new(x.as_str()).unwrap());
    }
    for (first, last, kind) in &draft.gaps {
        b.gap(*first, *last, *kind, reason("The recorder was off."));
    }
    for (label, paint) in &draft.legend {
        b.legend(label.clone(), *paint);
    }
    b.placed(draft.placed);
    b.hidden(&draft.hidden.iter().map(|x| Arc::from(x.as_str())).collect::<Vec<Arc<str>>>());
    for lane in &draft.lanes {
        let mut own = match lane.kind {
            Kind::Lane => b.lane(&lane.key, lane.name.clone()),
            Kind::Group => b.group(&lane.key, lane.name.clone()),
            Kind::Heading => b.heading(&lane.key, lane.name.clone()),
        };
        if let Some(x) = &lane.sub {
            own = own.sub(x.clone());
        }
        if let Some(x) = &lane.sub_icon {
            own = own.sub_icon(x.clone());
        }
        if let Some((first, last)) = lane.sub_days {
            own = own.sub_days(first, last);
        }
        if let Some(x) = &lane.sub_name {
            own = own.sub_names(x.clone());
        }
        if let Some(x) = &lane.parent {
            own = own.within(x);
        }
        if let Some(x) = lane.opens {
            own = own.opens(x);
        }
        if let Some(x) = &lane.flag {
            own = own.flag(x.clone());
        }
        if let Some(x) = &lane.icon {
            own = own.icon(x.clone());
        }
        if let Some(x) = lane.swatch {
            own = own.swatch(x);
        }
        if let Some((name, flag)) = &lane.pair {
            own = own.pair(name.clone(), flag.clone());
        }
        if let Some(x) = &lane.outcome {
            own = own.outcome(x.clone());
        }
        if let Some(x) = &lane.blank {
            own = own.blank(x.clone());
        }
        if let Some((window, subject)) = &lane.detail {
            own = own.detail(window, subject);
        }
        let _ = own;
    }
    for run in &draft.runs {
        let mut own = if run.event { b.event(&run.lane, &run.id, run.start) } else { b.run(&run.lane, &run.id, run.start, run.end) };
        own = own.since(run.since).until(run.until);
        if let Some(x) = &run.label {
            own = own.label(x.clone());
        }
        if let Some(x) = run.paint {
            own = own.paint(x);
        }
        if let Some(x) = &run.icon {
            own = own.icon(x.clone());
        }
        if let Some(x) = run.tone {
            own = own.tone(x);
        }
        for (label, text) in &run.facts {
            own = own.fact(label, text.clone());
        }
        let _ = own;
    }
    (*b.build().unwrap()).clone()
}
fn put(draft: &Draft, g: &mut Given) {
    g.int(draft.hour);
    g.int(draft.first);
    g.maybe(draft.trailing, |g, x| g.int(x));
    g.flag(draft.compact);
    g.flag(draft.plated);
    g.all(draft.gaps.iter(), |g, (first, last, kind)| {
        g.int(*first);
        g.maybe(*last, |g, x| g.int(x));
        g.word(&format!("{kind:?}"));
    });
    g.all(draft.legend.iter(), |g, (label, paint)| {
        g.name(label);
        g.maybe(*paint, Given::paint);
    });
    g.text_of(draft.empty.as_deref());
    g.word(match draft.placed { LegendAt::Top => "top", LegendAt::Bottom => "bottom", LegendAt::Side => "side" });
    g.all(draft.hidden.iter(), |g, x| g.word(x));
    g.all(draft.lanes.iter(), |g, lane| {
        g.word(&lane.key);
        g.name(&lane.name);
        g.word(match lane.kind { Kind::Lane => "lane", Kind::Group => "group", Kind::Heading => "heading" });
        g.maybe(lane.sub.as_ref(), Given::name);
        g.maybe(lane.sub_icon.as_ref(), Given::art);
        g.maybe(lane.sub_days, |g, (first, last)| { g.int(first); g.maybe(last, |g, x| g.int(x)) });
        g.maybe(lane.sub_name.as_ref(), Given::name);
        g.text_of(lane.parent.as_deref());
        g.maybe(lane.opens, Given::flag);
        g.maybe(lane.flag.as_ref(), Given::art);
        g.maybe(lane.icon.as_ref(), Given::art);
        g.maybe(lane.swatch, Given::paint);
        g.maybe(lane.pair.as_ref(), |g, (name, flag)| { g.name(name); g.maybe(flag.as_ref(), Given::art) });
        g.maybe(lane.outcome.as_ref(), Given::name);
        g.maybe(lane.blank.as_ref(), Given::name);
        g.maybe(lane.detail.as_ref(), |g, (window, subject)| { g.word(window); g.word(subject) });
    });
    g.all(draft.runs.iter(), |g, run| {
        g.word(&run.lane);
        g.word(&run.id);
        g.int(run.start);
        g.maybe(run.end, |g, x| g.int(x));
        g.flag(run.event);
        g.maybe(run.label.as_ref(), Given::name);
        g.maybe(run.paint, Given::paint);
        g.word(&format!("{:?}", run.since));
        g.word(&format!("{:?}", run.until));
        g.maybe(run.icon.as_ref(), Given::art);
        g.maybe(run.tone, |g, x| g.word(&format!("{x:?}")));
        g.all(run.facts.iter(), |g, (label, text)| { g.word(label); g.name(text) });
    });
}

impl Made for Timeline {
    type Draft = Draft;
    fn make(d: &mut Draws, hour: i32, _: u64) -> Draft {
        a_draft(d, hour)
    }
    fn go_on(d: &mut Draws, draft: &Draft, more: i32) -> Draft {
        extended(d, draft, more)
    }
    fn hour_of(draft: &Draft) -> i32 {
        draft.hour
    }
    fn build(draft: &Draft) -> TimelineModel {
        build(draft)
    }
    fn put(draft: &Draft, _: &TimelineModel, given: &mut Given) {
        put(draft, given);
    }
}

pub fn timelines(d: &mut Draws, given: &mut Given, out: &mut String) {
    let count = std::env::var("WIDGETS").ok().and_then(|n| n.parse().ok()).unwrap_or(260);
    crate::drive::survivors(count, d, given, out, |d, given, out| drive::<Timeline>(d, given, out, &Next::Often));
}
