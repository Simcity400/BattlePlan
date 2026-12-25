use crate::given::{RawColumn, RawRow, RawTable, a_rate, a_status, an_icon, fixed, known};
use crate::p::Draws;
use scene_marks::Color;
use scene_style::{ColourRole, Density};
use std::sync::Arc;
use widget_core::drill::{Into as Way, Sibling};
use widget_core::frame::Total;
use widget_core::model::{Darkness, Paint, RowKey};
use widget_core::tooltip::Tone as TipTone;
use widget_core::value::{Bound, Direction, Reason};
use widget_core::{Art, Drillable, Fixed, Format, NumberFormat, Percent, Text, TextValue, Value};
use widget_models::table::model::{Gap, LogLook, Media, PairCell, Restates, Stored, Summary, SummaryPart, Visibility};
use widget_models::table::{
    Band, BarsMode, Collect, Detail, Empty, Feed, Figure, FlagList, Fold, Glyph, Group, HeadGroup, Icons, Kind, Look, MarkCell, Narrow, NarrowMode, Order, Paged, Pane, Part, Ranks, RowInfo, Segment, StatusMark, Subject, TableCell, TableSpec, TipFigure, TipLine,
    Tone, Who, Width,
};

pub const COUNTRIES: [(&str, &str); 24] = [
    ("GER", "German Reich"), ("SOV", "Soviet Union"), ("ENG", "United Kingdom"), ("USA", "United States of America"), ("FRA", "France"), ("ITA", "Italy"), ("JAP", "Japan"), ("CHI", "Nationalist China"), ("PRC", "Communist China"), ("RAJ", "British Raj"), ("CAN", "Dominion of Canada"),
    ("AST", "Australia"), ("NZL", "New Zealand"), ("SAF", "South Africa"), ("POL", "Poland"), ("ROM", "Romania"), ("HUN", "Hungary"), ("BUL", "Bulgaria"), ("YUG", "Yugoslavia"), ("GRE", "Greece"), ("TUR", "Turkey"), ("SWE", "Sweden"), ("NOR", "Norway"), ("XXX", "X"),
];
pub const THINGS: [&str; 20] = [
    "1st Panzer Division", "2nd Panzer Division", "Hood ( sunk )", "Infantry - Motorised", "Großdeutschland", "HMS Hood", "HMS Hood (sunk)", "12", "1,234", "Soviet Volunteers", "½ track", "A / B / C", "Operation Barbarossa Has Begun In The East", "Won", "None", "Medium Tank III", "Light Cruiser", "Kriegsmarine High Seas Fleet", "Li",
    "Gewehr 98k",
];
pub const LABELS: [&str; 16] = ["Divisions", "Manpower", "Losses", "Fuel", "Won", "Industrial Capacity", "Win rate", "Balance", "Research Slots", "Date", "Template", "Steel (t)", "Air Superiority Missions Flown", "XP", "Stability", "Units"];
const UNITS: [&str; 6] = ["t", "%", "divisions", "Units", "Factories", " "];

