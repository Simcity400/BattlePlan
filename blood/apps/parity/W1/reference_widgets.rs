use crate::fit::Ruled;
use crate::marks::{Pictures, a_drill, a_foot, a_frame, rect_text};
use crate::p::{Draws, p};
use crate::words::a_scope;
use scene_marks::{Color, Fades, Key, Point, Rect, RectStyle, Transform};
use scene_marks::record::{Record, SlotRecord};
use scene_style::TypeRole;
use std::fmt::Write as _;
use std::sync::Arc;
use widget_core::body::{Ask, Blocked, Body, Pick, PickRow, Set};
use widget_core::frame::{Foot, KeyStop};
use widget_core::natural::{Natural, Plate, Room};
use widget_core::out::{Moving, Target, hit_key};
use widget_core::panel::PanelView;
use widget_core::{Button, Clock, Ctx, Drawn, Drill, Family, FrameContent, FrameControl, Hit, Input, Intent, Mods, Nav, Out, Panel, Previous, Refusal, Step, TimeChip, Tooltip, Valid, ViewDrawn};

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
}
impl widget_core::Model for Model {
    type Delta = ();
    fn diff(&self, _: &Self) {}
    fn change(&mut self, (): &()) -> Result<(), widget_core::model::DeltaError> {
        Ok(())
    }
    fn check(&self) -> Result<(), Refusal> {
        Ok(())
    }
    fn admits(&self, (): &()) -> Result<(), Refusal> {
        Ok(())
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
struct State {
    level: u64,
    back: Option<Drill>,
}
struct Laid {
    body: Rect,
    natural: Option<Natural>,
    view: Option<ViewDrawn>,
    words: String,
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
    fn layout(model: &Model, _: Option<&Model>, _: &State, body: Rect, cx: &Ctx<'_>, _: Option<Previous<'_, Self>>) -> Laid {
        let foot = cx.footer.map_or("-".to_owned(), |foot| foot.scope.as_ref().map_or("+".to_owned(), |scope| scope.text()));
        Laid {
            body,
            natural: model.natural.map(|natural| natural.at(cx.tokens.scale.factor())),
            view: model.view.filter(|_| body.width() > model.view_from).map(|(view, shown)| ViewDrawn { view: Some(VIEWS[view]), refused: Vec::new(), shown }),
            words: format!("{} {foot} {}", cx.header_measure.unwrap_or("-"), cx.names),
        }
    }
    fn marks(model: &Model, laid: &Laid, _: &State, cx: &Ctx<'_>, out: &mut Out<u64>) {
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
            out.b.set_clip(scene_marks::ClipId::WIDGET);
        }
        out.still();
    }
    fn natural(_: &Model, laid: &Laid, _: &State) -> Option<Natural> {
        laid.natural
    }
    fn reduce(_: &Model, _: &Laid, state: &State, input: &Input<u64>, _: &Ctx<'_>) -> (State, Vec<Intent>) {
        (state.clone(), vec![Intent::Copy { text: input_text(input) }])
    }
    fn leave(state: &State) -> State {
        State { back: None, ..state.clone() }
    }
    fn pointed(_: &Model, _: &State, _: &Laid) -> Option<u64> {
        None
    }
    fn drawn(_: &Model, _: &Laid) -> Vec<Drawn> {
        Vec::new()
    }
    fn tooltip(_: &Model, _: &Laid, _: &u64, _: Option<Rect>) -> Option<Tooltip> {
        None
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
fn a_model(d: &mut Draws, hour: i32) -> Model {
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
        writeln!(out, " n {} {:?} {} {} {}", n.key.0, n.role, rect_text(n.bounds), p(&n.name), p(&n.label)).unwrap();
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
    let on = |over: &Option<Hit<u64>>| over.as_ref().map_or("-".to_owned(), |hit| hit.target.to_string());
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
    let mut at = match d.below(4) {
        0 => Point::new(d.below(wide) as f32, d.below(40) as f32),
        1 if is_choice => {
            let half = room.width().min(cx.styles.card.row_max_width) * 0.5;
            Point::new((room.x0 + room.x1) * 0.5 + half + d.below(16) as f32 - 4.0, room.y0 + d.below(high) as f32)
        }
        1 => Point::new((wide - 1 - d.below(60)) as f32, 20.0),
        2 => Point::new(d.below(wide) as f32, d.below(high) as f32),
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
        13 | 14 => panel.wheel(cx, at, Point::new(0.0, far), Step::Free),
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
fn one<const FADES: bool>(d: &mut Draws, out: &mut String, cx: &Ctx<'_>) {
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
    for step in 0..7 {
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
                let mut model = a_model(d, hour);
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
        state = panel.state().clone();
        for frame in 0..=d.below(3) {
            let clock = Clock {
                dt: [0.0, 0.016, 0.05, 0.3, 1.0][d.below(5) as usize],
                fraction: [0.0, 0.3, 0.8, 1.0][d.below(4) as usize],
                interval: [0.05, 0.5, 2.0, f32::INFINITY][d.below(4) as usize],
                playing: playing != d.one_in(9),
                reduced: d.one_in(6),
                reset: step == 0 && frame == 0 || d.one_in(40),
            };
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
        let (tokens, styles) = &looks[d.below(2) as usize];
        let cx = Ctx::new(tokens, styles, &Ruled, 0).with_art(&Pictures);
        writeln!(out, "widget {number}").unwrap();
        if d.one_in(4) { one::<false>(d, out, &cx) } else { one::<true>(d, out, &cx) }
    }
    let _ = Transform::IDENTITY;
}
