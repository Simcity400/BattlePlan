use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use dataset::stream::Dark;
use dataset::stream_replay::{HistoryEvent, HistoryReplay, Run};
use dataset::{ColumnSpec, NAME, State};
use game_model::war_overview::{self, Ending};
use views::series::{HOLDERS, Holding, Labels};
use views::{Base, Beside, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Side, Slice, Stepping, View};
use widget_data::date::format_day;
use widget_data::model::{Cell, Darkness, Paint, Valid};
use widget_data::value::Reason;
use widget_data::{Art, Text, TextValue, Value};
use widget_models::timeline::{Gap, Since, TimelineBuilder, TimelineDelta, TimelineModel, Until};

use crate::contributions::WAR;
use crate::war_history::{self, CAPITULATION_ROW, DEFENDER, HOUR, INSTIGATOR, KIND, LABEL, PARTICIPANTS, SLOT, VIEWPOINT, VIEWPOINT_ATTACKS, WAR_LABELS, WAR_ROW};

pub const BY_SIDE: &str = "side";
pub const COLOUR: OptionSpec = OptionSpec { name: views::chart::COLOUR, label: "Colour", kind: OptionKind::Choice { choices: &[("war", "By War"), (BY_SIDE, "By Side")], default: BY_SIDE } };
pub const ATTACKER_PAINT: Paint = Paint::Series(1);
pub const DEFENDER_PAINT: Paint = Paint::Series(0);
pub const SIDE: &str = "Side";
const SIDE_LEGEND: OptionSpec = views::chart::legend_when(views::When::equal(COLOUR.name, BY_SIDE));
const WAR_OPTIONS: &[OptionSpec] = &[views::common::COUNTRY, COLOUR, views::chart::WINDOW, SIDE_LEGEND, views::chart::HIDDEN];
const COUNTRY_OPTIONS: &[OptionSpec] = &[COLOUR, views::chart::WINDOW, SIDE_LEGEND, views::chart::HIDDEN];

fn side_paint(position: usize) -> Paint {
    if position == 0 { ATTACKER_PAINT } else { DEFENDER_PAINT }
}

const READS: &[Read] = &[Read { dataset: &PARTICIPANTS, params: &[] }, HOLDERS, Read { dataset: &WAR_LABELS, params: &[] }];
const NOT_HISTORY: &str = "This timeline reads a history window, and its source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";
pub const NO_LABELS: &str = "This timeline reads war labels (wars.war-labels), and they were not read";
pub const UNLABELLED: &str = "wars.war-labels holds no row for this war at this hour";
const EMPTY_TEXT: &str = "The text is empty";

fn reason(text: &str) -> Reason {
    dataset::rows::reason(if text.trim().is_empty() { UNREASONED } else { text })
}

fn sentence(text: String) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason(EMPTY_TEXT)), TextValue::Known)
}