fn pick<T: Copy>(d: &mut Draws, all: &[T]) -> T {
    all[d.below(all.len() as u64) as usize]
}
fn why(d: &mut Draws) -> Reason {
    Reason::new(pick(d, &["Not in this recording", "The recorder was not there yet", "Only the player's own country is known"])).unwrap()
}
fn amount(d: &mut Draws) -> Fixed {
    match d.below(8) {
        0 => Fixed::integer(0),
        1 | 2 => Fixed::integer(d.below(60) as i128),
        3 => Fixed::integer(d.below(20_000) as i128),
        4 => Fixed::integer(d.below(90_000_000) as i128),
        5 => Fixed::from_i64(d.below(100_000) as i64, 2).unwrap(),
        6 => Fixed::from_i64(-(d.below(50_000) as i64), 1).unwrap(),
        _ => Fixed::from_i64(d.below(1_000_000) as i64, 4).unwrap(),
    }
}
fn missing(d: &mut Draws, x: Fixed) -> Value {
    match d.below(6) {
        0 => Value::partial(x, why(d), Bound::Partial),
        1 => Value::partial(x, why(d), Bound::AtLeast),
        2 | 3 => Value::NotRecorded(why(d)),
        4 => Value::NotApplicable(why(d)),
        _ => Value::Pending(why(d)),
    }
}
fn seldom_missing(d: &mut Draws, x: Fixed) -> Value {
    if d.one_in(20) { missing(d, x) } else { Value::known(x) }
}
pub fn a_value(d: &mut Draws, calm: bool) -> Value {
    let x = amount(d);
    if calm { Value::known(x) } else { seldom_missing(d, x) }
}
fn a_share(d: &mut Draws) -> Value {
    let x = Fixed::from_i64(d.below(1001) as i64, 3).unwrap();
    seldom_missing(d, x)
}
fn a_text(d: &mut Draws, words: &str) -> TextValue {
    if !d.one_in(25) {
        return known(words);
    }
    match d.below(4) {
        0 => TextValue::Partial { text: Text::new(words).unwrap(), reason: why(d), bound: Bound::Partial },
        1 => TextValue::NotRecorded(why(d)),
        2 => TextValue::NotApplicable(why(d)),
        _ => TextValue::Pending(why(d)),
    }
}
fn an_art(d: &mut Draws) -> Art {
    let n = d.below(24);
    match d.below(12) {
        0 => Art::missing("abc", "gone"),
        _ => Art::new(format!("p{n}"), if d.one_in(3) { "" } else { "ab" }),
    }
}
fn a_flag(d: &mut Draws, tag: &str) -> Art {
    if d.one_in(20) { Art::missing(tag, "Flag Not Recorded") } else { Art::new(format!("flag-chain/1/p{}", d.below(24)), tag) }
}
fn a_paint(d: &mut Draws) -> Paint {
    match d.below(3) {
        0 => Paint::Recorded(Color(d.next() as u32 | 0xff00_0000)),
        1 => Paint::Role(ColourRole::ALL[d.below(97) as usize]),
        _ => Paint::Series(d.below(12) as u8),
    }
}
fn a_format(d: &mut Draws) -> Format {
    match d.below(14) {
        0..=3 => Format::Integer,
        4 => Format::Decimal1,
        5 => Format::Percent2,
        6 | 7 => Format::Progress,
        8 => Format::RecordedPercent(d.below(3) as u8),
        9 => Format::WholePercent,
        10 => Format::Amount,
        11 => Format::ClockSeconds,
        _ => Format::Number(NumberFormat { decimals: d.below(3) as u8, fixed: d.one_in(3), signed: d.one_in(4), percent: [Percent::No, Percent::No, Percent::Fraction, Percent::Points][d.below(4) as usize], unit: d.one_in(4).then(|| "kt".into()) }),
    }
}
fn a_tone(d: &mut Draws) -> Tone {
    pick(d, &[Tone::Plain, Tone::Plain, Tone::Secondary, Tone::Muted, Tone::Accent, Tone::Positive, Tone::Negative, Tone::Warning, Tone::Grey])
}
fn a_tip(d: &mut Draws, keys: &[Arc<str>]) -> TipLine {
    let label: Arc<str> = if d.one_in(6) { "".into() } else { pick(d, &LABELS).into() };
    let figure = if d.one_in(2) { TipFigure::Value(a_value(d, false), if d.one_in(6) { Format::Date } else { a_format(d) }) } else { let words = pick(d, &THINGS); TipFigure::Text(a_text(d, words)) };
    let art = d.one_in(4).then(|| if d.one_in(2) { an_art(d) } else { a_flag(d, "GER") });
    let key = keys[d.below(keys.len() as u64) as usize].clone();
    TipLine {
        label,
        art,
        figure,
        tone: pick(d, &[TipTone::Default, TipTone::Default, TipTone::Accent, TipTone::Warning, TipTone::Positive, TipTone::Negative, TipTone::Muted]),
        indent: d.one_in(4),
        divider: d.one_in(6),
        strong: d.one_in(6),
        restates: match d.below(6) {
            0 => Some(Restates::Column(key)),
            1 => Some(Restates::Note(key)),
            2 => Some(Restates::Sub),
            _ => None,
        },
    }
}
fn a_split(d: &mut Draws) -> Vec<Segment> {
    let n = 1 + d.below(4);
    (0..n).map(|_| Segment { share: Fixed::from_i64(if d.one_in(5) { 0 } else { d.below(1000 / n as u64 + 1) as i64 }, 3).unwrap(), paint: a_paint(d), hatched: d.one_in(6) }).collect()
}
fn a_detail(d: &mut Draws) -> Detail {
    Detail { detail: pick(d, &["division", "ship"]).into(), name: "Details".into(), subject: format!("s{}", d.below(9)).into() }
}

