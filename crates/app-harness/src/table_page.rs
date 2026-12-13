use scene_marks::{Fades, Patch};
use widget_core::model::Valid;
use scene_style::{Density, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_core::body::Subject;
use widget_core::model::Paint;
use widget_core::value::{Direction, Reason};
use widget_core::{Art, Body, Clock, Ctx, Fixed, Format, FrameContent, NumberFormat, Panel, Text, TextValue, TimeChip, Value};
use widget_table::{BarsMode, BuildError, Figure, Glyph, Kind, MarkCell, Status, StatusMark, TableBuilder, TableFamily, TableModel, TipLine, Tone, Who, Width};

use crate::family_page::{Flags, JAN_1936, NAMES, TAGS, wave};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableKind {
    Ranked,
    Flags,
    Grouped,
    Log,
    Panes,
}

pub const TABLES: [TableKind; 5] = [TableKind::Ranked, TableKind::Flags, TableKind::Grouped, TableKind::Log, TableKind::Panes];

fn known(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

fn reason(r: &str) -> Reason {
    Reason::new(r).expect("reason")
}

fn text(s: &str) -> TextValue {
    TextValue::Known(Text::new(s).expect("text"))
}

pub struct ScoreRow {
    pub tag: String,
    pub name: Option<String>,
    pub colour: u8,
    pub factories: Option<i64>,
    pub divisions: Option<i64>,
    pub partial: Option<String>,
}

pub struct ScoreboardReply {
    pub hour: i32,
    pub rows: Vec<ScoreRow>,
}

pub struct ScoreboardOptions {
    pub top: Option<u32>,
    pub followed: Option<String>,
}

pub fn scoreboard(reply: &ScoreboardReply, options: &ScoreboardOptions) -> Result<Valid<TableModel>, BuildError> {
    let mut t = TableBuilder::new(reply.hour);
    let country = t.who("country", "Country").pinned().widest(&["United Kingdom"]).id();
    let factories = t.figure("factories", "Factories", Format::Integer).bars().id();
    let divisions = t.figure("divisions", "Divisions", Format::Integer).bars().id();
    t.sort(factories, Direction::Descending).rank_markers().title("Scoreboard");
    for r in &reply.rows {
        let name = TextValue::from_option(r.name.as_deref(), reason("The recording holds no name for this country."));
        let who = Who::new(name).paint(Paint::Series(r.colour)).art(Art::new(format!("flag:{}", r.colour), r.tag.as_str()));
        let f = match (r.factories, &r.partial) {
            (Some(v), Some(p)) => Value::partial(Fixed::integer(i128::from(v)), reason(p), widget_core::value::Bound::Partial),
            (Some(v), None) => known(v),
            (None, _) => Value::NotRecorded(reason("Factories are not recorded for this country.")),
        };
        let d = r.divisions.map_or_else(|| Value::NotRecorded(reason("The army is not recorded.")), known);
        t.row(&r.tag).who(country, who).value(factories, f).value(divisions, d).country(&r.tag);
    }
    if let Some(n) = options.top {
        t.top(n);
    }
    if let Some(k) = &options.followed {
        t.follow(k);
    }
    t.build()
}

pub struct FeedEvent {
    pub id: String,
    pub hour: i32,
    pub country: Option<String>,
    pub title: String,
    pub live: bool,
}

pub struct EventFeedReply {
    pub hour: i32,
    pub before: u64,
    pub events: Vec<FeedEvent>,
    pub gaps: Vec<(i32, i32, String)>,
}

pub fn event_feed(reply: &EventFeedReply) -> Result<Valid<TableModel>, BuildError> {
    let mut t = TableBuilder::log(reply.hour, Some(256));
    let date = t.date("date", "Date").id();
    let kind = t.mark("kind", "").id();
    let country = t.who("country", "Country").absent(reason("The event names no country.")).id();
    let event = t.text("event", "Event").width(Width::Wide).priority(1).id();
    let open = t.action("open", "").id();
    t.dropped(reply.before).title("Event feed");
    for (first, last, why) in &reply.gaps {
        t.gap(*first, *last, widget_core::model::Darkness::Gap, reason(why));
    }
    for e in &reply.events {
        let mut r = t.row(&e.id).at(date, e.hour).mark(kind, MarkCell::Glyph(Glyph::Place)).label(event, &e.title).detail("event", "Event", &e.id).action(open, "View");
        if let Some(c) = &e.country {
            r = r.who(country, Who::named(c));
        }
        if e.live {
            r.live();
        }
    }
    t.build()
}

fn scoreboard_reply(hour: i32) -> ScoreboardReply {
    let rows = (0..16)
        .filter(|&e| !(e == 15 && ((hour - JAN_1936) / 400) % 2 == 1))
        .map(|e| ScoreRow {
            tag: TAGS[e].to_owned(),
            name: (e != 13).then(|| NAMES[e].to_owned()),
            colour: e as u8,
            factories: (e != 9).then(|| wave(e, hour, 120.0)),
            divisions: Some(wave(e + 3, hour, 40.0)),
            partial: (e == 4).then(|| "Two states unread".to_owned()),
        })
        .collect();
    ScoreboardReply { hour, rows }
}

fn feed_reply(hour: i32) -> EventFeedReply {
    let n = ((hour - JAN_1936).max(0) / 6) as usize;
    let titles = ["Border closed", "Treaty signed", "Pact entered", "Plan finished", "Province ceded", "Talks opened"];
    let first = n.saturating_sub(40);
    let events = (first..n)
        .map(|i| FeedEvent {
            id: format!("ev{i}"),
            hour: JAN_1936 + (i as i32) * 6,
            country: (i % 7 != 3).then(|| NAMES[i % 20].to_owned()),
            title: titles[i % titles.len()].to_owned(),
            live: i + 1 == n,
        })
        .collect();
    let g = JAN_1936 + 1500;
    EventFeedReply { hour, before: first as u64, events, gaps: vec![(g, g + 60, "The collector was paused.".to_owned())] }
}

pub fn model(kind: TableKind, hour: i32) -> Valid<TableModel> {
    let built = match kind {
        TableKind::Ranked => scoreboard(&scoreboard_reply(hour), &ScoreboardOptions { top: Some(12), followed: Some("ARV".into()) }),
        TableKind::Log => event_feed(&feed_reply(hour)),
        TableKind::Flags => {
            let mut t = TableBuilder::new(hour);
            let war = t.text("war", "War").width(Width::Text).id();
            let sides = t.flags("sides", "Participants").id();
            let losses = t.figure("losses", "Casualties", Format::Integer).bars().id();
            let share = t.figure_as("share", "Of all losses", Format::WholePercent, Kind::Share).id();
            let status = t.status("status", "Status").id();
            t.sort(losses, Direction::Descending).bars(BarsMode::All).density(Density::Comfortable);
            let wars = ["Arvenian War", "Belmar Crisis", "Cordia Liberation", "Dravian Uprising", "Estrel Border War"];
            let total: i64 = (0..wars.len()).map(|i| wave(i + 2, hour, 9000.0)).sum();
            for (i, w) in wars.iter().enumerate() {
                let flags = (0..(i % 3 + 2)).map(|k| {
                    let e = (i * 3 + k) % 20;
                    let who = Who::named(NAMES[e]).paint(Paint::Series(e as u8));
                    if e % 5 == 4 { who } else { who.art(Art::new(format!("flag:{e}"), TAGS[e])) }
                });
                let l = wave(i + 2, hour, 9000.0);
                let st = if i == 2 { Status { word: text("Ended"), mark: StatusMark::Outline, tone: Tone::Grey } } else { Status { word: text("Active"), mark: StatusMark::Dot, tone: Tone::Negative } };
                let painted = Figure::of(known(l)).paint(Paint::Series((i * 3) as u8));
                let losses_cell = if i == 4 { Figure::of(Value::NotRecorded(reason("Casualties are recorded from 1937."))) } else { painted };
                t.row(&format!("war{i}"))
                    .label(war, w)
                    .flags(sides, flags.collect())
                    .figure(losses, losses_cell)
                    .figure(share, Figure::of(known(l * 100 / total.max(1))).bar(Value::known(Fixed::from_ratio(i128::from(l), i128::from(total.max(1))).unwrap_or(Fixed::ZERO))).paint(Paint::Series((i * 3) as u8)))
                    .status(status, st)
                    .tips(vec![TipLine::value("Battles", known(wave(i, hour, 30.0)), Format::Integer)]);
            }
            t.build()
        }
        TableKind::Grouped => {
            let mut t = TableBuilder::new(hour);
            let item = t.text("item", "Production line").width(Width::Text).id();
            let factories = t.figure("factories", "Factories", Format::Integer).id();
            let output = t.figure_as("output", "Efficiency", Format::WholePercent, Kind::Track).id();
            let change = t.figure_as("change", "Change", Format::Number(NumberFormat::new(0)), Kind::TwoWay).id();
            t.sort(factories, Direction::Descending);
            let land = t.group("land", text("Land"), 0);
            let air = t.group("air", text("Air"), 1);
            let lines = [("inf", "Rifles", land), ("art", "Field guns", land), ("tank", "Tracked carriers", land), ("fight", "Interceptors", air), ("bomb", "Strike craft", air)];
            for (i, (k, name, g)) in lines.iter().enumerate() {
                let f = wave(i, hour, 12.0);
                let eff = 40 + (wave(i + 5, hour, 30.0) % 60);
                let r = t
                    .row(k)
                    .label(item, name)
                    .value(factories, known(f))
                    .figure(output, Figure::of(known(eff)).bar(Value::known(Fixed::new(i128::from(eff), 2).unwrap_or(Fixed::ZERO))))
                    .value(change, known(wave(i + 9, hour, 6.0) - 7))
                    .group(*g);
                if i == 0 && ((hour - JAN_1936) / 300) % 2 == 1 {
                    r.open();
                }
            }
            for (k, name, n) in [("inf/a", "Rifle line, north works", 7), ("inf/b", "Rifle line, river works", 5)] {
                t.row(k).label(item, name).value(factories, known(n)).figure(output, Figure::of(Value::NotApplicable(reason("Lines in a group share one efficiency.")))).value(change, Value::Zero).parent("inf");
            }
            t.build()
        }
        TableKind::Panes => {
            let mut t = TableBuilder::new(hour);
            let who = t.who("who", "Country").pinned().id();
            let ships = t.figure("ships", "Ships sunk", Format::Integer).bars().id();
            let men = t.pair("men", "Casualties", Format::Integer, ("Inflicted", "Suffered")).id();
            t.sort(ships, Direction::Descending);
            let allies = t.pane("allies", text("Allies"), Some(Art::new("flag:0", TAGS[0])));
            let axis = t.pane("axis", text("Axis"), Some(Art::new("flag:5", TAGS[5])));
            for (side, members) in [(allies, [0usize, 1, 2, 3]), (axis, [5usize, 6, 7, 8])] {
                let mut sum = 0;
                for e in members {
                    let s = wave(e, hour, 14.0);
                    sum += s;
                    let (a, b) = (wave(e + 1, hour, 3000.0), wave(e + 7, hour, 2500.0));
                    let split = vec![
                        widget_table::Segment { share: Fixed::from_ratio(i128::from(a), i128::from((a + b).max(1))).unwrap_or(Fixed::ZERO), paint: Paint::Role(scene_style::ColourRole::Positive), hatched: false },
                        widget_table::Segment { share: Fixed::from_ratio(i128::from(b), i128::from((a + b).max(1))).unwrap_or(Fixed::ZERO), paint: Paint::Role(scene_style::ColourRole::Negative), hatched: false },
                    ];
                    t.row(TAGS[e]).who(who, Who::named(NAMES[e]).paint(Paint::Series(e as u8)).art(Art::new(format!("flag:{e}"), TAGS[e]))).value(ships, known(s)).pair(men, known(a), known(b), split).pane(side);
                }
                let key = if side == allies { "allies-total" } else { "axis-total" };
                t.row(key).who(who, Who::named("Total")).value(ships, known(sum)).pair(men, Value::NotApplicable(reason("Totals are per side.")), Value::NotApplicable(reason("Totals are per side.")), Vec::new()).pane(side).total();
            }
            t.build()
        }
    };
    built.expect("scripted tables build")
}

pub fn frame(kind: TableKind, playing: bool) -> FrameContent {
    let (title, summary, icon) = match kind {
        TableKind::Ranked => ("Scoreboard", "Top 12 by factories", widget_core::Icon::Table),
        TableKind::Flags => ("Wars", "By casualties", widget_core::Icon::Shield),
        TableKind::Grouped => ("Production lines", "By factories", widget_core::Icon::Grid),
        TableKind::Log => ("Event feed", "Newest first", widget_core::Icon::Clock),
        TableKind::Panes => ("War contribution", "Both sides", widget_core::Icon::Swords),
    };
    FrameContent {
        title: title.into(),
        icon: Some(icon.art()),
        summary: Some(summary.into()),
        country: None,
        views: None,
        time: Some(TimeChip::Live { playing }),
        editing: false,
        measure: None,
        busy: false,
        window: None,
        back: None,
        exported: None,
        expand: None,
        expand_key: None,
        expand_note: None,
        short: None,
        counted: None,
        campaign: None,
        pane: false,
    }
}

pub fn subject() -> Subject {
    Subject { subject: "this table".into(), things: "rows".into(), loading_label: None, pinned: true }
}

pub struct TableLive {
    pub kind: TableKind,
    pub panel: Panel<TableFamily>,
    reading: i32,
    held: Option<Valid<TableModel>>,
}

impl TableLive {
    pub fn new(kind: TableKind, size: (f32, f32)) -> Self {
        Self { kind, panel: Panel::new(frame(kind, true), subject(), size), reading: i32::MIN, held: None }
    }

    pub fn step(&mut self, cx: &Ctx<'_>, hour: f64, clock: &Clock, fades: Fades, playing: bool) -> (Patch, bool) {
        let k = hour.floor() as i32;
        if k != self.reading {
            self.reading = k;
            let next_model = model(self.kind, k);
            let now = match self.held.take() {
                Some(mut held) => {
                    use widget_core::model::Model;
                    let d = held.diff(&next_model);
                    held.apply(&d).expect("a diff applies to the model it was taken from");
                    held
                }
                None => next_model,
            };
            let next = (clock.interval.is_finite() && clock.interval * 60.0 >= 1.0).then(|| model(self.kind, k + 1));
            self.held = Some(now.clone());
            self.panel.set_body(now.body().unwrap_or(Body::Picture));
            self.panel.set_model(now, next);
            self.panel.set_frame(frame(self.kind, playing));
        }
        let rebuilt = self.panel.rebuild(cx, fades);
        self.panel.pose(cx, clock);
        (self.panel.patch(), rebuilt)
    }
}

pub fn single(kind: TableKind, hour: i32, size: (f32, f32), mode: Mode, scale: f32, text: &TextSystem) -> Patch {
    let s = Scale::new(scale).expect("scale");
    let tokens = Tokens::resolve(Theme::built_in(mode), s);
    let styles = scene_style::FamilyStyles::at(s);
    let cx = Ctx::new(&tokens, &styles, text, crate::ctx_revision(mode, scale)).with_art(&Flags);
    let mut live = TableLive::new(kind, size);
    live.step(&cx, f64::from(hour), &Clock::still(0.0), Fades::NONE, false).0
}