fn phrase(name: &TextValue, say: impl Fn(&str) -> String) -> TextValue {
    match name {
        TextValue::Known(text) => sentence(say(text.as_str())),
        TextValue::Partial { text, reason, bound } => TextValue::Partial { text: Text::new(say(text.as_str())).unwrap_or_else(|_| text.clone()), reason: reason.clone(), bound: *bound },
        other => other.clone(),
    }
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

pub fn whole(cell: &Cell) -> Option<i64> {
    match cell.value()? {
        Value::Zero => Some(0),
        Value::Known(n) if n.get().scale() == 0 => i64::try_from(n.get().units()).ok(),
        _ => None,
    }
}

struct WarLabel {
    label: TextValue,
    viewpoint: Option<u32>,
    attacks: Option<bool>,
    ends: Vec<u32>,
}

struct Fall {
    slot: u32,
    hour: i32,
    name: TextValue,
}

struct Book {
    wars: HashMap<String, WarLabel>,
    falls: HashMap<String, Vec<Fall>>,
    missing: Option<Arc<str>>,
}

impl Book {
    fn of(beside: &Beside<'_>) -> Self {
        match beside.of(&WAR_LABELS) {
            Some(Side::Read(state)) => Self::read(state),
            Some(Side::Without(why)) => Self { wars: HashMap::new(), falls: HashMap::new(), missing: Some(Arc::clone(why)) },
            None => Self { wars: HashMap::new(), falls: HashMap::new(), missing: Some(Arc::from(NO_LABELS)) },
        }
    }

    fn read(state: &State) -> Self {
        let table = &state.table;
        let at = |spec: ColumnSpec| table.column(spec.key);
        let [kind, war, label, viewpoint, attacks, instigator, defender, name, slot, hour] = [KIND, WAR, LABEL, VIEWPOINT, VIEWPOINT_ATTACKS, INSTIGATOR, DEFENDER, NAME, SLOT, HOUR].map(at);
        let text = |row: &[Cell], column: Option<usize>| column.and_then(|c| row.get(c)).and_then(Cell::text).and_then(TextValue::text).map(|t| t.as_str().to_owned());
        let int = |row: &[Cell], column: Option<usize>| column.and_then(|c| row.get(c)).and_then(whole);
        let value = |row: &[Cell], column: Option<usize>| column.and_then(|c| row.get(c)).and_then(Cell::text).cloned();
        let mut book = Self { wars: HashMap::new(), falls: HashMap::new(), missing: state.missing.as_ref().map(Arc::from) };
        for row in table.rows() {
            let cells = row.cells.as_slice();
            let Some(id) = text(cells, war) else { continue };
            match text(cells, kind).as_deref() {
                Some(WAR_ROW) => {
                    let ends = [instigator, defender].into_iter().filter_map(|c| int(cells, c)).filter_map(|v| u32::try_from(v).ok()).collect();
                    let entry = WarLabel {
                        label: value(cells, label).unwrap_or_else(|| TextValue::NotRecorded(reason(UNLABELLED))),
                        viewpoint: int(cells, viewpoint).and_then(|v| u32::try_from(v).ok()),
                        attacks: int(cells, attacks).map(|v| v != 0),
                        ends,
                    };
                    book.wars.insert(id, entry);
                }
                Some(CAPITULATION_ROW) => {
                    let (Some(fallen), Some(at)) = (int(cells, slot).and_then(|v| u32::try_from(v).ok()), int(cells, hour).and_then(|v| i32::try_from(v).ok())) else { continue };
                    let name = value(cells, name).unwrap_or_else(|| TextValue::NotRecorded(reason(UNLABELLED)));
                    book.falls.entry(id).or_default().push(Fall { slot: fallen, hour: at, name });
                }
                _ => {}
            }
        }
        for falls in book.falls.values_mut() {
            falls.sort_by_key(|fall| (fall.hour, fall.slot));
        }
        book
    }

    fn label(&self, war: &str) -> TextValue {
        match (self.wars.get(war), &self.missing) {
            (Some(entry), _) => entry.label.clone(),
            (None, Some(why)) => TextValue::NotRecorded(reason(why)),
            (None, None) => TextValue::NotRecorded(reason(UNLABELLED)),
        }
    }
}

struct Piece {
    key: String,
    name: TextValue,
    paint: Option<Paint>,
    art: Option<Art>,
    run: Run,
}

fn pieces(countries: &Labels, run: &Run, through: i32) -> Vec<Piece> {
    let slot = u64::from(war_history::run_slot(run.key));
    let end = run.end.unwrap_or(through).max(run.start);
    let Some(tenancy) = countries.tenancy() else {
        let (name, paint, art) = countries.who_at(slot, run.start);
        return vec![Piece { key: format!("s:{slot}"), name, paint: data_paint(paint), art, run: *run }];
    };
    let parts = tenancy.timeline(slot, run.start, end);
    let last = parts.len().saturating_sub(1);
    parts
        .into_iter()
        .enumerate()
        .map(|(i, (from, to, holding))| {
            let (key, (name, paint, art)) = match holding {
                Holding::One(country) => (format!("c:{}", tenancy.id(country)), countries.country_who(country)),
                Holding::Nobody | Holding::Many => (format!("s:{slot}"), countries.who_at(slot, from)),
            };
            let run = Run { start: from, end: if i == last { run.end } else { Some(to) }, held_before: i == 0 && run.held_before, unseen: i == last && run.unseen, ..*run };
            Piece { key, name, paint: data_paint(paint), art, run }
        })
        .collect()
}

struct Member {
    key: String,
    slot: u32,
    first: i32,
    name: TextValue,
    paint: Option<Paint>,
    art: Option<Art>,
    runs: Vec<Run>,
}

struct WarEntry {
    id: String,
    first: i32,
    last: i32,
    ongoing: bool,
    held_before: bool,
    unseen: bool,
    sides: [Vec<Member>; 2],
}

pub(crate) struct Replayed {
    pub(crate) runs: Vec<Run>,
    gaps: Vec<Gap>,
    first: i32,
    hour: i32,
    dark: bool,
}

pub(crate) fn replay(slice: &Slice, hour: i32) -> Result<Replayed, String> {
    if !matches!(slice.window.base, Base::History { .. }) {
        return Err(NOT_HISTORY.to_owned());
    }
    let first = slice.window.first;
    let hour = hour.min(slice.through).max(first);
    let mut replay = HistoryReplay::default();
    let mut gaps: Vec<Gap> = Vec::new();
    slice.window.gains(None, hour, |gains| {
        for (at, gain) in gains {
            let Gain::History { hour: at_hour, records } = gain else { continue };
            if *at > hour {
                continue;
            }
            for event in replay.hour(*at_hour, records) {
                match event {
                    HistoryEvent::GapBegins { hour, dark } if gaps.last().is_none_or(|g| g.last.is_some()) => {
                        gaps.push(Gap { first: hour, last: None, kind: darkness(&dark), reason: reason(dark.reason()) });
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
    });
    let shown = replay.shown(first);
    Ok(Replayed { runs: shown.runs, gaps, first, hour, dark: shown.dark.is_some() })
}

fn entries(runs: &[Run], countries: &Labels, hour: i32) -> Vec<WarEntry> {
    let mut by_war: BTreeMap<u64, Vec<Run>> = BTreeMap::new();
    for run in runs {
        by_war.entry(run.lane).or_default().push(*run);
    }
    let mut out: Vec<WarEntry> = by_war
        .into_iter()
        .map(|(lane, mut runs)| {
            runs.sort_by_key(|run| (run.start, run.key, run.id));
            let first = runs.iter().map(|run| run.start).min().unwrap_or(hour);
            let last = runs.iter().map(|run| run.end.unwrap_or(hour).max(run.start)).max().unwrap_or(first);
            let ongoing = runs.iter().any(|run| run.end.is_none());
            let held_before = runs.iter().filter(|run| run.start == first).all(|run| run.held_before);
            let unseen = !ongoing && runs.iter().filter(|run| run.end.unwrap_or(hour).max(run.start) == last).all(|run| run.unseen);
            let mut sides: [BTreeMap<String, Member>; 2] = [BTreeMap::new(), BTreeMap::new()];
            for run in &runs {
                let side = usize::from(run.id != 0);
                for piece in pieces(countries, run, hour) {
                    let member = sides[side].entry(piece.key.clone()).or_insert_with(|| Member {
                        key: piece.key.clone(),
                        slot: war_history::run_slot(run.key),
                        first: piece.run.start,
                        name: piece.name.clone(),
                        paint: piece.paint,
                        art: piece.art.clone(),
                        runs: Vec::new(),
                    });
                    member.first = member.first.min(piece.run.start);
                    member.runs.push(piece.run);
                }
            }
            let sides = sides.map(|members| {
                let mut members: Vec<Member> = members.into_values().collect();
                members.sort_by(|a, b| a.first.cmp(&b.first).then_with(|| a.key.cmp(&b.key)));
                members
            });
            WarEntry { id: war_history::war_of(lane).text(), first, last, ongoing, held_before, unseen, sides }
        })
        .collect();
    out.sort_by(|a, b| a.first.cmp(&b.first).then_with(|| a.id.cmp(&b.id)));
    out
}

struct Oriented {
    order: [usize; 2],
    titles: [&'static str; 2],
}

fn oriented(attacks: Option<bool>) -> Oriented {
    match attacks {
        Some(true) => Oriented { order: [0, 1], titles: ["Attacker", "Defender"] },
        Some(false) => Oriented { order: [1, 0], titles: ["Attacker", "Defender"] },
        None => Oriented { order: [0, 1], titles: ["The recording client's side", "The opposing side"] },
    }
}

fn since(held_before: bool) -> Since {
    if held_before { Since::HeldBefore } else { Since::Seen }
}

fn until(unseen: bool) -> Until {
    if unseen { Until::Unseen } else { Until::Seen }
}

fn empty(b: &mut TimelineBuilder, dark: bool, whole: bool) {
    let label = |text: &str| Text::new(text).expect("a fixed label");
    match (dark, whole) {
        (true, _) => b.empty_because(label(widget_data::body::STATE_NOT_RECORDED), "Wars are not recorded at this hour"),
        (false, true) => b.empty_because(label(NO_WARS), crate::war_choice::no_war()),
        (false, false) => b.empty(label(NO_WARS)),
    };
}

const NO_WARS: &str = "No Wars Yet";

fn chosen_keys(options: &Options, countries: &Labels) -> Vec<String> {
    match (options.country(views::common::COUNTRY.name), countries.tenancy()) {
        (Some(tag), Some(tenancy)) => tenancy.countries(tag).iter().map(|&country| format!("c:{}", tenancy.id(country))).collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn opened(ongoing: &[bool]) -> Vec<bool> {
    let fighting = ongoing.contains(&true);
    ongoing.iter().map(|&on| on || !fighting).collect()
}

fn project_wars(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, views::Blocked> {
    let Replayed { runs, gaps, first, hour, dark } = replay(slice, hour).map_err(views::not_recorded)?;
    let countries = Labels::of(beside);
    let book = Book::of(beside);
    let chosen = chosen_keys(options, &countries);
    let every = entries(&runs, &countries, hour);
    let fought = every.is_empty() || options.country(views::common::COUNTRY.name).is_none();
    let wars: Vec<WarEntry> = every.into_iter().filter(|war| fought || war.sides.iter().flatten().any(|member| chosen.contains(&member.key))).collect();
    let by_side = options.choice(COLOUR.name) == BY_SIDE;
    let mut b = TimelineBuilder::new(hour, first);
    b.placed(views::chart::legend_at(options)).hidden(&views::chart::hidden(options));
    if let Some(hours) = views::chart::trailing(options) {
        b.trailing(hours);
    }
    if wars.is_empty() && !fought {
        let player = crate::war_choice::player_name(book.wars.values().find_map(|war| war.viewpoint), &countries);
        b.empty_because(Text::new(widget_data::body::STATE_NOT_RECORDED).expect("a fixed label"), &crate::war_choice::outside_recorded(player.as_deref()));
    } else if wars.is_empty() {
        empty(&mut b, dark, gaps.is_empty());
    }
    if by_side && !wars.is_empty() {
        b.legend(sentence("Attacker".to_owned()), Some(ATTACKER_PAINT));
        b.legend(sentence("Defender".to_owned()), Some(DEFENDER_PAINT));
    }
    for g in gaps.into_iter().filter(|g| g.last.is_none_or(|l| l >= first)) {
        b.gap(g.first.max(first), g.last, g.kind, g.reason);
    }
    let open = opened(&wars.iter().map(|war| war.ongoing).collect::<Vec<_>>());
    for ((ordinal, war), open) in wars.into_iter().enumerate().zip(open) {
        let war_paint = Paint::Series(u8::try_from(ordinal % 20).unwrap_or(0));
        let entry = book.wars.get(&war.id);
        let label = book.label(&war.id);
        let Oriented { order, titles } = oriented(entry.and_then(|entry| entry.attacks));
        let ends = entry.map_or(&[][..], |entry| entry.ends.as_slice());
        let picked = war.sides.iter().flatten().find(|member| chosen.contains(&member.key)).map(|member| member.slot);
        let viewpoint = picked.or_else(|| entry.and_then(|entry| entry.viewpoint));
        let leads = order.map(|side| {
            let joined: Vec<(u32, i32)> = war.sides[side].iter().map(|member| (member.slot, member.first)).collect();
            war_overview::side_lead(&joined, viewpoint, ends)
        });
        let falls = book.falls.get(&war.id).map_or(&[][..], Vec::as_slice);
        let fallen: Vec<(u32, i32)> = falls.iter().map(|fall| (fall.slot, fall.hour)).collect();
        let ending = war_overview::ending(war.ongoing, war.unseen, [(leads[0], !war.sides[order[0]].is_empty()), (leads[1], !war.sides[order[1]].is_empty())], &fallen);
        let (ended, ended_on) = match ending {
            Ending::Ongoing => ("Ongoing".to_owned(), None),
            Ending::LastRecorded => (format!("Last Recorded {}", format_day(war.last)), Some(war.last)),
            Ending::Capitulated { .. } | Ending::Ended => (format_day(war.last.saturating_add(1)), Some(war.last.saturating_add(1))),
        };
        let war_key = format!("war:{}", war.id);
        b.group(&war_key, label.clone()).sub(sentence(format!("{} \u{2013} {ended}", format_day(war.first)))).sub_days(war.first, ended_on).opens(open);
        let war_end = (!war.ongoing).then_some(war.last.max(war.first));
        let run = if war_end == Some(war.first) { b.event(&war_key, "war", war.first) } else { b.run(&war_key, "war", war.first, war_end) };
        run.label(label).since(since(war.held_before)).until(until(war.unseen));
        for fall in falls.iter().filter(|fall| fall.hour >= first && fall.hour <= hour) {
            b.event(&war_key, &format!("cap:{}@{}", fall.slot, fall.hour), fall.hour).label(phrase(&fall.name, |name| format!("{name} capitulated")));
        }
        for (position, &side) in order.iter().enumerate() {
            if !by_side && position == 1 && !war.sides[side].is_empty() {
                b.heading(&format!("{war_key}:against"), sentence("Against".to_owned())).within(&war_key);
            }
            let paint = if by_side { side_paint(position) } else { war_paint };
            let mut members: Vec<&Member> = war.sides[side].iter().collect();
            members.sort_by_key(|member| (Some(member.slot) != leads[position], member.first));
            for member in members {
                let lane_key = format!("{war_key}:{}:{}", side, member.key);
                let mut lane = b.lane(&lane_key, member.name.clone()).within(&war_key);
                if member.first > war.first {
                    lane = lane.sub(sentence(format!("Joined {}", format_day(member.first)))).sub_days(member.first, None);
                }
                if let Some(paint) = member.paint {
                    lane = lane.swatch(paint);
                }
                if let Some(art) = member.art.clone() {
                    lane.flag(art);
                }
                for piece in &member.runs {
                    let piece_end = piece.end.map(|end| end.max(piece.start));
                    let id = format!("{}@{}", piece.start, piece.id);
                    let run = if piece_end == Some(piece.start) { b.event(&lane_key, &id, piece.start) } else { b.run(&lane_key, &id, piece.start, piece_end) };
                    run.fact(SIDE, sentence(titles[position].to_owned())).paint(paint).since(since(piece.held_before)).until(until(piece.unseen));
                }
            }
        }
    }
    b.build().map_err(views::not_built)
}

struct CountryLane {
    key: String,
    first: i32,
    name: TextValue,
    paint: Option<Paint>,
    art: Option<Art>,
    wars: Vec<(String, usize, bool, Run)>,
}

fn project_countries(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, views::Blocked> {
    let Replayed { runs, gaps, first, hour, dark } = replay(slice, hour).map_err(views::not_recorded)?;
    let countries = Labels::of(beside);
    let book = Book::of(beside);
    let wars = entries(&runs, &countries, hour);
    let by_side = options.choice(COLOUR.name) == BY_SIDE;
    let mut lanes: BTreeMap<String, CountryLane> = BTreeMap::new();
    for (ordinal, war) in wars.iter().enumerate() {
        let attacks = book.wars.get(&war.id).and_then(|entry| entry.attacks);
        let Oriented { order, .. } = oriented(attacks);
        for (position, &side) in order.iter().enumerate() {
            for member in &war.sides[side] {
                let lane = lanes.entry(member.key.clone()).or_insert_with(|| CountryLane {
                    key: member.key.clone(),
                    first: member.first,
                    name: member.name.clone(),
                    paint: member.paint,
                    art: member.art.clone(),
                    wars: Vec::new(),
                });
                lane.first = lane.first.min(member.first);
                for run in &member.runs {
                    lane.wars.push((war.id.clone(), if by_side { position } else { ordinal }, war.ongoing && run.end.is_none(), *run));
                }
            }
        }
    }
    let mut lanes: Vec<CountryLane> = lanes.into_values().collect();
    lanes.sort_by(|a, b| a.first.cmp(&b.first).then_with(|| a.key.cmp(&b.key)));
    let mut b = TimelineBuilder::new(hour, first);
    b.placed(views::chart::legend_at(options)).hidden(&views::chart::hidden(options));
    if let Some(hours) = views::chart::trailing(options) {
        b.trailing(hours);
    }
    if lanes.is_empty() {
        empty(&mut b, dark, gaps.is_empty());
    }
    for g in gaps.into_iter().filter(|g| g.last.is_none_or(|l| l >= first)) {
        b.gap(g.first.max(first), g.last, g.kind, g.reason);
    }
    if by_side && !lanes.is_empty() {
        b.legend(sentence("Attacker".to_owned()), Some(ATTACKER_PAINT));
        b.legend(sentence("Defender".to_owned()), Some(DEFENDER_PAINT));
    }
    for lane in lanes {
        let ongoing = lane.wars.iter().filter(|(_, _, open, _)| *open).map(|(war, ..)| war).collect::<std::collections::BTreeSet<_>>().len();
        let fought = lane.wars.iter().map(|(war, ..)| war).collect::<std::collections::BTreeSet<_>>().len();
        let sub = if ongoing > 0 { format!("{} Ongoing", widget_data::format::counted(ongoing, "War", "Wars")) } else { widget_data::format::counted(fought, "War", "Wars") };
        let lane_key = format!("country:{}", lane.key);
        let mut row = b.lane(&lane_key, lane.name.clone()).sub(sentence(sub));
        if let Some(paint) = lane.paint {
            row = row.swatch(paint);
        }
        if let Some(art) = lane.art.clone() {
            row.flag(art);
        }
        for (war, colour, _, run) in &lane.wars {
            let end = run.end.map(|end| end.max(run.start));
            let id = format!("{war}:{}", run.start);
            let paint = if by_side { side_paint(*colour) } else { Paint::Series(u8::try_from(colour % 20).unwrap_or(0)) };
            let made = if end == Some(run.start) { b.event(&lane_key, &id, run.start) } else { b.run(&lane_key, &id, run.start, end) };
            made.label(book.label(war)).paint(paint).since(since(run.held_before)).until(until(run.unseen));
        }
    }
    b.build().map_err(views::not_built)
}

fn quiet_step(slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let first = slice.window.first;
    let target = hour.min(slice.through).max(first);
    let base = model.hour;
    let has_open_gap = model.spec.0.gaps.last().is_some_and(|g| g.last.is_none());
    let tenancy_moved = Labels::of(beside).tenancy().is_some_and(|t| t.changes_in(base, target));
    let quiet = target >= base
        && !has_open_gap
        && !tenancy_moved
        && gains.iter().filter(|(h, _)| *h > base && *h <= target).all(|(_, gain)| match gain {
            Gain::History { records, .. } => records.is_empty(),
            Gain::Series(_) | Gain::Log { .. } => false,
        });
    if quiet {
        let delta = TimelineDelta { hour: (target != base).then_some(target), ..TimelineDelta::default() };
        return model.apply(&delta).map_err(views::not_built);
    }
    Err(views::not_recorded("wars changed"))
}

fn step_wars(_options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    quiet_step(slice, beside, model, gains, hour)
}

fn step_countries(_options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    quiet_step(slice, beside, model, gains, hour)
}

pub static GANTT: View = View {
    kind: "wars",
    view: "gantt",
    title: "Wars Timeline",
    group: "Diplomacy",
    label: "Wars",
    family: Family::Timeline,
    reads: READS,
    options: WAR_OPTIONS,
    choose: None,
    program: Program::Timeline(Stepping { project: project_wars, step: step_wars, trailing: views::chart::trailing }),
};

pub static COUNTRIES: View = View {
    kind: "wars",
    view: "countries",
    title: "Wars Timeline",
    group: "Diplomacy",
    label: "Countries",
    family: Family::Timeline,
    reads: READS,
    options: COUNTRY_OPTIONS,
    choose: None,
    program: Program::Timeline(Stepping { project: project_countries, step: step_countries, trailing: views::chart::trailing }),
};
