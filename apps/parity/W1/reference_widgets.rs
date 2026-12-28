use crate::fit::Ruled;
use crate::marks::{CAME, CHANGED, Pictures, a_drill, a_foot, a_frame, rect_text};
use crate::p::{Draws, p};
use crate::words::a_scope;
use scene_marks::{ClipId, Color, Fades, Key, Node, Point, Rect, RectStyle, Role, Stamp};
use scene_marks::record::{Record, SlotRecord};
use scene_style::TypeRole;
use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use widget_core::body::{Ask, Blocked, Body, Pick, PickRow, Set};
use widget_core::frame::{Foot, KeyStop};
use widget_core::natural::{Natural, Plate, Room};
use widget_core::out::{Moving, Target, hit_key};
use widget_core::project::{Projection, Window};
use widget_core::panel::PanelView;
use widget_core::{Button, Clock, Ctx, Drawn, Drill, Family, FrameContent, FrameControl, Hit, Input, Intent, ListEvent, ListRules, ListState, Mods, Nav, Out, Panel, Previous, Refusal, Rest, Rows, Step, TimeChip, Tooltip, Valid, ViewDrawn};

#[derive(Clone, Debug, PartialEq)]
struct Model {
    hour: Option<i32>,
    foot: Foot,
    seen: Option<Foot>,
    natural: Option<Natural>,
    empty: bool,
    heading: Option<String>,
    view: Option<(usize, Option<u32>)>,
    view_from: f32,
    rows: Vec<u64>,
    clips: bool,
    stops: usize,
    bad: bool,
    lines: usize,
    wide: f32,
    hours: u64,
    first: i32,
    number: u64,
}
impl widget_core::Model for Model {
    type Delta = i32;
    fn diff(&self, next: &Self) -> i32 {
        next.hour.unwrap_or(0)
    }
    fn change(&mut self, hour: &i32) -> Result<(), widget_core::model::DeltaError> {
        self.hour = Some(*hour);
        Ok(())
    }
    fn check(&self) -> Result<(), Refusal> {
        Ok(())
    }
    fn admits(&self, _: &i32) -> Result<(), Refusal> {
        Ok(())
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
struct State {
    level: u64,
    back: Option<Drill>,
    list: ListState<u64>,
    across: f32,
    over_hour: Option<i32>,
}
const PLOT: u64 = 50;
const PITCH: f32 = 24.0;
#[derive(Clone, Copy)]
struct Lines {
    count: usize,
    area: Rect,
    wide: f32,
}
impl Lines {
    fn beyond(self) -> f32 {
        (self.wide - self.area.width()).max(0.0)
    }
}
impl Rows<u64> for Lines {
    fn len(&self) -> usize {
        self.count
    }
    fn target(&self, index: usize) -> u64 {
        100 + index as u64
    }
    fn position(&self, target: &u64) -> Option<usize> {
        let at = match *target {
            0..100 => return Some(0),
            100..1000 => target - 100,
            _ => target - 1000,
        };
        Some(at as usize).filter(|&at| at < self.count)
    }
    fn span(&self, index: usize) -> (f32, f32) {
        (index as f32 * PITCH, PITCH)
    }
    fn name(&self, _: usize) -> &str {
        ""
    }
    fn viewport(&self) -> f32 {
        self.area.height()
    }
    fn extent(&self) -> f32 {
        self.count as f32 * PITCH
    }
    fn is_heading(&self, index: usize) -> bool {
        index % 7 == 3
    }
}
struct Laid {
    lines: Lines,
    body: Rect,
    natural: Option<Natural>,
    view: Option<ViewDrawn>,
    words: String,
    plot: Rect,
    first: i32,
    since: String,
}
impl Laid {
    fn hour_of(&self, over: Option<&Hit<u64>>) -> Option<i32> {
        over.filter(|hit| hit.target == PLOT).map(|hit| (self.first as f32 + hit.local.x).round() as i32)
    }
}
struct Probe<const FADES: bool>;
const VIEWS: [&str; 4] = ["a", "b", "c", "d"];
impl<const FADES: bool> Family for Probe<FADES> {
    type Model = Model;
    type State = State;
    type Layout = Laid;
    type Target = u64;
    const FADES_IN_PLAY: bool = FADES;
    fn changed_level(before: &State, after: &State) -> bool {
        before.level != after.level
    }
    fn layout(model: &Model, _: Option<&Model>, state: &State, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, Self>>) -> Laid {
        let foot = cx.footer.map_or("-".to_owned(), |foot| foot.scope.as_ref().map_or("+".to_owned(), |scope| scope.text()));
        let area = Rect::new(body.x0, body.y0 + (body.height() * 0.25).floor(), body.x1, body.y1);
        let words = format!("{} {foot} {}", cx.header_measure.unwrap_or("-"), cx.names);
        Laid {
            plot: Rect::new(body.x0 + 30.0, body.y0, body.x1, area.y0),
            first: model.first,
            since: previous.map_or_else(|| format!("{} {} {} {} {words}", model.number, rect_text(body), p(&state.list.scroll.at()), p(&state.across)), |before| before.layout.since),
            lines: Lines { count: model.lines, area, wide: model.wide },
            body,
            natural: model.natural.map(|natural| natural.at(cx.tokens.scale.factor())),
            view: model.view.filter(|_| body.width() > model.view_from).map(|(view, shown)| ViewDrawn { view: Some(VIEWS[view]), refused: Vec::new(), shown }),
            words,
        }
    }
    fn marks(model: &Model, laid: &Laid, state: &State, cx: &Ctx<'_>, out: &mut Out<u64>) {
        if let Some(hour) = model.hour {
            out.clock(hour);
        }
        let (body, fill) = (laid.body, RectStyle::fill(Color(0xff00_0007)));
        out.b.rect(Key::of("room"), body, &fill);
        if model.bad {
            out.b.rect(Key::of("room"), body, &fill);
        }
        let line = cx.shape(&laid.words, TypeRole::Body, None);
        out.b.text(Key::of("words"), Point::new(body.x0, body.y0 + cx.styles.frame.body_pad_x), &line, Color(0xff00_0008));
        for (n, &id) in model.rows.iter().enumerate() {
            let row = Key::of(("row", id));
            let y = n as f32 * 20.0;
            if model.clips {
                let (_, clip) = out.row_clips(row, body, y, 20.0, None);
                out.b.set_clip(clip);
            }
            out.moving(Moving { key: row, x: body.x0, y: body.y0 + y, offset: 0.0, glide: true, axis: None, opacity: 0.5 });
            out.b.rect(row.child("mark"), Rect::new(0.0, 0.0, 10.0 + id as f32, 8.0), &fill);
            out.area(id, Rect::new(0.0, 0.0, 10.0 + id as f32, 8.0));
            out.b.set_clip(ClipId::WIDGET);
        }
        out.still();
        let plot = laid.plot;
        if model.hours > 0 && !plot.is_empty() {
            let hours = model.hours as f32;
            let clip = out.b.clip(plot);
            out.b.set_clip(clip);
            out.project(Projection { key: Key::of("plot"), x: Some(Window { px: (plot.x0, plot.x1), data: scene_marks::Tween { from: (0.0, hours), to: (1.0, hours + 1.0) }, origin: 0.0 }), y: None, point: None, fade: None, opacity: 1.0 });
            out.area(PLOT, Rect::new(0.0, plot.y0, hours + 1.0, plot.y1));
            out.still();
            out.b.set_clip(ClipId::WIDGET);
        }
        if let Some(hour) = state.over_hour {
            out.b.rect(Key::of("hour"), Rect::from_size(body.x0 + 12.0, body.y0, 4.0, 4.0), &RectStyle::fill(Color(0xff00_0000 | hour as u32)));
        }
        let lines = laid.lines;
        let area = lines.area;
        out.node(Node::new(Key::of("lines"), Role::List, area).clocked());
        let scroll = state.list.scroll.at().round();
        let clip = out.b.clip(area);
        for n in 0..lines.count {
            let y = n as f32 * PITCH;
            if y - scroll >= area.height() || y + PITCH - scroll <= 0.0 {
                continue;
            }
            out.b.set_clip(clip);
            let line = Key::of(("line", n as u64));
            let (x, offset) = (area.x0 - state.across, area.y0 - scroll);
            out.group(line.child("part"), Stamp::of(Key::of((n as u64, x.to_bits(), offset.to_bits(), lines.wide.to_bits())).0), |out| {
                out.moving(Moving { key: line, x, y, offset, glide: true, axis: None, opacity: 0.5 });
                out.b.rect(line.child("mark"), Rect::new(0.0, 0.0, lines.wide, 23.0), &fill);
                let half = (lines.wide * 0.5).max(30.0);
                out.area(100 + n as u64, Rect::new(30.0, 0.0, half, PITCH));
                out.area(100 + n as u64, Rect::new(half, 0.0, lines.wide, PITCH));
                out.area(1000 + n as u64, Rect::new(0.0, 0.0, 30.0, PITCH));
            });
        }
        out.still();
        out.b.set_clip(ClipId::WIDGET);
        let signs = [("pointed", state.list.pointed(&lines)), ("focus", state.list.focus.filter(|_| state.list.keyboard))];
        for (n, (name, target)) in signs.into_iter().enumerate() {
            if let Some(target) = target {
                out.b.rect(Key::of(name), Rect::from_size(area.x0 + n as f32 * 6.0, area.y0, 4.0, 4.0), &RectStyle::fill(Color(0xff00_0000 | target as u32)));
            }
        }
        widget_core::frame::row_rail(Key::of(("lines", "down")), area, scroll, &lines, cx, out);
        widget_core::frame::column_rail(Key::of(("lines", "across")), area, state.across, lines.wide - area.width(), cx, out);
        out.still();
    }
    fn natural(_: &Model, laid: &Laid, _: &State) -> Option<Natural> {
        laid.natural
    }
    fn reduce(_: &Model, laid: &Laid, state: &State, input: &Input<u64>, cx: &Ctx<'_>) -> (State, Vec<Intent>) {
        let mut state = state.clone();
        if let Input::Wheel { delta, .. } = input {
            state.across = (state.across + delta.x).clamp(0.0, laid.lines.beyond());
        }
        match input {
            Input::Move { over, .. } => state.over_hour = laid.hour_of(over.as_ref()),
            Input::Leave => state.over_hour = None,
            _ => {}
        }
        let (list, events) = state.list.reduce(input, &laid.lines, &ListRules::of(cx));
        state.list = list;
        let said = events.into_iter().map(|event| match event {
            ListEvent::Activate(target) => format!("!{target}"),
            ListEvent::Menu => "menu".to_owned(),
        });
        let said = std::iter::once(input_text(input)).chain(said).map(|text| Intent::Copy { text }).collect();
        (state, said)
    }
    fn rest(_: &Model, laid: &Laid, state: &mut State, rest: &Rest<u64>) -> bool {
        let now = (rest.over.as_ref().map(|hit| hit.target), laid.hour_of(rest.over.as_ref()));
        let is_other = now != (state.list.hover, state.over_hour);
        (state.list.hover, state.over_hour) = now;
        is_other
    }
    fn list(state: &mut State) -> Option<&mut ListState<u64>> {
        Some(&mut state.list)
    }
    fn scroll_x(state: &mut State) -> Option<&mut f32> {
        Some(&mut state.across)
    }
    fn settle(_: &Model, laid: &Laid, state: &State) -> State {
        State { list: state.list.settled(&laid.lines), across: state.across.clamp(0.0, laid.lines.beyond()), ..state.clone() }
    }
    fn retime(model: &Model, _: &Laid, hour: i32) -> Option<i32> {
        model.hour.map(|_| hour)
    }
    fn leave(state: &State) -> State {
        State { back: None, ..state.clone() }
    }
    fn pointed(_: &Model, state: &State, laid: &Laid) -> Option<u64> {
        state.list.pointed(&laid.lines)
    }
    fn drawn(_: &Model, _: &Laid) -> Vec<Drawn> {
        Vec::new()
    }
    fn tooltip(_: &Model, laid: &Laid, target: &u64, posed: Option<Rect>) -> Option<Tooltip> {
        Some(Tooltip::new(format!("row {target}"), None, Vec::new(), posed.unwrap_or(laid.body)))
    }
    fn back(_: Option<&Model>, state: &State) -> Option<Drill> {
        state.back.clone()
    }
    fn drawn_view(_: &Model, laid: &Laid) -> Option<ViewDrawn> {
        laid.view.clone()
    }
    fn body_heading(model: &Model) -> Option<&str> {
        model.heading.as_deref()
    }
    fn body_total(laid: &Laid) -> Option<Rect> {
        laid.view.as_ref().map(|_| laid.body)
    }
    fn back_disc(laid: &Laid) -> Option<Rect> {
        (laid.words.len() % 2 == 0).then(|| laid.body.translate(3.0, 4.0))
    }
    fn foot(model: &Model, _: &State, _: &Ctx<'_>) -> Foot {
        model.foot.clone()
    }
    fn in_view(model: &Model, _: &State, _: &Laid) -> Option<Foot> {
        model.seen.clone()
    }
    fn stops(model: &Model, laid: &Laid) -> Vec<(u64, Rect)> {
        (0..model.stops).map(|n| (n as u64, Rect::from_size(laid.body.x0 + n as f32 * 10.0, laid.body.y0, 8.0, 8.0))).collect()
    }
    fn empty(model: &Model, _: &Laid) -> bool {
        model.empty
    }
}

fn a_natural(d: &mut Draws) -> Option<Natural> {
    let (width, height) = (40.0 + d.below(900) as f32, 40.0 + d.below(700) as f32);
    match d.below(7) {
        0 => None,
        1 => Some(Natural::FILLS),
        2 => Some(Natural::chart(d.below(20) as f32 / 10.0)),
        3 | 4 => Some(Natural::size(width, height)),
        5 => Some(Natural::tall(height).growing(true).every(d.maybe(|d| height + d.below(500) as f32))),
        _ => Some(Natural::wide(width).stretching(d.one_in(2))),
    }
}
fn a_model(d: &mut Draws, hour: i32, number: u64) -> Model {
    let foot = a_foot(d);
    let seen = d.one_in(3).then(|| a_foot(d));
    let natural = a_natural(d);
    let view = d.maybe(|d| {
        let view = d.below(4) as usize;
        (view, d.one_in(2).then(|| d.below(30) as u32))
    });
    let n = d.below(5);
    Model {
        hour: (!d.one_in(5)).then_some(hour),
        foot,
        seen,
        natural,
        empty: d.one_in(9),
        heading: d.one_in(4).then(|| "Heading".to_owned()),
        view,
        view_from: d.below(600) as f32,
        rows: (0..n).map(|k| (k * 3 + d.below(3)) % 5 + 5 * (k % 2)).collect::<std::collections::BTreeSet<u64>>().into_iter().rev().collect(),
        clips: d.one_in(4),
        stops: d.below(4) as usize,
        bad: d.one_in(25),
        lines: 1 + d.below(40) as usize,
        wide: 40.0 + d.below(1200) as f32,
        hours: if d.one_in(3) { 0 } else { 2 + d.below(12) },
        first: d.below(1000) as i32,
        number,
    }
}
fn a_body(d: &mut Draws) -> Body {
    match d.below(10) {
        0..=4 => Body::Picture,
        5 | 6 => Body::Held { since: 4 + d.below(2) as i32 },
        7 => {
            let rows: Vec<PickRow> = (0..1 + d.below(30)).map(|n| PickRow { pick: Pick { set: Set::Choice(Arc::from(format!("c{n}"))), ..crate::body::pick(d) }, flags: [None, None], detail: Arc::from(crate::fit::a_name(d)), active: d.one_in(4) }).collect();
            Blocked::NoMatch(Ask { title: None, control: None, rows: Arc::from(rows) }).body()
        }
        _ => crate::body::any(d),
    }
}
fn tip(tip: Option<Tooltip>) -> String {
    tip.map_or("-".to_owned(), |tip| format!("{} | {} {} {} {}", tip.title, p(&tip.sub), p(&tip.keys), tip.rows.len(), rect_text(tip.anchor)))
}
struct Seen {
    clips: Vec<Rect>,
}
fn see<const FADES: bool>(panel: &mut Panel<Probe<FADES>>, seen: &mut Seen, out: &mut String) {
    let scope = panel.foot().scope.as_ref().map_or("-".to_owned(), |scope| scope.text());
    writeln!(out, " foot {scope} | {} {} {}", panel.body().kind().name(), p(&panel.picture_rect().map(|r| (r.x0, r.y0, r.x1))), p(&panel.hour())).unwrap();
    let laid = panel.layout().map_or("-".to_owned(), |laid| format!("{} {}", rect_text(laid.body), laid.words));
    writeln!(out, " laid {laid} | {}", p(&panel.drawn_view().and_then(|own| own.shown))).unwrap();
    writeln!(out, " since {}", panel.layout().map_or("-", |laid| &laid.since)).unwrap();
    writeln!(out, " tip {}", tip(panel.tooltip())).unwrap();
    let scene = panel.scene_mut();
    if let Some(now) = scene.patch().clips {
        seen.clips = now;
    }
    writeln!(out, " c {}", seen.clips.iter().map(|&clip| rect_text(clip)).collect::<Vec<_>>().join(" ")).unwrap();
    for (m, s) in scene.draw_iter() {
        let mut sum = 0xcbf2_9ce4_8422_2325u64;
        for &word in bytemuck::cast_slice::<Record, u32>(&[m]).iter().chain(bytemuck::cast_slice::<SlotRecord, u32>(&[s])) {
            sum = (sum ^ u64::from(word)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        writeln!(out, " m {} {} {} {:x} {} {sum:x}", m.kind, p(&m.a[0]), p(&m.a[1]), m.color, p(&s.opacity)).unwrap();
    }
    for n in scene.semantics() {
        writeln!(out, " n {} {:?} {} {} {} {}", n.key.0, n.role, rect_text(n.bounds), p(&n.name), p(&n.label), p(&n.hour)).unwrap();
    }
    writeln!(out, " s {} {}", scene.mark_count(), scene.faults()).unwrap();
}
const AREAS: [(f32, f32); 4] = [(800.0, 500.0), (1100.0, 700.0), (1700.0, 950.0), (2600.0, 1300.0)];
fn keyed_text(keyed: Option<KeyStop>) -> String {
    match keyed {
        None => "-".to_owned(),
        Some(KeyStop::Panel) => "panel".to_owned(),
        Some(KeyStop::Control(control)) => format!("{control:?}"),
        Some(KeyStop::Body(at)) => format!("body {at}"),
    }
}
fn input_text(input: &Input<u64>) -> String {
    let on = |over: &Option<Hit<u64>>| over.as_ref().map_or("-".to_owned(), |hit| format!("{} {} {} {}", hit.target, p(&hit.local.x), p(&hit.local.y), rect_text(hit.rect)));
    match input {
        Input::Move { over, .. } => format!("move {}", on(over)),
        Input::Leave => "leave".to_owned(),
        Input::Press { over, button, .. } => format!("press {button:?} {}", on(over)),
        Input::Release { over, button, .. } => format!("release {button:?} {}", on(over)),
        Input::Wheel { .. } => "wheel".to_owned(),
        Input::Key { nav, mods, .. } => format!("key {nav:?} {}", mods.ctrl),
        Input::Focus { on } => format!("focus {on}"),
    }
}
fn intent_text(intent: &Intent) -> String {
    match intent {
        Intent::Control(control) => format!("{control:?}"),
        Intent::State(action) => format!("do {}", action.label()),
        Intent::IconMenu { at } => format!("icon {} {}", at.0, at.1),
        Intent::Copy { text } => text.clone(),
        _ => "?".to_owned(),
    }
}
const PRESSED: [FrameControl; 6] = [FrameControl::Icon, FrameControl::Back, FrameControl::Crumb(0), FrameControl::Expand, FrameControl::Menu, FrameControl::Scope];
fn is_control(key: Key) -> bool {
    use FrameControl::*;
    let all = [Grip, Icon, Title, Measure, Country, ViewMenu, Time, Back, Menu, Expand, Total, Scope];
    all.into_iter().chain((0..9).map(Crumb)).any(|control| hit_key::<u64>(&Target::Frame(control)) == key)
}
fn act<const FADES: bool>(d: &mut Draws, out: &mut String, panel: &mut Panel<Probe<FADES>>, cx: &Ctx<'_>, size: (f32, f32), last: &mut Point, now: &mut u64, focused: &mut bool) {
    let is_choice = matches!(panel.body(), Body::Blocked { ask, .. } if !ask.rows.is_empty());
    let what = if is_choice && !d.one_in(4) { [9, 9, 10, 13, 14, 4, 6, 1][d.below(8) as usize] } else { d.below(15) };
    let (wide, high) = (size.0 as u64, size.1 as u64);
    *now += d.below(700);
    let room = panel.picture_rect().unwrap();
    let area = panel.layout().map_or(room, |laid| laid.lines.area);
    let f = &cx.styles.frame;
    let mut at = match d.below(8) {
        0 => Point::new(d.below(wide) as f32, d.below(40) as f32),
        1 if is_choice => {
            let half = room.width().min(cx.styles.card.row_max_width) * 0.5;
            Point::new((room.x0 + room.x1) * 0.5 + half + d.below(16) as f32 - 4.0, room.y0 + d.below(high) as f32)
        }
        1 => Point::new((wide - 1 - d.below(60)) as f32, 20.0),
        2 => Point::new(d.below(wide) as f32, d.below(high) as f32),
        4 => Point::new(area.x1 + f.rail_gap + 1.0, area.y0 + d.below(high) as f32),
        5 => Point::new(size.0 - f.body_pad_x + f.rail_gap + 1.0, area.y0 + d.below(high) as f32),
        6 => Point::new(area.x0 + d.below(wide) as f32, area.y1 + f.rail_gap.min(f.body_pad_bottom - f.rail_width) + 1.0),
        7 => Point::new(room.x0 + 30.0 + d.below(wide) as f32, room.y0 + d.below(60) as f32),
        _ => Point::new(room.x0 + d.below(24) as f32, room.y0 + d.below(90) as f32),
    };
    if what > 2 && !d.one_in(4) {
        at = *last;
    }
    *last = at;
    let button = if d.one_in(4) { Button::Secondary } else { Button::Primary };
    let number = d.below(40) as usize;
    let on = d.one_in(2);
    let far = d.below(120) as f32 - 40.0;
    let side = d.below(90) as f32 - 30.0;
    let turns = d.below(7) as i32 - 3;
    let step = match d.below(4) {
        0 => Step::Notches(turns),
        1 => Step::Pages(turns),
        _ => Step::Free,
    };
    if what >= 13 {
        writeln!(out, "used {}", panel.wheels(at)).unwrap();
    }
    let done = match what {
        0..=2 => panel.pointer_move(cx, at),
        3 => panel.pointer_leave(cx),
        4 | 5 => panel.press(cx, at, button),
        6..=8 => panel.release(cx, at, button),
        9 | 10 => panel.key(cx, [Nav::Activate, Nav::Activate, Nav::Escape, Nav::Down, Nav::Down, Nav::PageDown, Nav::End, Nav::Up][number % 8], Mods { shift: false, ctrl: number > 34, alt: false }, *now),
        11 => {
            *focused = !*focused;
            panel.focus(cx, *focused)
        }
        13 | 14 => panel.wheel(cx, at, Point::new(side, far), step),
        _ => {
            let nodes = panel.scene_mut().semantics();
            let key = hit_key::<u64>(&Target::Frame(PRESSED[number % 6]));
            let is_there = on && panel.scene_mut().hit_keys().any(|held| held == key);
            match nodes.get(number % nodes.len().max(1)) {
                _ if is_there => panel.activate(cx, key),
                Some(node) if panel.scene_mut().hit_keys().any(|held| held == node.key) || !is_control(node.key) => panel.activate(cx, node.key),
                _ => Vec::new(),
            }
        }
    };
    writeln!(out, "did {what} {} {}", done.iter().map(intent_text).collect::<Vec<_>>().join(";"), keyed_text(panel.keyed())).unwrap();
}
fn without_pulse(frame: FrameContent, is_first: bool) -> FrameContent {
    let time = frame.time.map(|chip| {
        let still = match chip.unwrapped() {
            TimeChip::Live { playing: true } => TimeChip::Live { playing: false },
            TimeChip::Held { .. } if is_first => TimeChip::Campaign,
            other => other,
        };
        if chip.is_static() { still.as_static() } else { still }
    });
    FrameContent { time: if is_first { Some(time.unwrap_or(TimeChip::Campaign)) } else { time }, ..frame }
}
fn one<const FADES: bool>(d: &mut Draws, out: &mut String, looks: &[(scene_style::Tokens, scene_style::FamilyStyles)], mut look: usize) {
    CAME.store(0, Ordering::Relaxed);
    CHANGED.store(0, Ordering::Relaxed);
    let mut revision = 0;
    let mut hour = d.hour();
    let is_keyed = d.one_in(2);
    let first = a_frame(d);
    let first = if is_keyed { without_pulse(first, true) } else { first };
    let mut size = (60.0 + d.below(700) as f32, 60.0 + d.below(500) as f32);
    let mut panel = Panel::<Probe<FADES>>::new(first.clone(), crate::body::a_subject(d), size);
    panel.set_frame(FrameContent { back: None, ..first });
    let mut state = State::default();
    let mut seen = Seen { clips: Vec::new() };
    let mut last = Point::new(0.0, 0.0);
    let (mut names, mut footers) = (true, true);
    let playing = d.one_in(2);
    let (mut now, mut focused) = (0, false);
    let mut number = 0;
    for step in 0..7 {
        if d.one_in(8) {
            look = 1 - look;
            revision += 1;
        }
        if d.one_in(4) {
            CAME.fetch_add(1, Ordering::Relaxed);
        }
        if d.one_in(12) {
            CHANGED.fetch_add(1, Ordering::Relaxed);
        }
        let (tokens, styles) = &looks[look];
        let cx = &Ctx::new(tokens, styles, &Ruled, revision).with_art(&Pictures);
        state = panel.state().clone();
        if d.one_in(4) {
            size = AREAS[d.below(4) as usize];
            let plate = panel.plate(Room::of(size, cx.styles));
            let column = plate.and_then(Plate::column);
            writeln!(out, "plate {}", p(&column)).unwrap();
            panel.set_plate(Some(plate.unwrap_or(Plate::Whole)));
            panel.resize(size);
        } else if d.one_in(6) {
            panel.set_plate(None);
            size = (60.0 + d.below(700) as f32, 60.0 + d.below(500) as f32);
            panel.resize(size);
        }
        if step > 0 && d.one_in(3) {
            let frame = a_frame(d);
            let frame = if is_keyed { without_pulse(frame, false) } else { frame };
            let counted = a_scope(d);
            let expand_key = d.one_in(2).then(|| "Enter".to_owned());
            panel.set_frame(FrameContent { back: None, counted, expand_key, ..frame });
            state.back = d.one_in(3).then(|| a_drill(d));
            panel.set_state(state.clone());
        }
        if d.one_in(5) {
            state.level = d.below(2);
            panel.set_state(state.clone());
        }
        if step == 0 || d.one_in(3) {
            panel.set_body(a_body(d));
        }
        if d.one_in(6) {
            panel.set_subject(crate::body::a_subject(d));
        }
        if step == 0 || d.one_in(2) {
            hour += [0, 1, 24, 5000][d.below(4) as usize];
            if d.one_in(6) {
                let _ = panel.clear_model();
            } else {
                number += 1;
                let mut model = a_model(d, hour, number);
                model.bad &= !is_keyed;
                let _ = panel.set_model(Valid::new(model).unwrap(), None);
            }
        }
        if d.one_in(5) {
            panel.set_zoom([1.0, 0.8, 1.25, 1.5][d.below(4) as usize]);
        }
        if d.one_in(9) {
            names = !names;
            panel.set_names(names);
        }
        if d.one_in(9) {
            footers = !footers;
            panel.set_footers(footers);
        }
        if d.one_in(9) {
            panel.set_below([0.0, 30.0, 500.0][d.below(3) as usize]);
        }
        if d.one_in(6) {
            let opened = d.maybe(|d| [FrameControl::Country, FrameControl::Menu, FrameControl::Measure][d.below(3) as usize]);
            panel.set_opened(opened);
        }
        let fades = if d.one_in(3) { Fades::NONE } else { Fades { enter: 0.1, exit: 0.12 } };
        if panel.needs_rebuild(cx) {
            let _ = panel.rebuild(cx, fades);
        }
        writeln!(out, "step {step}").unwrap();
        see(&mut panel, &mut seen, out);
        if is_keyed && d.one_in(2) {
            let back = d.one_in(3);
            let went = panel.tab(back);
            writeln!(out, "tab {went} {}", keyed_text(panel.keyed())).unwrap();
        }
        for _ in 0..d.below(5) {
            act(d, out, &mut panel, cx, size, &mut last, &mut now, &mut focused);
        }
        for frame in 0..=d.below(3) {
            let (is_later, hours) = (d.one_in(3), d.below(30) as i32);
            if is_later && !panel.needs_rebuild(cx) {
                hour += hours;
                writeln!(out, "hour {}", panel.retime(hour, None)).unwrap();
            }
            let clock = Clock {
                dt: [0.0, 0.016, 0.05, 0.3, 1.0][d.below(5) as usize],
                fraction: [0.0, 0.3, 0.8, 1.0][d.below(4) as usize],
                interval: [0.05, 0.5, 2.0, f32::INFINITY][d.below(4) as usize],
                playing: playing != d.one_in(9),
                reduced: d.one_in(6),
                reset: step == 0 && frame == 0 || d.one_in(40),
            };
            let clock = if d.one_in(20) { Clock::still(clock.fraction) } else { clock };
            let moved = panel.pose(cx, &clock);
            let fades = if d.one_in(4) { Fades::NONE } else { Fades { enter: 0.1, exit: 0.12 } };
            if panel.needs_rebuild(cx) {
                let _ = panel.rebuild(cx, fades);
            }
            writeln!(out, "frame {moved} {} {}", panel.waited_long(), p(&panel.due())).unwrap();
            see(&mut panel, &mut seen, out);
        }
    }
}
pub fn widgets(d: &mut Draws, out: &mut String) {
    let looks = crate::fit::looks();
    for number in 0..700 {
        let look = d.below(2) as usize;
        writeln!(out, "widget {number}").unwrap();
        if d.one_in(4) { one::<false>(d, out, &looks, look) } else { one::<true>(d, out, &looks, look) }
    }
    CAME.store(0, Ordering::Relaxed);
}
