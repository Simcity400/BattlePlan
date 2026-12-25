use crate::given::{Given, RawTable};
use crate::look::{CAME, CHANGED, Pictures, Ruled, looks};
use crate::p::p;
use scene_marks::record::{Record, SlotRecord};
use scene_marks::{Fades, Grid, Key, Node, Point, Rect};
use scene_style::{FamilyStyles, Tokens};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;
use unheld::Unheld;
use widget_core::body::{Action, Body, Set, Subject};
use widget_core::frame::KeyStop;
use widget_core::model::RowKey;
use widget_core::natural::{Plate, Room};
use widget_core::out::{Target, hit_key};
use widget_core::panel::PanelView;
use widget_core::tooltip::{Pair, TipRow, TipValue, Tooltip};
use widget_core::value::Direction;
use widget_core::{Art, Button, Clock, Ctx, Family, FrameContent, Intent, Mods, Nav, Panel, Step, TimeChip, Valid};
use widget_models::table::{Choices, TableModel};
use widget_table::{TableFamily, TableState, TableTarget};

#[derive(Clone, Debug)]
pub struct Head {
    pub title: String,
    pub measure: Option<String>,
    pub icon: Option<Art>,
    pub pane: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Move(Point),
    Leave,
    Press(Point, bool),
    Release(Point, bool),
    Wheel(Point, Point, Step),
    Key(Nav, Mods, u64),
    Focus(bool),
    Activate(Key),
    Tab(bool),
}
#[derive(Clone, Copy, Debug)]
pub struct Beat {
    pub dt: f32,
    pub fraction: f32,
    pub interval: f32,
    pub playing: bool,
    pub reduced: bool,
    pub reset: bool,
    pub fades: bool,
}
pub const NAVS: [Nav; 11] = [Nav::Up, Nav::Down, Nav::Left, Nav::Right, Nav::Home, Nav::End, Nav::PageUp, Nav::PageDown, Nav::Activate, Nav::Menu, Nav::Escape];