fn a_look(d: &mut Draws, kind: Kind, at: usize, count: usize) -> Look {
    let mut look = Look::of(kind);
    look.priority = if d.one_in(3) { d.below(9) as u16 } else { at as u16 + 1 };
    if at == 0 && !d.one_in(4) || d.one_in(12) {
        look.pinned = true;
        look.hideable = false;
    }
    if d.one_in(8) {
        look.hideable = false;
    }
    if at > 0 && d.one_in(8) {
        look.visibility = pick(d, &[Visibility::Expanded, Visibility::Manual, Visibility::Hidden]);
    }
    if d.one_in(6) {
        look.sortable = false;
    }
    look.bars = d.one_in(3) && kind == Kind::Figure;
    look.led = d.one_in(3) && kind == Kind::Flags;
    if d.one_in(4) {
        look.short = Some(pick(d, &["Div", "MP", "Rate", "A Short One"]).into());
    }
    if d.one_in(12) {
        look.widest = Arc::from([Arc::from("88,888"), Arc::from("A Longest Name")]);
    }
    if d.one_in(3) {
        look.unit = Some(pick(d, &UNITS).into());
    }
    look.tone = if d.one_in(3) { a_tone(d) } else { Tone::Plain };
    if d.one_in(8) {
        look.balance = !look.balance;
    }
    look.head = match (kind, d.below(9)) {
        (Kind::Pair, _) => Some(HeadGroup::Pair("Sent".into(), "Lost".into())),
        (_, 0) => Some(HeadGroup::ShortOver),
        (_, 1) => Some(HeadGroup::Parts((0..1 + d.below(3)).map(|n| Part { label: pick(d, &["Attack", "Defence", "XP"]).into(), operator: (n > 0).then(|| "+".into()), missing: d.one_in(6).then(|| why(d)) }).collect())),
        _ => None,
    };
    look.narrow = pick(d, &[Narrow::Keep, Narrow::Keep, Narrow::Hide, Narrow::Primary, Narrow::Total]);
    look.width = pick(d, &[Width::Auto, Width::Auto, Width::Auto, Width::Slim, Width::Text, Width::Wide, Width::Cut]);
    if d.one_in(6) {
        look.grow = !look.grow;
    }
    if d.one_in(6) {
        look.names = !look.names;
    }
    look.trim_art = d.one_in(4) && kind == Kind::Who;
    if d.one_in(5) {
        look.icon = Some(an_art(d));
    }
    if at > 0 && d.one_in(16) {
        look.missing = Some(why(d));
    }
    if d.one_in(16) {
        look.partial = Some(why(d));
    }
    if d.one_in(20) && count > 1 {
        look.sort_by = Some(1 + d.below(count as u64) as u16);
    }
    if d.one_in(6) {
        look.inapplicable = Some(pick(d, &["", "Unknown", "Not Yet"]).into());
    }
    look
}
fn a_figure(d: &mut Draws, look: &Look, format: &Format, keys: &[Arc<str>], calm: bool) -> TableCell {
    let value = match look.kind {
        Kind::Share => a_share(d),
        Kind::Skill => { let x = Fixed::integer(d.below(10) as i128); seldom_missing(d, x) }
        _ if *format == Format::Progress || *format == Format::WholePercent => { let x = Fixed::integer(d.below(101) as i128); seldom_missing(d, x) }
        _ if *format == Format::Percent2 => a_share(d),
        _ => a_value(d, calm),
    };
    let mut own = Figure::of(value);
    if look.kind == Kind::OutOf || d.one_in(20) {
        own.of = Some(a_value(d, calm));
    }
    if d.one_in(3) {
        if d.one_in(4) {
            own.bar = Some(a_share(d));
        }
        if d.one_in(6) {
            own.sort = Some(a_value(d, true));
        }
        if d.one_in(3) {
            own.paint = Some(a_paint(d));
        }
        if d.one_in(4) {
            own.note = Text::new(pick(d, &["+12", "-3%", "per Day", "of 400"])).ok();
        }
        if d.one_in(8) {
            own.prefix = Text::new("ca.").ok();
        }
        if d.one_in(4) {
            own.art = Some(an_art(d));
        }
        if d.one_in(5) {
            own.split = a_split(d).into();
        }
        if d.one_in(4) {
            let n = 1 + d.below(3);
            own.tips = (0..n).map(|_| a_tip(d, keys)).collect();
        }
        if d.one_in(8) {
            own.tip_label = Some("In Words".into());
        }
        own.alert = d.one_in(6);
        own.strong = d.one_in(6);
        own.note_tone = if d.one_in(2) { a_tone(d) } else { Tone::Plain };
        if d.one_in(5) {
            own.mark = Some(a_tone(d));
        }
        if d.one_in(16) {
            own.band = Some(pick(d, &Band::run(3)));
        }
        if d.one_in(8) {
            own.format = Some(a_format(d));
        }
    }
    TableCell::Figure(own.into())
}
fn a_who(d: &mut Draws, words: &str, art: Option<Art>, rich: bool) -> Who {
    let mut own = Who::new(a_text(d, words));
    own.art = art;
    if rich {
        if d.one_in(3) {
            own.paint = Some(a_paint(d));
        }
        if d.one_in(8) {
            own.note = Text::new(pick(d, &["Leader", "since 1936", "2nd Army"])).ok();
        }
        if d.one_in(12) {
            let words = pick(d, &["Wehrmacht", "Fascism", "German Reich"]);
            own.sub = Some(a_text(d, words));
        }
    }
    own
}
fn a_country(d: &mut Draws) -> Who {
    let (tag, name) = pick(d, &COUNTRIES);
    let art = (!d.one_in(12)).then(|| a_flag(d, tag));
    a_who(d, name, art, false)
}
struct Style {
    who_art: u64,
    calm: bool,
    span: i32,
}
fn a_cell(d: &mut Draws, column: &RawColumn, keys: &[Arc<str>], hour: i32, style: &Style, name: &(String, Option<Art>)) -> TableCell {
    let look = &column.look;
    match look.kind {
        Kind::Text => {
            let words = if d.one_in(3) { name.0.as_str() } else { pick(d, &THINGS) };
            TableCell::Text(a_text(d, words), None)
        }
        Kind::Who => {
            let words = if d.one_in(8) { pick(d, &THINGS) } else { name.0.as_str() };
            let art = if style.who_art == 0 { None } else if style.who_art == 1 { name.1.clone() } else { Some(an_art(d)) };
            TableCell::Who(Box::new(a_who(d, words, art, true)))
        }
        Kind::Flags => {
            if d.one_in(25) {
                return TableCell::Flags(FlagList::Absent(Value::NotRecorded(why(d))));
            }
            let n = [0, 1, 1, 2, 2, 3, 7, 12][d.below(8) as usize];
            let noted = d.one_in(8);
            let all: Vec<Who> = (0..n).map(|_| { let mut own = a_country(d); if noted && d.one_in(2) { own.note = Text::new("joined").ok(); } own }).collect();
            TableCell::Flags(FlagList::Listed(all.into(), None))
        }
        Kind::Icons => {
            if d.one_in(25) {
                return TableCell::Icons(Icons::Absent(Value::NotRecorded(why(d))));
            }
            let n = d.below(6);
            let dated = d.one_in(5);
            TableCell::Icons(Icons::Listed((0..n).map(|_| { let art = an_art(d); let words = pick(d, &THINGS); an_icon(art, words, d.one_in(3).then(|| d.below(5) as u32), dated.then(|| known(["1 May 1940", "2 May 1940"][d.below(2) as usize]))) }).collect(), None))
        }
        Kind::Date => {
            let x = Fixed::integer(i128::from(hour - d.below(style.span as u64) as i32));
            TableCell::Hour(seldom_missing(d, x))
        }
        Kind::WinRate => {
            let (a, b) = (Fixed::integer(d.below(40) as i128), Fixed::integer(d.below(40) as i128));
            a_rate(seldom_missing(d, a), seldom_missing(d, b))
        }
        Kind::Status => {
            let words = pick(d, &["Won", "Lost", "Ongoing", "Not Recorded Yet"]);
            TableCell::Status(Box::new(a_status(a_text(d, words), pick(d, &[StatusMark::Dot, StatusMark::Outline, StatusMark::Fill, StatusMark::Half, StatusMark::Cross, StatusMark::Dash, StatusMark::Won, StatusMark::Lost]), a_tone(d))))
        }
        Kind::Action => if d.one_in(4) { TableCell::Blank } else { TableCell::Action(Text::new(pick(d, &["Open", "Show All"])).unwrap()) },
        Kind::Pair => TableCell::Pair(Box::new(PairCell { a: a_value(d, style.calm), b: a_value(d, style.calm), split: if d.one_in(2) { a_split(d).into() } else { Arc::default() } })),
        Kind::Mark => match d.below(4) {
            0 => TableCell::Blank,
            1 => TableCell::Mark(MarkCell::Art(an_art(d))),
            2 => TableCell::Mark(MarkCell::Tile(an_art(d))),
            _ => TableCell::Mark(MarkCell::Glyph(pick(d, &[Glyph::Helmet, Glyph::Place, Glyph::Loss, Glyph::Transfer]))),
        },
        _ if look.subject.is_some() && d.one_in(4) => { let words = pick(d, &THINGS); TableCell::Text(a_text(d, words), None) }
        _ => a_figure(d, look, &column.format, keys, style.calm),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Ranking,
    Tree,
    Log,
    Events,
    Subjects,
    Few,
}
fn some_columns(d: &mut Draws, shape: Shape) -> Vec<RawColumn> {
    let first = match shape {
        Shape::Log => if d.one_in(6) { Kind::Who } else { Kind::Date },
        Shape::Subjects => Kind::Text,
        _ => pick(d, &[Kind::Who, Kind::Who, Kind::Who, Kind::Text, Kind::Mark, Kind::Status]),
    };
    let more = match shape {
        Shape::Few => d.below(3),
        Shape::Subjects => 1 + d.below(4),
        _ => 1 + d.below(9),
    };
    let mut kinds = vec![first];
    if shape == Shape::Log {
        kinds.push(pick(d, &[Kind::Who, Kind::Text]));
    }
    let common = [Kind::Figure, Kind::Figure, Kind::Figure, Kind::Figure, Kind::OutOf, Kind::Track, Kind::Share, Kind::TwoWay, Kind::Shaded, Kind::Skill, Kind::Text, Kind::Who, Kind::Flags, Kind::Icons, Kind::Date, Kind::WinRate, Kind::Status, Kind::Action, Kind::Pair, Kind::Mark];
    let same = d.one_in(3);
    for _ in 0..more {
        kinds.push(if shape == Shape::Subjects || same && !d.one_in(3) { Kind::Figure } else { pick(d, &common) });
    }
    let (unit, count) = (pick(d, &UNITS), kinds.len());
    let shared = a_format(d);
    let mut columns: Vec<RawColumn> = kinds
        .iter()
        .enumerate()
        .map(|(at, &kind)| {
            let mut look = a_look(d, kind, at, count);
            let mut format = a_format(d);
            if same && kind == Kind::Figure {
                look.unit = Some(unit.into());
                format = shared.clone();
                look.bars |= d.one_in(2);
            }
            if kind == Kind::Share {
                format = Format::Percent2;
            }
            if !matches!(kind, Kind::Figure | Kind::OutOf | Kind::Track | Kind::Share | Kind::TwoWay | Kind::Shaded | Kind::Skill | Kind::Pair) {
                format = Format::Integer;
            }
            if shape == Shape::Subjects && at > 0 {
                let label = pick(d, &THINGS);
                look.subject = Some(Subject {
                    art: d.maybe(an_art),
                    flag: d.one_in(2).then(|| a_flag(d, "GER")),
                    sub: d.maybe(|d| pick(d, &["Germany 1941", "United States"]).into()),
                    short: d.one_in(2).then(|| "GER".into()),
                    mark: (at == 1 && d.one_in(2)).then(|| "Baseline".into()),
                    detail: d.one_in(3).then(|| a_detail(d)),
                });
                look.visibility = Visibility::Default;
                return RawColumn { key: format!("c{at}").into(), label: format!("{label} {at}").into(), format, look, absent: None };
            }
            let label = if d.one_in(14) { "" } else { pick(d, &LABELS) };
            let absent = d.one_in(8).then(|| match d.below(4) {
                0 => Value::Zero,
                1 => Value::NotApplicable(why(d)),
                _ => Value::NotRecorded(why(d)),
            });
            RawColumn { key: format!("c{at}").into(), label: label.into(), format, look, absent }
        })
        .collect();
    let kinds: Vec<Kind> = columns.iter().map(|own| own.look.kind).collect();
    let sorted_by: Vec<bool> = columns.iter().map(|own| own.look.sort_by.is_some()).collect();
    for (at, own) in columns.iter_mut().enumerate() {
        if let Some(by) = own.look.sort_by {
            let to = usize::from(by) - 1;
            if (to == at || to >= kinds.len() || sorted_by[to] || !kinds[to].sortable()) && !d.one_in(12) {
                own.look.sort_by = None;
            }
        }
    }
    columns
}
fn event_columns(d: &mut Draws) -> Vec<RawColumn> {
    let mut out = Vec::new();
    for (key, kind) in [("title", Kind::Who), ("actor", Kind::Who), ("chosen", Kind::Text), ("targets", Kind::Flags), ("seen", Kind::Flags), ("kind", Kind::Text)] {
        if key != "title" && d.one_in(5) {
            continue;
        }
        out.push(RawColumn { key: key.into(), label: pick(d, &LABELS).into(), format: Format::Integer, look: Look { priority: out.len() as u16 + 1, ..Look::of(kind) }, absent: Some(Value::NotApplicable(why(d))) });
    }
    out
}
fn an_event_row(d: &mut Draws, columns: &[RawColumn]) -> Vec<Option<TableCell>> {
    columns
        .iter()
        .map(|own| {
            (!d.one_in(3) || &*own.key == "title").then(|| match &*own.key {
                "title" => {
                    let words = pick(d, &["The Molotov-Ribbentrop Pact", "‹adjective› Reich Annexes Austria", "Danzig or War", "Fall of France", "A Very Long Title Of An Event That Nobody Can Read At Once Because It Goes On"]);
                    let art = d.maybe(|d| if d.one_in(3) { a_flag(d, "GER") } else { an_art(d) });
                    TableCell::Who(Box::new(a_who(d, words, art, false)))
                }
                "actor" => TableCell::Who(Box::new(a_country(d))),
                "chosen" => { let words = pick(d, &["Accept", "We shall never surrender to them"]); TableCell::Text(a_text(d, words), None) }
                "kind" => TableCell::Text(known("Focus"), None),
                _ => { let n = [0, 1, 1, 2, 5, 14][d.below(6) as usize]; TableCell::Flags(FlagList::Listed((0..n).map(|_| a_country(d)).collect(), None)) }
            })
        })
        .collect()
}
fn a_row(d: &mut Draws, at: usize, shape: Shape, columns: &[RawColumn], keys: &[Arc<str>], hour: i32, style: &Style, span: i32) -> RawRow {
    let country = shape != Shape::Log && style.who_art == 1;
    let (key, name) = if country && at < COUNTRIES.len() {
        let (tag, words) = COUNTRIES[at];
        (tag.to_owned(), (words.to_owned(), (!d.one_in(10)).then(|| if d.one_in(3) { Art::new(format!("p{}", d.below(24)), tag) } else { a_flag(d, tag) })))
    } else {
        (format!("r{at}"), (pick(d, &THINGS).to_owned(), d.maybe(an_art)))
    };
    let mut info = RowInfo::named(known("A Name Of Its Own"));
    if country && !d.one_in(6) {
        info.country = Some(key.as_str().into());
    }
    let cells = if shape == Shape::Events { an_event_row(d, columns) } else { columns.iter().map(|own| (own.absent.is_none() || !d.one_in(4)).then(|| a_cell(d, own, keys, hour, style, &name))).collect() };
    if matches!(shape, Shape::Log | Shape::Events) && !d.one_in(20) || d.one_in(12) {
        info.hour = Some(hour - span * (60 - at.min(60) as i32) / 8 - d.below(9) as i32);
    }
    info.muted = d.one_in(12);
    info.live = shape == Shape::Log && at > 6 && d.one_in(2);
    if d.one_in(10) {
        info.detail = Some(a_detail(d));
    }
    if d.one_in(14) {
        info.tip_title = Some("Another Title".into());
    }
    if d.one_in(10) {
        info.tip_note = Some("What it is good for.".into());
    }
    if d.one_in(6) {
        let n = 1 + d.below(3);
        info.tips = (0..n).map(|_| a_tip(d, keys)).collect();
    }
    if d.one_in(30) {
        info.band = Some(Arc::from([Arc::from("Reich"), Arc::from(""), Arc::from("Italy And Others")]));
    }
    if d.one_in(30) {
        info.reveal = Some(hour + d.below(5) as i32 - 2);
    }
    RawRow { key, named: d.one_in(6), info, cells }
}
fn a_way(d: &mut Draws, name: &str) -> Way {
    Way { ids: vec!["t:GER".into()], name: name.into(), title: name.into(), view: d.one_in(3).then(|| Sibling { view: "over-time".into(), options: Vec::new(), hour: d.one_in(2).then_some(9) }) }
}

pub fn a_table(d: &mut Draws, hour: i32) -> RawTable {
    let shape = pick(d, &[Shape::Ranking, Shape::Ranking, Shape::Ranking, Shape::Ranking, Shape::Tree, Shape::Tree, Shape::Log, Shape::Log, Shape::Events, Shape::Subjects, Shape::Few]);
    let is_log = matches!(shape, Shape::Log | Shape::Events);
    let columns = if shape == Shape::Events { event_columns(d) } else { some_columns(d, shape) };
    let keys: Vec<Arc<str>> = columns.iter().map(|own| own.key.clone()).collect();
    let style = Style { who_art: d.below(4).min(2), calm: d.one_in(3), span: [3, 40, 4000, 40_000][d.below(4) as usize] };
    let n = [0, 1, 2, 5, 9, 14, 24, 40, 90][d.below(9) as usize];
    let mut rows: Vec<RawRow> = (0..n).map(|at| a_row(d, at, shape, &columns, &keys, hour, &style, style.span.min(400))).collect();
    let mut spec = TableSpec { order: if is_log { Order::Product } else { Order::Sorted }, bars: if is_log { BarsMode::Off } else { BarsMode::Sorted }, ..TableSpec::default() };
    if is_log {
        spec.log = Some(LogLook { by_date: !d.one_in(4), feed: (shape == Shape::Events).then(|| pick(d, &[Feed::Day, Feed::Cards])) });
    }
    if shape == Shape::Tree {
        a_tree(d, &mut rows);
    }
    let sortable: Vec<usize> = (0..columns.len()).filter(|&at| columns[at].look.kind.sortable()).collect();
    let by = (!sortable.is_empty()).then(|| (sortable[d.below(sortable.len() as u64) as usize] as u16 + 1, if d.one_in(4) { Direction::Ascending } else { Direction::Descending }));
    match d.below(10) {
        0 if !is_log => spec.order = Order::ProductTies,
        1 => spec.order = Order::Product,
        2 | 3 if is_log => spec.order = Order::Sorted,
        4 if !is_log => {
            spec.order = Order::Stored;
            spec.stored = Some(Stored { option: "sort".into(), reverse: "reverse".into(), reversed: d.one_in(2), columns: keys.iter().take(3).map(|key| (key.clone(), format!("by-{key}").into())).collect() });
        }
        _ => {}
    }
    spec.sort = by.filter(|_| !d.one_in(6));
    spec.ranks = if is_log { Ranks::Off } else { pick(d, &[Ranks::Off, Ranks::Off, Ranks::On, Ranks::Markers, Ranks::Markers]) };
    if d.one_in(3) {
        spec.density = pick(d, &[Density::Compact, Density::Normal, Density::Comfortable]);
    }
    if d.one_in(3) {
        spec.bars = pick(d, &[BarsMode::Off, BarsMode::Sorted, BarsMode::All]);
    }
    if d.one_in(10) {
        spec.narrow = NarrowMode::Scroll;
    }
    if d.one_in(10) && shape != Shape::Events {
        spec.media = Some(Media::Standard);
        if let Some(at) = columns.iter().position(|own| own.look.kind == Kind::Who) && d.one_in(2) {
            spec.media = Some(Media::Landscape { column: at + 1 });
        }
    }
    spec.head = !(d.one_in(10) || shape == Shape::Events);
    if d.one_in(3) {
        spec.top = Some([1, 3, 5, 10, 20][d.below(5) as usize]);
    }
    if d.one_in(6) && shape != Shape::Events {
        let groups = 1 + d.below(3);
        spec.groups = (0..groups).map(|at| Group { key: format!("g{at}").into(), art: d.one_in(3).then(|| an_art(d)), label: { let words = pick(d, &THINGS); a_text(d, words) }, order: d.below(3) as i64 }).collect();
        for row in &mut rows {
            row.info.group = d.maybe(|d| d.below(groups) as u16);
        }
    }
    if d.one_in(6) && shape != Shape::Events {
        let panes = 1 + d.below(3);
        spec.panes = (0..panes).map(|at| Pane { key: format!("p{at}").into(), title: { let words = if d.one_in(3) { "Pane" } else { pick(d, &COUNTRIES).1 }; a_text(d, words) }, art: d.maybe(|d| if d.one_in(3) { an_art(d) } else { a_flag(d, "GER") }) }).collect();
        for row in &mut rows {
            row.info.pane = d.maybe(|d| d.below(panes) as u16);
        }
    }
    if is_log && d.one_in(3) || d.one_in(12) {
        let gaps = 1 + d.below(4);
        spec.gaps = (0..gaps).map(|at| { let first = hour - d.below(style.span as u64 * 8 + 9) as i32 - at as i32 * 7; Gap { first, last: first + d.below(90) as i32, kind: pick(d, &[Darkness::Gap, Darkness::Gap, Darkness::Blind, Darkness::Varies, Darkness::Load]), reason: why(d) } }).collect();
        if !d.one_in(12) {
            let mut firsts = Vec::new();
            spec.gaps = spec.gaps.iter().filter(|own| { let is_new = !firsts.contains(&own.first); firsts.push(own.first); is_new }).cloned().collect();
        }
    }
    if let Some(row) = rows.get(d.below(n.max(1) as u64) as usize) && d.one_in(3) {
        spec.followed = Some(RowKey::from(row.key.as_str()));
    }
    spec.emphasis = !d.one_in(4);
    if d.one_in(8) {
        spec.warnings = Arc::from([Arc::from("Only one country was watched")]);
    }
    if d.one_in(2) {
        spec.empty = Some(Empty { message: "No divisions yet".into(), unavailable: d.one_in(4), unfiltered: None });
    }
    if n == 0 && d.one_in(6) {
        spec.refused = Some("This recording cannot say it".into());
    }
    if d.one_in(8) {
        spec.end_note = Some("4 Of 9 Divisions".into());
    }
    if d.one_in(2) {
        spec.title = Some(if d.one_in(3) { "Pane" } else { "Divisions" }.into());
    }
    if shape == Shape::Subjects && d.one_in(2) || d.one_in(12) {
        let parts = 1 + d.below(4);
        spec.summary = Some(Arc::new(Summary { first: hour - 900, last: hour, unit: "losses".into(), total: Value::known(Fixed::integer(5000)), parts: (0..parts).map(|at| SummaryPart { label: format!("{} {at}", pick(d, &["Combat", "Attrition"])).into(), paint: a_paint(d), value: { let x = Fixed::integer(d.below(2000) as i128); seldom_missing(d, x) } }).collect() }));
    }
    if is_log && d.one_in(4) {
        let (newer, older) = (d.below(60), d.below(60));
        spec.paged = (newer > 0 || older > 0).then_some(Paged { newer, older });
    }
    if d.one_in(4) {
        spec.noun = Some(("Division".into(), "Divisions".into()));
    }
    if d.one_in(8) {
        spec.foot_unit = Some("in Thousands".into());
    }
    if d.one_in(8) {
        let mut parts: Vec<(Arc<str>, Way)> = rows.iter().filter(|_| d.one_in(2)).map(|row| row.key.as_str().into()).collect::<Vec<Arc<str>>>().into_iter().map(|key| { let way = a_way(d, &key); (key, way) }).collect();
        if d.one_in(3) {
            parts.push((keys[keys.len() - 1].clone(), a_way(d, "Head")));
        }
        spec.drill = Some(Drillable { parts, ..Drillable::default() });
    }
    if d.one_in(8) {
        spec.total = Some(Total { value: a_value(d, false), format: a_format(d), unit: d.one_in(2).then(|| "Losses".into()), out: d.one_in(4).then(|| a_value(d, false)) });
    }
    if shape == Shape::Subjects && !d.one_in(3) {
        spec.picks = Some("templates".into());
    }
    RawTable { hour, log: is_log.then(|| d.one_in(4).then(|| 1 + d.below(30) as u32)), spec, columns, rows }
}
fn a_tree(d: &mut Draws, rows: &mut [RawRow]) {
    let n = rows.len();
    for at in 1..n {
        if d.one_in(4) {
            continue;
        }
        let parent = if d.one_in(2) { at - 1 } else { d.below(at as u64) as usize };
        rows[at].info.parent = Some(RowKey::from(rows[parent].key.as_str()));
        rows[parent].info.branch = !d.one_in(8);
        rows[parent].info.open = d.one_in(2);
        if d.one_in(3) {
            rows[at].cells = rows[parent].cells.clone();
        }
        if d.one_in(12) {
            rows[at].info.fold = Some(Fold::More(1 + d.below(3) as u16));
        } else if d.one_in(8) {
            rows[at].info.fold = Some(Fold::Fewer);
        }
        if rows[at].info.fold.is_some() && d.one_in(2) {
            rows[at].info.detail = Some(a_detail(d));
        }
        if d.one_in(5) {
            rows[at].info.collect = Some(Collect { into: "compare".into(), option: "divisions".into() });
        }
    }
    if n > 3 && d.one_in(40) {
        rows[1].info.parent = Some(RowKey::from("nobody"));
    }
}

fn alike(d: &mut Draws, table: &mut RawTable) {
    if table.columns.is_empty() {
        return;
    }
    let at = d.below(table.columns.len() as u64) as usize;
    let column = &mut table.columns[at];
    let words = pick(d, &["Won", "None", "Won By Points", "Date", "1st Panzer Division"]);
    let made = match column.look.kind {
        Kind::Text => TableCell::Text(known(words), None),
        Kind::Who => TableCell::Who(Box::new(Who::new(known(words)))),
        Kind::Status => TableCell::Status(Box::new(a_status(known(words), StatusMark::Dot, Tone::Plain))),
        Kind::Figure | Kind::Shaded | Kind::TwoWay | Kind::OutOf => {
            for row in &mut table.rows {
                let x = Fixed::integer((1 + d.below(30)) as i128 * 111);
                let own = if d.one_in(2) { Fixed::integer(-(1 + d.below(30) as i128) * 111) } else { x };
                row.cells[at] = Some(TableCell::Figure(Figure::of(Value::known(own)).into()));
            }
            return;
        }
        _ => return,
    };
    if d.one_in(2) {
        column.label = pick(d, &["Won", "Date", "won or lost"]).into();
    }
    for row in &mut table.rows {
        row.cells[at] = Some(made.clone());
    }
}
pub fn finish(d: &mut Draws, table: &mut RawTable) {
    if d.one_in(4) && table.spec.log.is_none_or(|log| log.feed.is_none()) {
        alike(d, table);
    }
    let trees = table.rows.iter().any(|row| row.info.parent.is_some());
    for row in &mut table.rows {
        if !trees && table.log.is_none() && d.one_in(20) {
            row.info.total = true;
        }
        if row.info.collect.is_none() && d.one_in(40) {
            row.info.collect = Some(Collect { into: "compare".into(), option: "divisions".into() });
        }
    }
}
pub fn later(d: &mut Draws, before: &RawTable) -> RawTable {
    let mut next = before.clone();
    next.hour += [0, 1, 1, 1, 24, 700][d.below(6) as usize];
    if d.one_in(9) {
        let mut other = a_table(d, next.hour);
        finish(d, &mut other);
        return other;
    }
    let keys: Vec<Arc<str>> = next.columns.iter().map(|own| own.key.clone()).collect();
    let style = Style { who_art: d.below(4).min(2), calm: true, span: 40 };
    let columns = next.columns.clone();
    let events = next.spec.log.is_some_and(|log| log.feed.is_some());
    for row in &mut next.rows {
        for (cell, column) in row.cells.iter_mut().zip(&columns) {
            if cell.is_some() && !events && column.look.kind.numeric() && d.one_in(3) {
                *cell = Some(a_cell(d, column, &keys, before.hour, &style, &("Name".to_owned(), None)));
            }
        }
        if d.one_in(30) {
            row.info.muted = !row.info.muted;
        }
    }
    if d.one_in(3) && !next.rows.is_empty() && next.rows.iter().all(|row| row.info.parent.is_none()) {
        next.rows.remove(d.below(next.rows.len() as u64) as usize);
    }
    if d.one_in(3) {
        let shape = if events { Shape::Events } else if next.log.is_some() { Shape::Log } else { Shape::Ranking };
        let at = 60 + d.below(900) as usize;
        let mut row = a_row(d, at, shape, &columns, &keys, next.hour, &style, 40);
        if next.log.is_some() {
            row.info.hour = Some(next.hour);
        }
        if next.rows.iter().all(|own| own.key != row.key) {
            next.rows.push(row);
        }
    }
    if d.one_in(6) {
        next.spec.top = d.maybe(|d| 1 + d.below(20) as u32);
    }
    let _ = fixed;
    next
}