pub struct Stage {
    pub given: Given,
    pub out: String,
    pub panel: Panel<TableFamily>,
    pub size: (f32, f32),
    pub table: Option<RawTable>,
    pub next: Option<RawTable>,
    looks: Vec<(Tokens, FamilyStyles)>,
    look: usize,
    revision: u64,
    withheld: Vec<&'static str>,
    collected: Vec<Arc<str>>,
    clips: Vec<Rect>,
    is_first: bool,
    pub notes: String,
    start: usize,
    is_moving: bool,
    pub quiet: bool,
    pub times: Vec<(u8, u64)>,
}
fn fades(on: bool) -> Fades {
    if on { Fades { enter: 0.1, exit: 0.12 } } else { Fades::NONE }
}
fn a_panel(head: &Head, size: (f32, f32)) -> Panel<TableFamily> {
    let frame = FrameContent {
        title: head.title.clone(),
        short: None,
        icon: head.icon.clone(),
        icon_ink: None,
        summary: None,
        country: None,
        views: None,
        time: Some(TimeChip::Campaign),
        editing: false,
        measure: head.measure.clone(),
        measure_flag: None,
        busy: false,
        window: None,
        back: None,
        exported: None,
        expand: None,
        expand_key: None,
        counted: None,
        campaign: None,
        pane: head.pane,
    };
    let mut panel = Panel::new(frame.clone(), Subject { subject: head.title.clone(), things: "divisions".to_owned(), loading_label: None, pinned: false }, size);
    panel.set_frame(frame);
    panel.set_body(Body::Picture);
    panel
}
impl Stage {
    pub fn new() -> Stage {
        let head = Head { title: String::new(), measure: None, icon: None, pane: false };
        Stage {
            given: Given::default(),
            out: String::new(),
            panel: a_panel(&head, (100.0, 100.0)),
            size: (100.0, 100.0),
            table: None,
            next: None,
            looks: looks(),
            look: 0,
            revision: 0,
            withheld: Vec::new(),
            collected: Vec::new(),
            clips: Vec::new(),
            is_first: true,
            notes: String::new(),
            start: 0,
            is_moving: false,
            quiet: false,
            times: Vec::new(),
        }
    }
    pub fn begin(&mut self, name: &str, look: usize, size: (f32, f32), head: &Head, withheld: Vec<&'static str>, collected: Vec<Arc<str>>) {
        let g = &mut self.given;
        g.n(1);
        g.text(name);
        g.n(look as u64);
        g.real(size.0);
        g.real(size.1);
        g.text(&head.title);
        g.maybe_text(head.measure.as_deref());
        g.maybe(head.icon.as_ref(), |to, art| {
            to.text(&art.handle);
            to.text(&art.short);
        });
        g.yes(head.pane);
        g.many(&withheld, |to, own| to.text(own));
        g.many(&collected, |to, own| to.text(own));
        self.start = self.out.len();
        writeln!(self.out, "table {name}").unwrap();
        writeln!(self.notes, "table {name}\n{head:?} {withheld:?}").unwrap();
        CAME.store(0, Ordering::Relaxed);
        CHANGED.store(0, Ordering::Relaxed);
        self.panel = a_panel(head, size);
        (self.size, self.look, self.withheld, self.collected, self.is_first) = (size, look, withheld, collected, true);
        (self.table, self.next, self.revision) = (None, None, 0);
        self.clips.clear();
    }
    fn with<T>(&mut self, work: impl FnOnce(&mut Panel<TableFamily>, &Ctx<'_>) -> T) -> T {
        let (tokens, styles) = &self.looks[self.look];
        let cx = Ctx::new(tokens, styles, &Ruled, self.revision).with_art(&Pictures).withholding(&self.withheld).collecting(&self.collected);
        work(&mut self.panel, &cx)
    }
    fn lines(&self) -> usize {
        self.out[self.start..].bytes().filter(|&byte| byte == b'\n').count()
    }
    fn took(&mut self, kind: u8, from: Instant) {
        self.times.push((kind, from.elapsed().as_nanos() as u64));
    }
    pub fn is_due(&mut self) -> bool {
        self.with(|panel, cx| panel.needs_rebuild(cx))
    }
    pub fn click_slop(&self) -> f32 {
        self.looks[self.look].1.frame.click_slop
    }
    fn set_models(&mut self) -> Result<(), String> {
        let model = self.table.as_ref().unwrap().build()?;
        let next = self.next.as_ref().map(RawTable::build).transpose()?;
        let valid = |model: TableModel| Valid::new(model).map_err(|e| e.to_string());
        let _ = self.panel.set_model(valid(model)?, next.map(valid).transpose()?);
        Ok(())
    }
    pub fn show(&mut self, table: RawTable, next: Option<RawTable>) -> bool {
        self.given.n(2);
        self.given.table(&table);
        self.given.maybe(next.as_ref(), Given::table);
        if std::env::var_os("NOTES").is_some() {
            for (name, own) in [("now", Some(&table)), ("next", next.as_ref())] {
                writeln!(self.notes, "line {} {name} {:?}", self.lines(), own.map(|own| (own.hour, own.log, &own.spec))).unwrap();
                for column in own.iter().flat_map(|own| &own.columns) {
                    writeln!(self.notes, " {column:?}").unwrap();
                }
                for row in own.iter().flat_map(|own| &own.rows) {
                    writeln!(self.notes, "  {row:?}").unwrap();
                }
            }
        }
        let before = (self.table.replace(table), std::mem::replace(&mut self.next, next));
        match self.set_models() {
            Ok(()) => {
                if self.table.as_ref().is_some_and(RawTable::has_progress) {
                    self.given.n(15);
                    self.revision += 1;
                }
                true
            }
            Err(why) => {
                writeln!(self.out, "refused {}", why.replace('\n', " ")).unwrap();
                (self.table, self.next) = before;
                false
            }
        }
    }
    pub fn resize(&mut self, size: (f32, f32), expanded: bool) {
        self.given.n(3);
        writeln!(self.notes, "line {} {size:?} {expanded}", self.lines()).unwrap();
        self.given.real(size.0);
        self.given.real(size.1);
        self.given.yes(expanded);
        self.size = size;
        if expanded {
            let plate = self.panel.plate(Room::of(size, &self.looks[self.look].1));
            writeln!(self.out, "plate {}", p(&plate.and_then(Plate::column))).unwrap();
            self.panel.set_plate(Some(plate.unwrap_or(Plate::Whole)));
        } else {
            self.panel.set_plate(None);
        }
        self.panel.resize(size);
    }
    pub fn choose(&mut self, sort: Option<(Arc<str>, Direction)>, choices: &Choices, open: &BTreeMap<RowKey, bool>, top: Option<u32>) {
        self.given.n(4);
        self.given.maybe(sort.as_ref(), |to, (key, direction)| {
            to.text(key);
            to.yes(*direction == Direction::Descending);
        });
        self.given.choices(choices);
        let all: Vec<_> = open.iter().collect();
        self.given.many(&all, |to, (key, on)| {
            to.text(key.as_str());
            to.yes(**on);
        });
        self.given.maybe(top.as_ref(), |to, top| to.n(u64::from(*top)));
        let opened = self.panel.state().choices.opened;
        let state = TableState { sort, choices: Arc::new(Choices { opened, ..choices.clone() }), open: Arc::new(open.clone()), top, ..self.panel.state().clone() };
        self.panel.set_state(state);
    }
    pub fn zoom(&mut self, zoom: f32) {
        if let (Some(model), Some(laid)) = (self.panel.model(), self.panel.layout()) && TableFamily::empty(model, laid) {
            self.given.n(15);
            self.revision += 1;
        }
        self.given.n(5);
        writeln!(self.notes, "line {} zoom {zoom}", self.lines()).unwrap();
        self.given.real(zoom);
        self.panel.set_zoom(zoom);
    }
    pub fn names(&mut self, on: bool) {
        self.given.n(6);
        self.given.yes(on);
        self.panel.set_names(on);
    }
    pub fn footers(&mut self, on: bool) {
        self.given.n(7);
        self.given.yes(on);
        self.panel.set_footers(on);
    }
    pub fn turn_look(&mut self) {
        self.given.n(8);
        writeln!(self.notes, "line {} another look", self.lines()).unwrap();
        self.look = 1 - self.look;
        self.revision += 1;
    }
    pub fn art_came(&mut self, is_other: bool) {
        if !is_other && CAME.load(Ordering::Relaxed) % 2 == 1 {
            self.art_came(true);
        }
        self.given.n(if is_other { 10 } else { 9 });
        if is_other { &CHANGED } else { &CAME }.fetch_add(1, Ordering::Relaxed);
    }
    pub fn build(&mut self, soft: bool) {
        self.given.n(11);
        self.given.yes(soft);
        let reset = self.is_first;
        self.renew(soft);
        self.with(|panel, cx| panel.pose(cx, &Clock { dt: 0.0, fraction: 0.0, interval: 0.5, playing: false, reduced: false, reset }));
        self.see(true);
    }
    fn renew(&mut self, soft: bool) {
        if !self.is_due() {
            return;
        }
        let met = Arc::new(Unheld::default());
        {
            let _within = met.enter();
            let from = Instant::now();
            self.with(|panel, cx| panel.rebuild(cx, fades(soft)));
            self.took(1, from);
        }
        if std::mem::take(&mut self.is_first) {
            for group in met.groups() {
                writeln!(self.out, " u {} {}", group.reason, group.data.iter().map(|(data, hour)| format!("{data}{}", p(hour))).collect::<Vec<_>>().join(",")).unwrap();
            }
        }
    }
    pub fn retime(&mut self, hour: i32) {
        if self.is_due() || self.table.as_ref().is_none_or(RawTable::says_hour) || self.panel.layout().is_none() {
            return;
        }
        self.given.n(13);
        self.given.int(hour);
        let by = hour - self.table.as_ref().unwrap().hour;
        let next = self.next.as_ref().map(|own| own.hour + by);
        let kept = self.panel.retime(hour, next);
        writeln!(self.out, "hour {kept}").unwrap();
        self.table.as_mut().unwrap().hour = hour;
        if let (Some(own), Some(hour)) = (&mut self.next, next) {
            own.hour = hour;
        }
        if !kept {
            self.set_models().unwrap();
        }
    }
    pub fn beat(&mut self, beat: Beat) {
        self.given.n(14);
        writeln!(self.notes, "line {} {beat:?}", self.lines()).unwrap();
        for x in [beat.dt, beat.fraction, beat.interval] {
            self.given.real(x);
        }
        for on in [beat.playing, beat.reduced, beat.reset, beat.fades] {
            self.given.yes(on);
        }
        let clock = Clock { dt: beat.dt, fraction: beat.fraction, interval: beat.interval, playing: beat.playing, reduced: beat.reduced, reset: beat.reset };
        let from = Instant::now();
        let looked = self.with(|panel, cx| panel.pose(cx, &clock));
        self.took(3, from);
        self.renew(beat.fades);
        let clock = Clock { dt: 0.0, reset: false, ..clock };
        let from = Instant::now();
        self.with(|panel, cx| panel.pose(cx, &clock));
        self.took(3, from);
        let due = if self.panel.rail_drag.is_some() { "drag".to_owned() } else { p(&self.panel.due()) };
        writeln!(self.out, "frame {looked} {due}").unwrap();
        self.see(false);
        if beat.dt < 1.0 && self.panel.state().list.hover.as_ref().is_some_and(|target| self.is_gone(target)) {
            self.beat(Beat { dt: 1.0, reset: false, ..beat });
        }
    }
    fn is_gone(&self, target: &TableTarget) -> bool {
        let (Some(model), Some(laid)) = (self.panel.model(), self.panel.layout()) else { return false };
        let mut list = widget_core::ListState::default();
        list.hover = Some(target.clone());
        TableFamily::pointed(model, &TableState { list, ..TableState::default() }, laid).as_ref() != Some(target)
    }
    fn points_at_gone(&self, at: Point) -> bool {
        let Some(Target::Body(target)) = self.panel.over(at) else { return false };
        self.is_gone(&target)
    }
    pub fn act(&mut self, act: Act) {
        if let Act::Press(at, _) | Act::Release(at, _) = act {
            for _ in 0..3 {
                if self.points_at_gone(at) {
                    self.beat(Beat { dt: 1.0, fraction: 0.0, interval: 2.0, playing: false, reduced: false, reset: false, fades: true });
                }
            }
        }
        self.given.n(12);
        self.write_act(act);
        writeln!(self.notes, "line {} {act:?}", self.lines()).unwrap();
        let before = self.panel.state().clone();
        let button = |primary: bool| if primary { Button::Primary } else { Button::Secondary };
        let from = Instant::now();
        let done = self.with(|panel, cx| match act {
            Act::Move(at) => panel.pointer_move(cx, at),
            Act::Leave => panel.pointer_leave(cx),
            Act::Press(at, primary) => panel.press(cx, at, button(primary)),
            Act::Release(at, primary) => panel.release(cx, at, button(primary)),
            Act::Wheel(at, by, step) => panel.wheel(cx, at, by, step),
            Act::Key(nav, mods, now) => panel.key(cx, nav, mods, now),
            Act::Focus(on) => panel.focus(cx, on),
            Act::Activate(key) => panel.activate(cx, key),
            Act::Tab(back) => {
                let _ = panel.tab(back);
                Vec::new()
            }
        });
        self.took(2, from);
        let mut said: Vec<String> = done.iter().map(intent_text).collect();
        if !self.panel.drilling().steps.is_empty() {
            said.extend(self.panel.drilling().steps.iter().map(|into| format!("drill {} {}", into.name, into.ids.join("/"))));
            self.panel.set_drilling(widget_core::drill::Drilling::default());
        }
        if matches!(act, Act::Wheel(..)) {
            writeln!(self.out, "used {}", !said.is_empty() || *self.panel.state() != before).unwrap();
        }
        let keyed = match self.panel.keyed() {
            None => "-".to_owned(),
            Some(KeyStop::Panel) => "panel".to_owned(),
            Some(KeyStop::Control(control)) => format!("{control:?}"),
            Some(KeyStop::Body(at)) => format!("body {at}"),
        };
        writeln!(self.out, "did {} {keyed}", said.join(";")).unwrap();
        self.is_moving = self.table.as_ref().is_some_and(|own| own.log.is_some());
        self.see_state();
        self.is_moving = false;
    }
    fn write_act(&mut self, act: Act) {
        let g = &mut self.given;
        let at = |g: &mut Given, kind: u64, at: Point| {
            g.n(kind);
            g.real(at.x);
            g.real(at.y);
        };
        match act {
            Act::Move(to) => at(g, 0, to),
            Act::Leave => g.n(1),
            Act::Press(to, primary) => {
                at(g, 2, to);
                g.yes(primary);
            }
            Act::Release(to, primary) => {
                at(g, 3, to);
                g.yes(primary);
            }
            Act::Wheel(to, by, step) => {
                at(g, 4, to);
                g.real(by.x);
                g.real(by.y);
                let (kind, count) = match step {
                    Step::Free => (0, 0),
                    Step::Notches(count) => (1, count),
                    Step::Pages(count) => (2, count),
                };
                g.n(kind);
                g.int(count);
            }
            Act::Key(nav, mods, now) => {
                g.n(5);
                match nav {
                    Nav::Char(c) => {
                        g.n(99);
                        g.n(u64::from(u32::from(c)));
                    }
                    nav => {
                        g.n(NAVS.iter().position(|own| *own == nav).unwrap() as u64);
                        g.n(0);
                    }
                }
                for on in [mods.shift, mods.ctrl, mods.alt] {
                    g.yes(on);
                }
                g.n(now);
            }
            Act::Focus(on) => {
                g.n(6);
                g.yes(on);
            }
            Act::Activate(key) => {
                g.n(7);
                g.n(key.0);
            }
            Act::Tab(back) => {
                g.n(8);
                g.yes(back);
            }
        }
    }
    fn see_state(&mut self) {
        if self.quiet {
            return;
        }
        let key = |own: &Option<TableTarget>| p(&own.as_ref().map(|own| hit_key(&Target::Body(own.clone())).0));
        let s = self.panel.state();
        let list = &s.list;
        let is_there = s.resizing.is_some() || s.dragging.is_some() || self.panel.model().zip(self.panel.layout()).is_none_or(|(model, laid)| match TableFamily::pointed(model, &TableState { cell: None, ..s.clone() }, laid) {
            Some(target) => list.hover.as_ref() == Some(&target),
            None => false,
        });
        let hover = list.hover.clone().filter(|_| is_there);
        let open: Vec<String> = s.open.iter().map(|(key, on)| format!("{}{}", key.as_str(), p(on))).collect();
        writeln!(self.out, " l {} {} {}{} {} {}", key(&hover), key(&list.focus), p(&list.keyboard), p(&list.focused), if self.is_moving { "-".to_owned() } else { p(&list.scroll.at()) }, p(&s.scroll_x)).unwrap();
        writeln!(
            self.out,
            " z {} {} {} {} {} [{}] {} {} {}",
            s.sort.as_ref().map_or("-".to_owned(), |(key, direction)| format!("{key}{}", p(&(*direction == Direction::Descending)))),
            s.cell.as_deref().unwrap_or("-"),
            p(&s.seen),
            s.anchor.as_ref().filter(|_| !self.is_moving).map_or("-".to_owned(), |own| format!("{} {} {} {}", own.key.as_str(), p(&own.top), p(&own.scroll), p(&own.newest))),
            s.top.map_or("-".to_owned(), |top| top.to_string()),
            open.join(" "),
            choices_text(&s.choices),
            s.resizing.as_ref().map_or("-".to_owned(), |own| format!("{} {} {}", own.column, p(&own.from), p(&own.width))),
            s.dragging.as_ref().map_or("-".to_owned(), |own| format!("{} {}", own.column, p(&own.moved))),
        )
        .unwrap();
        let tip = self.panel.tooltip().map_or("-".to_owned(), |tip| tip_text(&tip));
        writeln!(self.out, " t {tip}").unwrap();
    }
    pub fn see(&mut self, whole: bool) {
        if self.quiet {
            let _ = self.panel.scene_mut().patch();
            return;
        }
        self.see_state();
        let foot = self.panel.foot();
        writeln!(self.out, " f {} | {} {} {} | {}", foot.scope.as_ref().map_or("-".to_owned(), |scope| scope.text()), p(&foot.all.map(|all| all as u64)), p(&foot.share), foot.total.is_some(), p(&self.panel.drawn_view().and_then(|own| own.shown))).unwrap();
        if whole && let (Some(model), Some(laid)) = (self.panel.model(), self.panel.layout()) {
            let natural = TableFamily::natural(model, laid, self.panel.state()).unwrap();
            writeln!(self.out, " w {} {} {} {} {} {}", p(&natural.width), p(&natural.height), natural.grows, p(&natural.aspect), p(&natural.every), natural.stretches).unwrap();
            self.out.push_str(&menu_text(model, self.panel.state(), laid));
            for own in TableFamily::drawn(model, laid) {
                writeln!(self.out, " d {} {} {:?}", own.subject, own.fact, own.shown).unwrap();
            }
        }
        let scene = self.panel.scene_mut();
        if let Some(now) = scene.patch().clips {
            self.clips = now;
        }
        writeln!(self.out, " c {}", self.clips.iter().map(|&clip| rect_text(clip)).collect::<Vec<_>>().join(" ")).unwrap();
        for (m, s) in scene.draw_iter() {
            let mut sum = 0xcbf2_9ce4_8422_2325u64;
            for &word in bytemuck::cast_slice::<Record, u32>(&[m]).iter().chain(bytemuck::cast_slice::<SlotRecord, u32>(&[s])) {
                sum = (sum ^ u64::from(word)).wrapping_mul(0x0000_0100_0000_01b3);
            }
            writeln!(self.out, " m {} {} {} {:x} {} {} {} {sum:x}", m.kind, p(&m.a[0]), p(&m.a[1]), m.color, p(&s.opacity), p(&s.translate[0]), p(&s.translate[1])).unwrap();
        }
        if whole {
            for n in scene.semantics() {
                writeln!(self.out, " n {}", node_text(&n)).unwrap();
            }
            let mut keys: Vec<Key> = scene.hit_keys().collect();
            keys.sort_by_key(|key| key.0);
            keys.dedup();
            for key in keys {
                writeln!(self.out, " h {} {}", key.0, scene.extent(key).map_or("-".to_owned(), rect_text)).unwrap();
            }
        }
        writeln!(self.out, " s {} {}", scene.mark_count(), scene.faults()).unwrap();
    }
}
fn node_text(n: &Node) -> String {
    let grid = match n.grid {
        None => "-".to_owned(),
        Some(Grid::Table { rows, columns, tree }) => format!("table {rows} {columns} {tree}"),
        Some(Grid::Row { index, level, expanded }) => format!("row {index} {} {}", p(&level), p(&expanded)),
    };
    format!("{} {:?} {} {} {} {} {} {} {grid} {}", n.key.0, n.role, rect_text(n.bounds), p(&n.name), p(&n.label), p(&n.value.as_ref().map(|v| (v.printed.clone(), v.spoken.clone()))), p(&n.hour), p(&n.parent.map(|at| at.0)), p(&n.pressed))
}
fn menu_text(model: &TableModel, state: &TableState, laid: &<TableFamily as Family>::Layout) -> String {
    let mut out = String::new();
    let menu = widget_table::menu_laid(model, state, Some(laid));
    let (density, bars, rank) = menu.defaults;
    writeln!(out, " a {:?} {:?} {} | {density:?} {bars:?} {rank} | {} {} {} {} {}", menu.density, menu.bars, menu.rank, menu.ranked, menu.heads, menu.bars_offered, menu.widths_set, menu.order_changed).unwrap();
    for own in &menu.columns {
        writeln!(out, " a {} {} {}{}{} {} {}{}{}", own.key, own.label, p(&own.shown), p(&own.locked), p(&own.optional), p(&own.names), p(&own.cramped), p(&own.none), p(&own.unrecorded)).unwrap();
        let made = [menu.moved(&own.key, 1), menu.moved(&own.key, -2), menu.placed(&own.key, 3), menu.shown(&own.key, !own.shown), menu.kept(&own.key), menu.choices().named_as(&own.key, true)];
        writeln!(out, " a {}", made.iter().map(choices_text).collect::<Vec<_>>().join(" ")).unwrap();
    }
    writeln!(out, " a {} {} {}", choices_text(&menu.choices().reset_order()), choices_text(&menu.choices().fitted()), p(&widget_table::country_column(model).map(|at| at as u64 - 1))).unwrap();
    writeln!(out, " a {} | {}", widget_table::sorted_keys(model, state).iter().map(RowKey::as_str).collect::<Vec<_>>().join(" "), widget_core::model::Model::names_countries(model)).unwrap();
    for row in 0..model.len().min(3) {
        writeln!(out, " a {}", (1..model.columns().len()).map(|column| p(&widget_table::exact_text(model, row, column))).collect::<Vec<_>>().join(" ")).unwrap();
    }
    out
}
fn choices_text(x: &Choices) -> String {
    let columns: Vec<String> = x.columns.iter().map(|(key, own)| format!("{key}{}{}{}", p(&own.shown), p(&own.names), p(&own.width.map(u32::from)))).collect();
    format!("<{} {} {}>", x.order.join(","), columns.join(","), x.opened)
}
fn rect_text(r: Rect) -> String {
    r.to_array().map(|v| p(&v)).join(" ")
}
fn art_text(art: Option<&Art>) -> String {
    art.map_or("-".to_owned(), |own| format!("{}:{}", own.handle, own.short))
}
fn pair_text(pair: Option<&Pair>) -> String {
    pair.map_or("-".to_owned(), |own| format!("{}>{}", own.from, own.to))
}
fn value_text(x: &TipValue) -> String {
    match x {
        TipValue::Figure(words) => format!("F{words}"),
        TipValue::WithCount { count, figure } => format!("C{count}/{figure}"),
        TipValue::NotRecorded => "N".to_owned(),
        TipValue::NotApplicable => "A".to_owned(),
        TipValue::Pending => "P".to_owned(),
        TipValue::Text(words) => format!("T{words}"),
        TipValue::List(list) => format!("L{} {}", list.items.iter().map(|(name, count)| format!("{name}*{count}")).collect::<Vec<_>>().join(","), list.more),
        TipValue::Pair(pair) => format!("R{}", pair_text(Some(pair))),
        TipValue::Comparison { heads, values, .. } => format!("V{}/{}", heads.join(","), values.join(",")),
    }
}
fn row_text(x: &TipRow) -> String {
    let of = x.of.as_ref().map_or("-".to_owned(), |of| format!("{}.{}.{}", of.row.as_ref().map_or("", RowKey::as_str), of.field, of.part.as_deref().unwrap_or("")));
    format!(
        "{}|{}|{:?}|{}|{}{}{}{}|{}|{}|{}|{}|{of}|{}|{}|{}|{}|{}",
        x.label,
        value_text(&x.value),
        x.tone,
        p(&x.hour),
        p(&x.indent),
        p(&x.divider),
        p(&x.strong),
        p(&x.seen),
        art_text(x.art.as_ref()),
        art_text(x.label_icon.as_ref()),
        art_text(x.pair_art.as_ref()),
        pair_text(x.pair.as_ref()),
        p(&x.date),
        x.aside.is_some(),
        x.cells.join(","),
        x.mix.len(),
        x.swatch.is_some()
    )
}
fn tip_text(x: &Tooltip) -> String {
    let mut out = format!(
        "{}|{}|{}|{}|{}|{}{}{}{}|{}|{}|{}|{}",
        x.title,
        p(&x.sub),
        p(&x.hour),
        x.click.map_or("-".to_owned(), |click| format!("{click:?}")),
        rect_text(x.anchor),
        p(&x.title_seen),
        p(&x.hour_seen),
        p(&x.inside),
        p(&x.names_all),
        art_text(x.art.as_ref()),
        art_text(x.pair_art.as_ref()),
        pair_text(x.pair.as_ref()),
        p(&x.keys)
    );
    for row in &x.rows {
        write!(out, "\n  r {}", row_text(row)).unwrap();
    }
    out
}
fn intent_text(intent: &Intent) -> String {
    match intent {
        Intent::Control(control) => format!("{control:?}"),
        Intent::State(Action::Pick(pick)) => {
            let set = match &pick.set {
                Set::Choice(choice) => choice.to_string(),
                Set::Toggle(on) => on.to_string(),
                Set::Every => "every".to_owned(),
            };
            format!("pick {} {set} {}", pick.option, pick.label)
        }
        Intent::State(action) => format!("do {}", action.label()),
        Intent::OpenDetail(open) => format!("open {} {} {} {}", open.endpoint.0, open.subject.0, open.source.map_or("-".to_owned(), rect_text), p(&open.hour)),
        Intent::Copy { text } => format!("copy {}", p(text)),
        Intent::IconMenu { at } => format!("icon {} {}", at.0, at.1),
        Intent::Announce(text) => format!("say {text}"),
        Intent::Drill(into) => format!("drill {} {}", into.name, into.ids.join("/")),
        Intent::Rows { option, keys } => format!("rows {option} {}", keys.join(",")),
        Intent::Collect { into, option, key } => format!("collect {into} {option} {key}"),
        Intent::ChooseColumns => "columns".to_owned(),
    }
}
