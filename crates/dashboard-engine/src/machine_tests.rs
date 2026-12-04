use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dataset::catalogue::FACTORY_GROUPS;
use dataset::{Instance, State};
use proptest::prelude::*;
use scene_marks::record::Record;
use scene_marks::{Fades, Rect};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use timeline::{Quality, Span};
use views::{Family as Families, OptionValue, Options, Param, Program, Read as Reads, View};
use widget_bars::Bars;
use widget_core::body::Retry;
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::testing::MonoMeasure;
use widget_core::{Body, Ctx, Direction, Family, Fixed, Format, Panel, Reason, TextValue, TimeChip, Value};
use widget_table::{TableBuilder, TableFamily, TableModel};

use crate::cadence::{Clock, on_grid, stride};
use crate::core::{AHEAD, Content, Damage, Delivery, Found, Progress, Request};
use crate::hosted::{BuiltProgram, model};
use crate::page::{Page, Placement};
use crate::store::{Read, reach, window_at};
use crate::stream_tests::{CHART, Memory, chart};
use dataset::chart_read::{self, Edge};
use dataset::stream::Reading as Said;
use dataset::stream_out::SeriesOut;
use views::{Base, Gain, Scope, Slice, Window};
use widget_time_chart::TimeChart;

const FIRST: i32 = 1_000;
const LAST: i32 = 2_499;
const UNIT: i32 = 168;
const LATE: u64 = 3;
const QUIET: usize = 6;
const JUDGED: u64 = 8;
const SPEEDS: [f64; 7] = [0.0, 15.0, 30.0, 60.0, 240.0, 720.0, 1_440.0];
const FAILURE: &str = "the store could not read this hour";
const WIDGETS: usize = 4;
const TABLE_WIDGET: usize = 2;
const STREAM_WIDGET: usize = 3;
const DT: f32 = 1.0 / 60.0;
const RECT: Rect = Rect::new(0.0, 0.0, 480.0, 300.0);

fn unit_of(hour: i32) -> Span {
    let first = FIRST + (hour - FIRST).div_euclid(UNIT) * UNIT;
    Span::new(first, (first + UNIT - 1).min(LAST)).unwrap()
}

fn within(unit: Span, hour: i32) -> bool {
    (unit.first()..=unit.last()).contains(&hour)
}

fn touched(scope: Option<&Scope>, hour: i32) -> (i32, i32) {
    scope.map_or((hour, hour), |scope| reach(Span::new(FIRST, LAST).unwrap(), scope, hour))
}

fn blocked(unit: Span, scope: Option<&Scope>, hour: i32) -> bool {
    let (first, last) = touched(scope, hour);
    unit.first() <= last && unit.last() >= first
}

fn refused(hour: i32) -> bool {
    hour.rem_euclid(37) == 0
}

fn recorded(hour: i32) -> bool {
    (FIRST..=LAST).contains(&hour)
}

fn lacks(hour: i32) -> bool {
    hour.rem_euclid(7) == 3
}

fn drawable(widget: usize, hour: i32) -> bool {
    widget == STREAM_WIDGET || !refused(hour) && (widget == 0 || !lacks(hour))
}

fn table(_: &Options, state: &State, _: &dataset::rows::Population, _: &views::Beside<'_>, hour: i32) -> Result<widget_core::model::Valid<TableModel>, String> {
    let t = &state.table;
    let total = t.column("all.available").ok_or("the dataset holds no factory totals")?;
    t.position(&RowKey::from("AAA")).ok_or_else(|| format!("The recording holds no row for AAA at {hour}"))?;
    let mut b = TableBuilder::new(hour);
    let value = b.figure("value", "Factories", Format::Integer).id();
    b.sort(value, Direction::Descending);
    for (i, row) in t.rows().iter().enumerate() {
        b.row(row.key.as_str()).value(value, t.cell(i, total).value().cloned().ok_or("a total is missing")?);
    }
    b.build().map_err(|e| e.to_string())
}

static TABLE: View = View {
    kind: "test",
    view: "table",
    title: "Factories by owner",
    group: "Test",
    label: "Table",
    family: Families::Table,
    reads: &[Reads { dataset: &dataset::catalogue::ARMY, params: &[("count", Param::Fixed("owner"))] }],
    options: &[],
    program: Program::Table(table),
    choose: None,
};

fn grade(quality: Quality) -> u8 {
    match quality {
        Quality::Exact => 2,
        Quality::Coarse => 1,
        Quality::Beyond => 0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Drawn {
    generation: u64,
    shows: i32,
    grade: u8,
}

impl Drawn {
    fn rank(self) -> (i32, u8) {
        (self.shows, self.grade)
    }

    fn code(self) -> Fixed {
        Fixed::from((i64::try_from(self.generation).unwrap() * 10_000 + i64::from(self.shows - FIRST)) * 10 + i64::from(self.grade) + 1)
    }

    fn decode(value: Fixed) -> Option<Drawn> {
        let units = i64::try_from(value.units()).ok()?.checked_sub(1).filter(|units| *units >= 0)?;
        Some(Drawn { generation: u64::try_from(units / 100_000).ok()?, shows: FIRST + i32::try_from(units / 10 % 10_000).ok()?, grade: u8::try_from(units % 10).ok()? })
    }
}

#[derive(Clone, Copy, Debug)]
struct Frontiers {
    fine: i32,
    coarse: i32,
}

impl Frontiers {
    fn progress(self) -> Progress {
        let count = |through: i32| u64::try_from(through.min(LAST) - FIRST + 1).unwrap_or(0);
        Progress { hours_baked: count(self.fine), hours: count(LAST), days_baked: count(self.coarse) / 24, days: count(LAST) / 24, revision: 0 }
    }
}

struct World {
    now: Frontiers,
    states: HashMap<(u64, i32, u8), Arc<State>>,
    damaged: Vec<Span>,
    wounds: HashMap<i32, u64>,
    streams: HashMap<(u64, u8), Memory>,
    windows: HashMap<(u64, u8, Scope), (Arc<Window>, Edge, i32, u32)>,
}

fn coded(generation: u64, grade: u8) -> Memory {
    let branch = Span::new(FIRST, LAST).unwrap();
    let mut out = SeriesOut::new("no row");
    let mut hours = Vec::new();
    for hour in FIRST..=LAST {
        out.begin(hour);
        out.lit();
        let code = Drawn { generation, shows: hour, grade }.code();
        out.set(0, Said::Value(i64::try_from(code.units()).unwrap()));
        for (key, from, until) in [(40, FIRST, LAST), (30, FIRST + 161, LAST), (10, FIRST + 397, FIRST + 1_203), (20, FIRST + 655, LAST), (10, FIRST + 1_291, LAST)] {
            if (from..=until).contains(&hour) {
                out.set(key, Said::Value(i64::from(hour - from) / 50));
            } else if hour == until + 1 {
                out.gone(key);
            }
        }
        let mut bytes = Vec::new();
        if hour == FIRST {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        hours.push((hour, bytes));
    }
    Memory::of(branch, &hours)
}

fn tagged(gains: Vec<chart_read::Gain>, shift: u32) -> Vec<(i32, Gain)> {
    gains
        .into_iter()
        .map(|g| {
            let hour = match &g {
                chart_read::Gain::Hour { hour, .. } => *hour,
                chart_read::Gain::Closed { bucket } => i32::try_from((bucket + 1) << shift).unwrap(),
            };
            (hour, Gain::Series(g))
        })
        .collect()
}

impl World {
    fn new(now: Frontiers) -> Self {
        World { now, states: HashMap::new(), damaged: Vec::new(), wounds: HashMap::new(), streams: HashMap::new(), windows: HashMap::new() }
    }

    fn window(&mut self, generation: u64, quality: Quality, hour: i32, through: i32, scope: Scope) -> Content {
        let grade = grade(quality);
        let memory = self.streams.entry((generation, grade)).or_insert_with(|| coded(generation, grade));
        let (first, shift) = window_at(Span::new(FIRST, LAST).unwrap(), &scope, hour);
        let key = (generation, grade, scope);
        let reuse = self.windows.get(&key).is_some_and(|(w, _, f, s)| *f == first && *s == shift && w.read <= through);
        if !reuse {
            let mut read = chart_read::read(memory, None, first, through, shift).unwrap();
            let gains = tagged(std::mem::take(&mut read.gains), shift);
            let edge = read.edge.clone();
            self.windows.insert(key.clone(), (Window::new(Base::Series(Box::new(read)), first, through, gains), edge, first, shift));
        }
        let (window, edge, _, shift) = self.windows.get_mut(&key).unwrap();
        if through > window.through() {
            let appended = edge.append(memory, through);
            assert_eq!(appended.failed, None, "the hours append");
            window.extend(edge.through.unwrap_or(edge.from.saturating_sub(1)), tagged(appended.gains, *shift));
        }
        Content::Window(Slice { window: Arc::clone(window), through })
    }

    fn state(&mut self, generation: u64, shows: i32, quality: Quality) -> Arc<State> {
        let drawn = Drawn { generation, shows, grade: grade(quality) };
        Arc::clone(self.states.entry((generation, shows, drawn.grade)).or_insert_with(|| {
            if refused(shows) {
                return Arc::new(State::with_missing(Table::default(), format!("hour {shows} is not recorded")));
            }
            let mut columns = vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art")];
            columns.extend(FACTORY_GROUPS.iter().chain(&["all"]).map(|g| Column::new(format!("{g}.available"), *g)));
            let mut table = Table::new(columns);
            for (i, tag) in ["AAA", "BBB"].into_iter().enumerate().filter(|(_, tag)| *tag != "AAA" || !lacks(shows)) {
                let mut cells = vec![Cell::Text(TextValue::from_option(Some(tag), Reason::new("no name").unwrap())), Cell::Paint(Paint::Series(i as u8)), Cell::Empty];
                cells.extend((0..=FACTORY_GROUPS.len()).map(|_| Cell::Value(Value::known(drawn.code()))));
                table.push(RowKey::from(tag), cells).unwrap();
            }
            Arc::new(State::new(table))
        }))
    }

    fn answer(&mut self, at: Frontiers, request: &Request) -> Found {
        let damaged = self.damaged.clone();
        self.answer_with(at, &damaged, request)
    }

    fn answer_with(&mut self, at: Frontiers, damaged: &[Span], request: &Request) -> Found {
        let (hour, generation) = (request.hour, request.generation);
        if !recorded(hour) {
            return Found::Outside;
        }
        if let Some(unit) = damaged.iter().filter(|u| blocked(**u, request.window.as_ref(), hour)).min_by_key(|u| u.first()) {
            let wound = self.wounds.get(&unit.first()).copied().unwrap_or(0);
            return Found::Damaged { chunk: *unit, why: format!("synthetic damage {wound} of hours {} to {}", unit.first(), unit.last()), bake: 0 };
        }
        if let Some(scope) = request.window.clone() {
            if hour <= at.fine {
                return Found::Reading { shows: hour, quality: Quality::Exact, content: self.window(generation, Quality::Exact, hour, hour, scope) };
            }
            if at.fine >= FIRST {
                return Found::Reading { shows: at.fine, quality: Quality::Beyond, content: self.window(generation, Quality::Beyond, hour, at.fine, scope) };
            }
            return Found::Nothing;
        }
        if hour <= at.fine {
            return Found::Reading { shows: hour, quality: Quality::Exact, content: Content::Table(self.state(generation, hour, Quality::Exact)) };
        }
        if hour <= at.coarse {
            let shows = (hour - hour.rem_euclid(24)).max(at.fine).max(FIRST);
            return Found::Reading { shows, quality: Quality::Coarse, content: Content::Table(self.state(generation, shows, Quality::Coarse)) };
        }
        if at.fine >= FIRST {
            return Found::Reading { shows: at.fine, quality: Quality::Beyond, content: Content::Table(self.state(generation, at.fine, Quality::Beyond)) };
        }
        Found::Nothing
    }
}

impl Read for World {
    fn read(&mut self, _: &Instance, request: &Request) -> Delivery {
        let found = self.answer(self.now, request);
        Delivery { request: request.clone(), found }
    }

    fn progress(&mut self, _: &Instance) -> Progress {
        self.now.progress()
    }
}

#[derive(Clone, Copy, Debug)]
enum How {
    Now,
    Then,
    Fail,
    Damage(usize),
}

#[derive(Clone, Debug)]
enum Op {
    Play { advance: f64, speed: usize, playing: bool },
    Rate { thirty: bool },
    Seek { to: i32, playing: bool },
    Bake { fine: i32, coarse: i32, report: bool },
    Report,
    Deliver { pick: usize },
    Fail { pick: usize },
    Damage { pick: usize },
    DeliverAll,
    Retry,
    Repair,
    Place { pick: usize },
    Hide { pick: usize },
    Show { pick: usize },
    Remove,
    Restore,
    Reopt,
    Rearrange { pick: usize },
    Busy { pick: usize },
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (0.0f64..30.0, 0..SPEEDS.len(), any::<bool>()).prop_map(|(advance, speed, playing)| Op::Play { advance, speed, playing }),
        1 => any::<bool>().prop_map(|thirty| Op::Rate { thirty }),
        1 => (FIRST - 40..LAST + 40, any::<bool>()).prop_map(|(to, playing)| Op::Seek { to, playing }),
        1 => (0..60i32, 0..90i32, any::<bool>()).prop_map(|(fine, coarse, report)| Op::Bake { fine, coarse, report }),
        1 => Just(Op::Report),
        4 => any::<usize>().prop_map(|pick| Op::Deliver { pick }),
        1 => any::<usize>().prop_map(|pick| Op::Fail { pick }),
        1 => any::<usize>().prop_map(|pick| Op::Damage { pick }),
        1 => Just(Op::DeliverAll),
        1 => Just(Op::Retry),
        1 => Just(Op::Repair),
        1 => any::<usize>().prop_map(|pick| Op::Place { pick }),
        1 => any::<usize>().prop_map(|pick| Op::Hide { pick }),
        1 => any::<usize>().prop_map(|pick| Op::Show { pick }),
        1 => Just(Op::Remove),
        1 => Just(Op::Restore),
        1 => Just(Op::Reopt),
        1 => any::<usize>().prop_map(|pick| Op::Rearrange { pick }),
        2 => any::<usize>().prop_map(|pick| Op::Busy { pick }),
    ]
}

#[derive(Clone, Debug)]
struct Told {
    found: Found,
    issued: u64,
    retried: bool,
    kept: bool,
}

impl Told {
    fn exact(&self, hour: i32) -> Option<&Content> {
        match &self.found {
            Found::Reading { shows, quality: Quality::Exact, content } if *shows == hour => Some(content),
            _ => None,
        }
    }

    fn drawable_exact(&self, widget: usize, hour: i32) -> bool {
        self.exact(hour).is_some() && drawable(widget, hour)
    }
}

struct Kit {
    tokens: Tokens,
    styles: FamilyStyles,
    text: MonoMeasure,
}

impl Kit {
    fn new() -> Self {
        Self { tokens: Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), styles: FamilyStyles::at(Scale::ONE), text: MonoMeasure { em: 0.55 } }
    }
}

struct Expected {
    hour: i32,
    grid: i32,
    slot: i32,
    stride: i32,
    playing: bool,
    generation: u64,
    next: Option<i32>,
    fraction: f32,
    interval: f32,
}

fn expected(clock: &Clock) -> Expected {
    let hour = clock.position.floor() as i32;
    let generation = clock.generation;
    let playing = clock.playing;
    let moving = playing && clock.speed > 0.0;
    let interval = |stride: i32| if moving { (f64::from(stride) / clock.speed) as f32 } else { f32::INFINITY };
    if playing && hour >= LAST {
        return Expected { hour: LAST, grid: LAST, slot: LAST, stride: 1, playing, generation, next: None, fraction: 0.0, interval: interval(1) };
    }
    let stride = if playing { stride(clock.speed, clock.frame_rate) } else { 1 };
    let grid = on_grid(hour, stride);
    let slot = grid.max(FIRST).min(hour);
    let interval = interval(stride);
    if playing && clock.speed < clock.frame_rate {
        return Expected { hour, grid, slot, stride, playing, generation, next: Some(hour + 1), fraction: (clock.position - f64::from(hour)) as f32, interval };
    }
    Expected { hour, grid, slot, stride, playing, generation, next: None, fraction: 0.0, interval }
}

#[derive(Debug, PartialEq)]
struct Shown {
    body: Body,
    chip: Option<TimeChip>,
    hour: Option<i32>,
    drawn: Option<Drawn>,
    lookahead: Option<i32>,
    fraction: f32,
}

#[derive(Clone, Debug)]
struct Pending {
    tag: u64,
    request: Request,
    then: Frontiers,
    damaged: Vec<Span>,
}

struct Run {
    page: Page,
    kit: Kit,
    fades: bool,
    floor: u64,
    views: Vec<(&'static View, Options)>,
    present: [bool; WIDGETS],
    world: World,
    clock: Clock,
    pending: Vec<Pending>,
    tags: u64,
    live: HashMap<u64, (Request, u64)>,
    revisions: HashMap<usize, (Progress, u64)>,
    told: HashMap<(usize, i32, u64), Told>,
    delivered: Vec<(usize, Drawn)>,
    taken: HashMap<usize, u64>,
    best: [Option<(u64, (i32, u8))>; WIDGETS],
    newest: [Option<u64>; WIDGETS],
    reports: Vec<Damage>,
    owed: Vec<(Instance, Span)>,
    motion: Option<(f64, bool, f64)>,
    hidden: [bool; WIDGETS],
    blind: [Vec<Drawn>; WIDGETS],
    due: HashSet<(usize, Drawn)>,
    busy: [bool; WIDGETS],
    late: [u64; WIDGETS],
    last: [Option<Shown>; WIDGETS],
}

fn placements(views: &[(&'static View, Options)], present: &[bool; WIDGETS]) -> Vec<Placement> {
    views.iter().zip(0..).filter(|(_, key)| present[usize::try_from(*key).unwrap()]).map(|((view, options), key)| Placement { key, view, options: options.clone(), rect: RECT }).collect()
}

impl Run {
    fn new(case: &Case) -> Self {
        let race = ::catalogue::view("factories", "race").unwrap();
        let country = ::catalogue::view("factories", "country").unwrap();
        let views = vec![(race, race.options(Vec::new()).unwrap()), (country, country.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("AAA"))))]).unwrap()), (&TABLE, TABLE.options(Vec::new()).unwrap()), (&CHART, CHART.options(Vec::new()).unwrap())];
        let present = [true; WIDGETS];
        let mut page = Page::new(placements(&views, &present), Span::new(FIRST, LAST).unwrap()).unwrap();
        page.set_late(case.floor);
        let clock = Clock { position: f64::from(case.start), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
        Run {
            page,
            kit: Kit::new(),
            fades: case.fades,
            floor: case.floor,
            views,
            present,
            world: World::new(Frontiers { fine: case.fine, coarse: case.coarse.max(case.fine) }),
            clock,
            pending: Vec::new(),
            tags: 0,
            live: HashMap::new(),
            revisions: HashMap::new(),
            told: HashMap::new(),
            delivered: Vec::new(),
        taken: HashMap::new(),
            best: [None; WIDGETS],
            newest: [None; WIDGETS],
            reports: Vec::new(),
            owed: Vec::new(),
            motion: None,
            hidden: [false; WIDGETS],
            blind: std::array::from_fn(|_| Vec::new()),
            due: HashSet::new(),
            busy: [false; WIDGETS],
            late: [0; WIDGETS],
            last: std::array::from_fn(|_| None),
        }
    }

    fn index(&self, widget: usize) -> usize {
        (0..widget).filter(|&w| self.present[w]).count()
    }

    fn source_of(&self, widget: usize) -> usize {
        self.page.hosted(self.index(widget)).source()
    }

    fn shown_widgets(&self) -> Vec<usize> {
        (0..WIDGETS).filter(|&w| self.present[w] && !self.hidden[w]).collect()
    }

    fn sources(&self) -> Vec<usize> {
        self.page.sources().map(|(s, _)| s).collect()
    }

    fn known_damaged(&self, source: usize, hour: i32) -> Option<Span> {
        let instance = self.page.engine().instance(source);
        let scope = self.page.engine().scope(source);
        self.reports.iter().map(|d| (&d.instance, d.chunk)).chain(self.owed.iter().map(|(i, c)| (i, *c))).filter(|(i, c)| *i == instance && blocked(*c, scope.as_ref(), hour)).map(|(_, c)| c).min_by_key(|c| c.first())
    }

    fn told(&self, source: usize, hour: i32) -> Option<&Told> {
        self.told.get(&(source, hour, self.clock.generation)).filter(|t| !t.retried)
    }

    fn outstanding(&self, source: usize) -> impl Iterator<Item = i32> + '_ {
        let g = self.clock.generation;
        self.live.values().filter(move |(r, _)| r.source == source && r.generation == g).map(|(r, _)| r.hour)
    }

    fn at(&self, source: usize, at: &Expected) -> i32 {
        let g = self.clock.generation;
        let within = |h: &i32| (at.slot..=at.hour).contains(h);
        let answered = self.told.iter().filter(|((s, _, generation), t)| *s == source && *generation == g && t.kept).map(|((_, h, _), _)| *h).filter(within).max();
        answered.or_else(|| self.outstanding(source).filter(within).max()).unwrap_or(at.hour)
    }

    fn delivered(&self, source: usize) -> impl Iterator<Item = &Drawn> {
        self.delivered.iter().filter(move |(s, _)| *s == source).map(|(_, d)| d)
    }

    fn revision(&self, source: usize) -> u64 {
        self.revisions.get(&source).map_or(0, |(_, r)| *r)
    }

    fn forget_source(&mut self, source: usize) {
        self.revisions.remove(&source);
        self.live.retain(|_, (r, _)| r.source != source);
        self.told.retain(|(s, _, _), _| *s != source);
        self.delivered.retain(|(s, _)| *s != source);
        self.due.retain(|(s, _)| *s != source);
    }

    fn asked(&mut self) -> Result<Vec<Request>, String> {
        let frame = self.page.frame(&self.clock);
        for damage in frame.damaged {
            let Some(at) = self.owed.iter().position(|(i, c)| *i == damage.instance && *c == damage.chunk) else {
                return Err(format!("the damage of {} for {:?} is reported again without a repair, or was never found", damage.instance, damage.chunk));
            };
            self.owed.remove(at);
            self.reports.push(damage);
        }
        if let Some((instance, chunk)) = self.owed.first() {
            return Err(format!("damage of {instance} for {chunk:?} found by a reply the engine took is not reported in the next frame"));
        }
        let requests = frame.requests;
        let at = expected(&self.clock);
        let motion = (self.clock.speed, self.clock.playing, self.clock.frame_rate);
        let changed = self.motion.replace(motion).is_some_and(|m| m != motion);
        let (kept, g) = (at.slot.min(LAST), self.clock.generation);
        let ahead = |hour: i32| changed && hour > at.hour;
        self.live.retain(|_, (r, _)| r.generation != g || r.hour >= kept && !ahead(r.hour));
        self.told.retain(|(_, hour, generation), _| *generation != g || !ahead(*hour));
        self.delivered.retain(|(_, d)| d.generation != g || !ahead(d.shows));
        for ((_, hour, _), t) in &mut self.told {
            t.kept &= *hour >= kept;
        }
        invariant_4_asked_again_only_once_coverage_moves_or_the_user_retries(self, &requests)?;
        self.come_due();
        Ok(requests)
    }

    fn ask(&mut self, requests: Vec<Request>) -> Vec<u64> {
        let snapshot = self.world.now;
        let sources: HashSet<usize> = requests.iter().map(|r| r.source).collect();
        let tags = requests
            .into_iter()
            .map(|request| {
                self.tags += 1;
                self.live.insert(self.tags, (request.clone(), self.revision(request.source)));
                self.pending.push(Pending { tag: self.tags, request, then: snapshot, damaged: self.world.damaged.clone() });
                self.tags
            })
            .collect();
        let g = self.clock.generation;
        for source in sources {
            let mut asked: Vec<(i32, u64)> = self.live.iter().filter(|(_, (r, _))| r.source == source && r.generation == g).map(|(tag, (r, _))| (r.hour, *tag)).collect();
            if asked.len() > AHEAD + 1 {
                asked.sort_unstable();
                for (_, tag) in &asked[AHEAD + 1..] {
                    self.live.remove(tag);
                }
            }
        }
        tags
    }

    fn bars(&self, widget: usize, content: &Content, hour: i32) -> Result<widget_core::model::Valid<widget_bars::BarsModel>, String> {
        let (view, options) = &self.views[widget];
        model(&BuiltProgram::of(view, options), options, content.table().ok_or("a bars widget reads a table")?, &views::Beside::NONE, hour)
    }

    fn refusal(&self, widget: usize, content: &Content, hour: i32) -> Option<String> {
        match (self.views[widget].0.family, content) {
            (Families::Table, Content::Table(state)) => table(&self.views[widget].1, state, &dataset::rows::population(state), &views::Beside::NONE, hour).err(),
            (Families::TimeChart, Content::Window(slice)) => chart(&self.views[widget].1, slice, &views::Beside::NONE, hour).err(),
            _ => self.bars(widget, content, hour).err(),
        }
    }

    fn shown(&self, widget: usize) -> Shown {
        shown_on(&self.page, self.index(widget))
    }

    fn report(&mut self) {
        let progress = self.world.now.progress();
        for source in self.sources() {
            let (seen, revision) = self.revisions.entry(source).or_insert((Progress::default(), 0));
            if *seen != progress {
                *seen = progress;
                *revision += 1;
            }
        }
        self.page.progress(&mut self.world);
    }

    fn frame(&mut self) -> Result<(), String> {
        let requests = self.asked()?;
        self.ask(requests);
        self.check()
    }

    fn deliver(&mut self, at: usize, how: How) -> Result<(), String> {
        self.hand(at, how)?;
        self.check()
    }

    fn show(&mut self, widget: usize, shown: bool) -> Result<(), String> {
        if !self.present[widget] || self.hidden[widget] == !shown {
            return Ok(());
        }
        self.page.show(self.index(widget), shown);
        self.hidden[widget] = !shown;
        if shown {
            let (source, g, clock) = (self.source_of(widget), self.clock.generation, expected(&self.clock).hour);
            let best = self.delivered(source).filter(|d| d.generation == g && d.shows <= clock).max_by_key(|d| d.rank()).copied();
            if let Some(best) = best.filter(|b| drawable(widget, b.shows)) {
                self.blind[widget].retain(|d| *d != best);
            }
        }
        self.check()
    }

    fn arrange(&mut self) -> Result<(), String> {
        let before: Vec<usize> = self.sources();
        self.page.arrange(placements(&self.views, &self.present)).map_err(|e| e.to_string())?;
        let after = self.sources();
        for source in before.into_iter().filter(|s| !after.contains(s)) {
            self.forget_source(source);
        }
        Ok(())
    }

    fn fresh_widget(&mut self, widget: usize) {
        self.last[widget] = None;
        self.best[widget] = None;
        self.newest[widget] = None;
        self.blind[widget].clear();
    }

    fn come_due(&mut self) {
        let clock = expected(&self.clock).hour;
        let g = self.clock.generation;
        let now: Vec<(usize, Drawn)> = self.delivered.iter().filter(|(s, d)| d.generation == g && d.shows <= clock && !self.due.contains(&(*s, *d))).copied().collect();
        for (source, d) in now {
            self.due.insert((source, d));
            let blind: Vec<usize> = (0..WIDGETS).filter(|&w| self.present[w] && self.hidden[w] && self.source_of(w) == source).collect();
            for widget in blind {
                self.blind[widget].push(d);
            }
        }
    }

    fn hand_tag(&mut self, tag: u64) -> Result<(), String> {
        match self.pending.iter().position(|p| p.tag == tag) {
            Some(at) => self.hand(at, How::Now),
            None => Ok(()),
        }
    }

    fn hand(&mut self, at: usize, how: How) -> Result<(), String> {
        let Pending { tag, request, then, damaged } = self.pending.remove(at);
        let found = match how {
            How::Now => self.world.answer(self.world.now, &request),
            How::Then => self.world.answer_with(then, &damaged, &request),
            How::Fail => Found::Failed(FAILURE.into()),
            How::Damage(pick) => {
                let (first, last) = touched(request.window.as_ref(), request.hour);
                let hour = first + i32::try_from(pick % usize::try_from(last - first + 1).unwrap_or(1)).unwrap_or(0);
                if recorded(request.hour) && recorded(hour) && !self.world.damaged.contains(&unit_of(hour)) {
                    self.world.damaged.push(unit_of(hour));
                    *self.world.wounds.entry(unit_of(hour).first()).or_default() += 1;
                }
                self.world.answer(self.world.now, &request)
            }
        };
        let (asking, g, source) = (self.live.remove(&tag), self.clock.generation, request.source);
        let left = asking.as_ref().is_some_and(|(r, _)| r.generation != g);
        let live = asking.filter(|(r, _)| r.generation == g);
        let current_before = self.page.engine().is_live(source) && { let shown = self.page.engine().decide(source, self.clock.playing); matches!(shown.body, Body::Picture) && shown.generation == Some(g) };
        let taken = self.page.deliver(Delivery { request: request.clone(), found: found.clone() });
        match (taken, live) {
            (true, None) if !left => return Err(format!("a reply to {request:?} was taken although the asking it answers was released, retried, repaired or superseded in its own generation")),
            (true, None) => {
                let Found::Reading { shows, quality, content } = &found else {
                    return Err(format!("a reply to {request:?}, whose asking the scrub has left, was taken although it is no reading: {found:?}"));
                };
                if *quality != Quality::Exact || *shows != request.hour || content.missing().is_some() {
                    return Err(format!("a reply to {request:?}, whose asking the scrub has left, was taken although it is not an exact drawable reading"));
                }
                if self.taken.get(&source).is_some_and(|&newest| request.serial <= newest) {
                    return Err(format!("a reply to {request:?}, whose asking the scrub has left, was taken although a newer answer was already taken"));
                }
                if current_before {
                    return Err(format!("a reply to {request:?}, whose asking the scrub has left, was taken over the current reading"));
                }
                let shown = self.page.engine().decide(source, self.clock.playing);
                if matches!(shown.body, Body::Picture) || matches!(shown.body, Body::Held { since } if since != *shows) {
                    return Err(format!("a reply to {request:?}, whose asking the scrub has left, is shown as {:?} instead of held at its own hour {shows}", shown.body));
                }
                self.taken.insert(source, request.serial);
                self.delivered.push((source, Drawn { generation: request.generation, shows: *shows, grade: grade(*quality) }));
            }
            (true, Some((_, issued))) => {
                let newest = self.taken.entry(source).or_default();
                *newest = (*newest).max(request.serial);
                if let Found::Reading { shows, quality, content } = &found
                    && content.missing().is_none()
                {
                    self.delivered.push((source, Drawn { generation: request.generation, shows: *shows, grade: grade(*quality) }));
                }
                if let Found::Damaged { chunk, .. } = &found {
                    let instance = self.page.engine().instance(source).clone();
                    let known = self.reports.iter().any(|d| d.instance == instance && d.chunk == *chunk) || self.owed.contains(&(instance.clone(), *chunk));
                    if !known {
                        self.owed.push((instance, *chunk));
                    }
                } else {
                    self.told.insert((source, request.hour, request.generation), Told { found, issued, retried: false, kept: true });
                }
            }
            (false, _) => {}
        }
        self.come_due();
        Ok(())
    }

    fn retry(&mut self) -> Result<(), String> {
        let Some(widget) = self.shown_widgets().into_iter().rev().find(|&w| matches!(self.page.hosted(self.index(w)).body(), Body::Failed { .. })) else { return Ok(()) };
        let source = self.source_of(widget);
        let g = self.clock.generation;
        let failures = self.told.iter().any(|((s, _, generation), t)| *s == source && *generation == g && t.kept && !t.retried && matches!(t.found, Found::Failed(_)));
        let retried = self.page.retry(self.index(widget));
        if retried != failures {
            return Err(format!("a retry {} where the source has {} failure besides damage", if retried { "cleared something" } else { "did nothing" }, if failures { "a" } else { "no" }));
        }
        if !retried {
            return self.check();
        }
        for ((s, _, generation), t) in &mut self.told {
            if *s == source && *generation == g && matches!(t.found, Found::Failed(_)) {
                t.retried = true;
            }
        }
        self.live.retain(|_, (r, _)| r.source != source);
        self.check()
    }

    fn repair(&mut self, everything: bool) -> Result<(), String> {
        if everything {
            self.world.damaged.clear();
        }
        for damage in std::mem::take(&mut self.reports) {
            self.world.damaged.retain(|u| *u != damage.chunk);
            self.page.repaired(&damage);
            let sources: Vec<usize> = self.sources().into_iter().filter(|&s| *self.page.engine().instance(s) == damage.instance).collect();
            for source in sources {
                self.live.retain(|_, (r, _)| r.source != source);
                for ((s, hour, _), t) in &mut self.told {
                    if *s == source && within(damage.chunk, *hour) && matches!(t.found, Found::Damaged { .. }) {
                        t.retried = true;
                    }
                }
            }
        }
        self.check()
    }

    fn check(&mut self) -> Result<(), String> {
        let sources = self.sources();
        let decisions: Vec<_> = sources.iter().map(|&source| (source, self.page.engine().decide(source, self.clock.playing))).collect();
        let at = expected(&self.clock);
        let cx = Ctx::new(&self.kit.tokens, &self.kit.styles, &self.kit.text, 0);
        let fades = if self.fades { Fades { enter: self.kit.tokens.motion.enter.seconds(), exit: self.kit.tokens.motion.exit.seconds() } } else { Fades::NONE };
        let busy = std::mem::take(&mut self.busy);
        let refused: Vec<usize> = (0..WIDGETS).filter(|&w| busy[w] && self.present[w]).map(|w| self.index(w)).collect();
        self.page.update_admitting(&cx, &self.clock, DT, fades, |index| !refused.contains(&index), |_, _| {});
        for (source, decision) in &decisions {
            let read = self.at(*source, &at);
            if decision.at != read {
                return Err(format!("source {source}: the decision is for hour {} where the stride {}..={} is read at {read}", decision.at, at.slot, at.hour));
            }
            if matches!(decision.body, Body::Failed { .. }) && decision.generation != Some(at.generation) {
                return Err(format!("source {source}: a failure in generation {} names {:?}", at.generation, decision.generation));
            }
        }
        for widget in 0..WIDGETS {
            if !self.shown_widgets().contains(&widget) {
                self.last[widget] = None;
                self.late[widget] = 0;
            }
        }
        for widget in self.shown_widgets() {
            let shown = self.shown(widget);
            let tag = |e: String| format!("widget {widget}: {e}");
            if busy[widget] {
                self.late[widget] += 1;
                invariant_7_a_late_build_keeps_its_picture_then_shows_the_loading_dots(self.late[widget], self.last[widget].as_ref(), &shown).map_err(tag)?;
                self.last[widget] = Some(shown);
                continue;
            }
            self.late[widget] = 0;
            invariant_1_shown_says_what_it_is(self, widget, &shown, &at).map_err(tag)?;
            invariant_2_never_worse(self, widget, &shown, &at).map_err(tag)?;
            invariant_3_no_older_generation(self, widget, &shown, &at).map_err(tag)?;
            self.last[widget] = Some(shown);
        }
        Ok(())
    }

    fn cut_is_clean(&self, widget: usize, at: &Expected) -> Result<(), String> {
        let index = self.index(widget);
        if let Some(panel) = self.page.panel_of::<Bars>(index) {
            return self.clean(widget, panel, at, |s, n| self.bars(widget, s, n));
        }
        if let Some(panel) = self.page.panel_of::<TimeChart>(index) {
            return self.clean(widget, panel, at, |s, n| chart(&self.views[widget].1, s.slice().ok_or("a chart reads a window")?, &views::Beside::NONE, n));
        }
        self.clean(widget, self.page.panel_of::<TableFamily>(index).expect("a table widget"), at, |s, n| {
            let state = s.table().ok_or("a table reads a table")?;
            table(&self.views[widget].1, state, &dataset::rows::population(state), &views::Beside::NONE, n)
        })
    }

    fn clean<F: Family<Model: Clone>>(&self, widget: usize, panel: &Panel<F>, at: &Expected, project: impl Fn(&Content, i32) -> Result<widget_core::model::Valid<F::Model>, String>) -> Result<(), String> {
        let Some(model) = panel.model() else { return Ok(()) };
        let index = self.index(widget);
        let next = self.page.lookahead(index).and_then(|n| self.told(self.source_of(widget), n).and_then(|t| t.exact(n)).and_then(|s| project(s, n).ok()));
        let cx = Ctx::new(&self.kit.tokens, &self.kit.styles, &self.kit.text, 0);
        let mut fresh = Panel::<F>::new(panel.frame().clone(), panel.subject().clone(), panel.size());
        fresh.set_model(model.clone(), next);
        fresh.set_body(panel.body().clone());
        fresh.rebuild(&cx, Fades::NONE);
        let fraction = self.page.fraction(index);
        fresh.pose(&cx, &widget_core::Clock { dt: DT, fraction, interval: at.interval, playing: self.clock.playing, reduced: false, reset: true });
        let top = panel.body_rect().map_or(0.0, |r| r.y0);
        let body = |p: &Panel<F>| p.scene().draw_list().into_iter().filter(|(r, _)| r.a[1] >= top).map(|(r, s)| (Record { slot: 0, clip: 0, ..r }, s)).collect::<Vec<_>>();
        let (shown, clean) = (body(panel), body(&fresh));
        if shown != clean {
            return Err(format!("the first drawable reading of generation {} is not presented with a cut ({} body records against {} fresh)", at.generation, shown.len(), clean.len()));
        }
        Ok(())
    }
}

fn shown_on(page: &Page, index: usize) -> Shown {
    let hosted = page.hosted(index);
    let (hour, value) = if let Some(panel) = page.panel_of::<Bars>(index) {
        let model = panel.model();
        (model.map(|m| m.hour), model.and_then(|m| m.rows.column(widget_bars::col::VALUE).filter(|_| m.rows.len() > 0).and_then(|c| m.rows.cell(0, c).value()).and_then(Value::measured)))
    } else if let Some(panel) = page.panel_of::<TimeChart>(index) {
        let model = panel.model();
        (model.map(|m| m.hour()), model.and_then(|m| match m.answer(&RowKey::from("0"), m.hour()) {
            Some(widget_time_chart::Answer::At { value, .. }) => value.measured(),
            _ => None,
        }))
    } else {
        let model = page.panel_of::<TableFamily>(index).expect("a table widget").model();
        (model.map(|m| m.hour()), model.and_then(|m| m.column("value").filter(|_| !m.is_empty()).and_then(|c| m.rows().cell(0, c).value()).and_then(Value::measured)))
    };
    Shown { body: hosted.body().clone(), chip: hosted.frame().time, hour, drawn: value.and_then(Drawn::decode), lookahead: page.lookahead(index), fraction: page.fraction(index) }
}

fn stepped_is_projected(run: &Run, widget: usize) -> Result<(), String> {
    let index = run.index(widget);
    let (content, hour) = run.page.hosted(index).shows().ok_or("a stepped picture with nothing drawn")?;
    let slice = content.slice().ok_or("a stepped picture drawn from a table")?;
    let model = run.page.panel_of::<TimeChart>(index).and_then(Panel::model).ok_or("a stepped picture with no model")?;
    let fresh = chart(&run.views[widget].1, slice, &views::Beside::NONE, hour)?;
    if **model != *fresh {
        return Err(format!("the chart stepped to hour {hour} is not its window projected at that hour ({} stepped, {} projected)", run.page.hosted(index).work().stepped, run.page.hosted(index).work().projected));
    }
    Ok(())
}

fn invariant_1_shown_says_what_it_is(run: &Run, widget: usize, s: &Shown, at: &Expected) -> Result<(), String> {
    let source = run.source_of(widget);
    let (clock, hour, g) = (at.hour, run.at(source, at), at.generation);
    let told = run.told(source, hour);
    let playing = run.clock.playing;
    if !matches!(s.body, Body::Picture) && (s.lookahead.is_some() || s.fraction != 0.0) {
        return Err(format!("{:?} carries a lookahead {:?} posed at {}", s.body, s.lookahead, s.fraction));
    }
    let undrawn = s.hour.is_none() && s.drawn.is_none();
    match &s.body {
        Body::Picture => {
            if !told.is_some_and(|t| t.drawable_exact(widget, hour)) {
                return Err(format!("a picture at hour {hour} with no drawable exact reading delivered for it: {told:?}"));
            }
            if s.chip != Some(TimeChip::Live { playing }) || s.hour != Some(hour) || s.drawn != Some(Drawn { generation: g, shows: hour, grade: 2 }) {
                return Err(format!("a picture at hour {hour} labelled {:?} draws {:?} at hour {:?}", s.chip, s.drawn, s.hour));
            }
            let ready = at.next.filter(|&n| widget != STREAM_WIDGET && run.told(source, n).is_some_and(|t| t.drawable_exact(widget, n)));
            if widget == STREAM_WIDGET {
                stepped_is_projected(run, widget)?;
            }
            match (s.lookahead, ready) {
                (Some(n), Some(r)) if n == r && (s.fraction - at.fraction).abs() < 1e-6 => {}
                (None, None) if s.fraction == 0.0 => {}
                (shown, ready) => return Err(format!("the page's lookahead is {shown:?} posed at {} where {ready:?} is ready at fraction {}", s.fraction, at.fraction)),
            }
        }
        Body::Held { since } => {
            let d = s.drawn.ok_or("held with nothing drawn")?;
            if s.chip != Some(TimeChip::Held { hour: *since }) || s.hour != Some(*since) || d.shows != *since {
                return Err(format!("held from {since} labelled {:?} draws {d:?} at hour {:?}", s.chip, s.hour));
            }
            if d.generation > g || !run.delivered.contains(&(source, d)) || !drawable(widget, *since) {
                return Err(format!("held from {since} draws {d:?}, which was never delivered drawable to this widget"));
            }
            if d.generation == g && *since > clock {
                return Err(format!("held from {since}, after the clock hour {clock}"));
            }
        }
        Body::NotRecorded { reason, .. } => {
            let state = told.and_then(|t| t.exact(hour)).ok_or_else(|| format!("not recorded at {hour} from {told:?}"))?;
            let expected = if state.missing().is_some() { Some(format!("hour {hour} is not recorded")) } else { run.refusal(widget, state, hour) };
            if !recorded(hour) || expected.is_none() || *reason != expected {
                return Err(format!("not recorded at {hour} says {reason:?} where {expected:?}"));
            }
            if s.chip != Some(TimeChip::Live { playing }) || !undrawn {
                return Err(format!("not recorded at {hour} labelled {:?} draws {:?}", s.chip, s.drawn));
            }
        }
        Body::OutsideRecording { .. } => {
            if !told.is_some_and(|t| matches!(t.found, Found::Outside)) || recorded(hour) || s.chip != Some(TimeChip::Reading { hour, spinner: false }) || !undrawn {
                return Err(format!("outside the recording at {hour} labelled {:?} from {told:?}", s.chip));
            }
        }
        Body::Failed { failure, retry } => {
            let instance = run.page.engine().instance(source).clone();
            let why = match (run.known_damaged(source, hour), told.map(|t| &t.found)) {
                (Some(chunk), _) | (None, Some(&Found::Damaged { chunk, .. })) => Some(dataset::Failure::Damaged { instance, chunk }.to_string()),
                (None, Some(Found::Failed(why))) => Some(why.clone()),
                _ => None,
            };
            if why.is_none() || failure.reason != why || Some(&failure.detail) != why.as_ref() || *retry != Retry::Local || s.chip != Some(TimeChip::Reading { hour, spinner: false }) || !undrawn {
                return Err(format!("failed at {hour} ({failure:?}, {retry:?}, {:?}) from {told:?}", s.chip));
            }
        }
        Body::Waiting => {
            let undrawable = run.delivered(source).any(|d| d.generation <= g && !drawable(widget, d.shows));
            if !(told.is_some() || undrawable) || s.chip != Some(TimeChip::Reading { hour, spinner: true }) || !undrawn {
                return Err(format!("waiting labelled {:?} at {hour} from {told:?}", s.chip));
            }
        }
        Body::Loading { .. } => {
            if told.is_some() || s.chip != Some(TimeChip::Reading { hour, spinner: true }) || !undrawn {
                return Err(format!("loading labelled {:?} at {hour} from {told:?}", s.chip));
            }
        }
        other => return Err(format!("unexpected body {other:?}")),
    }
    Ok(())
}

fn invariant_7_a_late_build_keeps_its_picture_then_shows_the_loading_dots(late: u64, last: Option<&Shown>, s: &Shown) -> Result<(), String> {
    let dots = matches!(s.body, Body::Loading { .. });
    match last {
        Some(last) if s == last => Ok(()),
        _ if dots && late > crate::page::HOLD_FRAMES => Ok(()),
        None if !dots => Ok(()),
        Some(last) => Err(format!("a widget whose build missed {late} frames changed what it shows from {last:?} to {s:?}")),
        None => Err(format!("a widget whose build missed {late} frames shows the loading dots before {} frames", crate::page::HOLD_FRAMES)),
    }
}

fn invariant_2_never_worse(run: &mut Run, widget: usize, s: &Shown, at: &Expected) -> Result<(), String> {
    let source = run.source_of(widget);
    let (clock, hour, g) = (at.hour, run.at(source, at), at.generation);
    let damaged = run.known_damaged(source, hour).is_some();
    if damaged || run.told(source, hour).is_some() {
        let t = run.told(source, hour);
        let outranked = run.delivered(source).any(|d| d.generation == g && d.shows <= clock && d.rank() > (hour, 2));
        let refused = t.and_then(|t| t.exact(hour)).is_some_and(|state| state.missing().is_some());
        let instead = match t.map(|t| &t.found) {
            _ if damaged => Some(matches!(s.body, Body::Failed { .. })),
            Some(Found::Outside) => Some(matches!(s.body, Body::OutsideRecording { .. })),
            Some(Found::Failed(_) | Found::Damaged { .. }) => Some(matches!(s.body, Body::Failed { .. })),
            _ if refused || t.is_some_and(|t| t.exact(hour).is_some()) && !outranked && !drawable(widget, hour) => Some(matches!(s.body, Body::NotRecorded { .. })),
            _ if t.is_some_and(|t| t.drawable_exact(widget, hour)) && !outranked && !matches!(s.body, Body::Picture) => return Err(format!("the exact reading for {hour} is presented as {:?}", s.body)),
            _ => None,
        };
        match instead {
            Some(true) => {
                run.best[widget].take_if(|(generation, _)| *generation < g);
                return Ok(());
            }
            Some(false) => return Err(format!("the answer {:?} (damaged: {damaged}) for the clock hour {hour} is not presented; presented {:?}", t.map(|t| &t.found), s.body)),
            None => {}
        }
    }
    let drawn = s.drawn.map(|d| (d.generation, d.rank()));
    if let Some(best) = run.best[widget]
        && drawn.is_none_or(|d| d < best)
    {
        return Err(format!("the picture got worse: generation and rank {best:?} then {:?} drawing {:?}", s.body, s.drawn));
    }
    let presented = drawn.filter(|(generation, _)| *generation == g).map(|(_, rank)| rank);
    let due = run.delivered(source).filter(|d| !run.blind[widget].contains(d)).filter(|d| d.generation == g && d.shows <= clock && drawable(widget, d.shows)).map(|d| d.rank()).max();
    if let Some(due) = due
        && presented.is_none_or(|p| p < due)
    {
        return Err(format!("a completed reading {due:?} this widget can draw at or before hour {clock} is not shown; presented {:?} drawing {:?}", s.body, s.drawn));
    }
    if drawn.is_some() {
        run.best[widget] = drawn;
    }
    Ok(())
}

fn invariant_3_no_older_generation(run: &mut Run, widget: usize, s: &Shown, at: &Expected) -> Result<(), String> {
    let shown = match s.body {
        Body::Picture | Body::Held { .. } => s.drawn.map(|d| d.generation),
        Body::NotRecorded { .. } | Body::OutsideRecording { .. } | Body::Failed { .. } => Some(at.generation),
        _ => None,
    };
    let Some(shown) = shown else { return Ok(()) };
    if let Some(newest) = run.newest[widget] {
        if shown < newest {
            return Err(format!("generation {shown} shown after generation {newest}"));
        }
        if shown > newest {
            run.cut_is_clean(widget, at)?;
        }
    }
    run.newest[widget] = Some(shown);
    Ok(())
}

fn invariant_4_asked_again_only_once_coverage_moves_or_the_user_retries(run: &mut Run, requests: &[Request]) -> Result<(), String> {
    for r in requests {
        let key = (r.source, r.hour, r.generation);
        if r.generation != run.clock.generation {
            return Err(format!("{key:?} asked in generation {}", run.clock.generation));
        }
        if let Some(chunk) = run.known_damaged(r.source, r.hour) {
            return Err(format!("{key:?} asked inside {chunk:?}, which is damaged and not repaired"));
        }
        if let Some(t) = run.told.get(&key)
            && run.revision(r.source) <= t.issued
            && !t.retried
        {
            return Err(format!("{key:?} asked again after {:?} (issued at coverage {}, now {}, retried {})", t.found, t.issued, run.revision(r.source), t.retried));
        }
        run.live.retain(|_, (old, _)| (old.source, old.hour, old.generation) != key);
    }
    Ok(())
}

fn invariant_5_at_rest_equals_fresh(run: &mut Run, seed: u64) -> Result<(), String> {
    if !run.present[TABLE_WIDGET] && seed % 2 == 0 {
        run.present[TABLE_WIDGET] = true;
        run.fresh_widget(TABLE_WIDGET);
        run.arrange()?;
    }
    run.world.now = Frontiers { fine: LAST, coarse: LAST };
    run.report();
    run.frame()?;
    let mut seed = seed | 1;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut order = std::mem::take(&mut run.pending);
    let copies: Vec<(usize, Pending)> = order.iter().enumerate().filter(|_| next() % 3 == 0).map(|(i, p)| (i, p.clone())).collect();
    for (i, p) in copies.into_iter().rev() {
        order.insert(i, p);
    }
    let half = order.len() / 2;
    for round in 0..2 {
        while order.len() > if round == 0 { half } else { 0 } {
            let at = usize::try_from(next() % order.len() as u64).unwrap();
            run.pending.push(order.remove(at));
            let last = run.pending.len() - 1;
            run.hand(last, if next() % 2 == 0 { How::Then } else { How::Now })?;
        }
        run.frame()?;
        run.repair(true)?;
    }
    run.clock = Clock { playing: false, speed: 0.0, ..run.clock };
    let mut quiet = false;
    for _ in 0..QUIET {
        let requests = run.asked()?;
        let failing = run.shown_widgets().into_iter().any(|w| matches!(run.page.hosted(run.index(w)).body(), Body::Failed { .. }));
        if requests.is_empty() && run.pending.is_empty() && run.owed.is_empty() && !failing {
            run.check()?;
            quiet = true;
            break;
        }
        run.ask(requests);
        while !run.pending.is_empty() {
            run.hand(0, How::Now)?;
        }
        run.check()?;
        run.repair(true)?;
        run.retry()?;
    }
    if !quiet {
        return Err(format!("paused with everything answered and repaired, the engine still asks after {QUIET} frames"));
    }
    let mut fresh = Page::new(placements(&run.views, &run.present), Span::new(FIRST, LAST).unwrap()).map_err(|e| e.to_string())?;
    fresh.set_late(run.floor);
    fresh.progress(&mut run.world);
    let cx = Ctx::new(&run.kit.tokens, &run.kit.styles, &run.kit.text, 0);
    for _ in 0..QUIET {
        let frame = fresh.frame(&run.clock);
        if frame.requests.is_empty() {
            break;
        }
        for request in frame.requests {
            let delivery = run.world.read(fresh.engine().instance(request.source), &request);
            fresh.deliver(delivery);
        }
        fresh.update(&cx, &run.clock, DT, Fades::NONE, |_, _| {});
    }
    fresh.update(&cx, &run.clock, DT, Fades::NONE, |_, _| {});
    for widget in run.shown_widgets() {
        let index = run.index(widget);
        let (rested, clean) = (shown_on(&run.page, index), shown_on(&fresh, index));
        if rested != clean {
            return Err(format!("widget {widget} at rest presents {rested:?} where a fresh page presents {clean:?}"));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pacing {
    Sixty,
    Thirty,
    Uneven,
}

fn invariant_6_ahead_of_the_clock(run: &mut Run, case: &Case) -> Result<(), String> {
    if !run.present[TABLE_WIDGET] {
        run.present[TABLE_WIDGET] = true;
        run.fresh_widget(TABLE_WIDGET);
        run.arrange()?;
    }
    for widget in 0..WIDGETS {
        run.show(widget, true)?;
    }
    run.frame()?;
    run.repair(true)?;
    run.world.now = Frontiers { fine: LAST, coarse: LAST };
    run.report();
    let speed = SPEEDS[case.pace];
    let (frame_rate, steps): (f64, &[f64]) = match case.pacing {
        Pacing::Sixty => (60.0, &[1.0 / 60.0]),
        Pacing::Thirty => (30.0, &[1.0 / 30.0]),
        Pacing::Uneven => (60.0, &[1.0 / 60.0, 1.0 / 30.0]),
    };
    run.clock = Clock { position: f64::from(case.from) + 0.25, speed, frame_rate, playing: true, generation: run.clock.generation + 1 };
    let warm = 3 * case.late + 4;
    let mut due: Vec<(u64, u64)> = Vec::new();
    let mut seed = case.seed | 1;
    let mut judged = 0;
    for frame in 0..=warm + JUDGED {
        if frame > 0 {
            run.clock.position += speed * steps[usize::try_from(frame).unwrap() % steps.len()];
        }
        let at = expected(&run.clock);
        if at.hour >= LAST {
            return Err(format!("the steady phase reached the end of the recording at frame {frame}; it needs {} frames", warm + JUDGED + 1));
        }
        let (now, later): (Vec<_>, Vec<_>) = due.into_iter().partition(|(at, _)| *at <= frame);
        due = later;
        for (_, tag) in now {
            run.hand_tag(tag)?;
        }
        let requests = run.asked()?;
        for tag in run.ask(requests) {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let delay = if frame <= case.late { case.late } else { case.floor + seed % (case.late - case.floor + 1) };
            if delay == 0 {
                run.hand_tag(tag)?;
            } else {
                due.push((frame + delay, tag));
            }
        }
        run.check()?;
        if frame > warm {
            judged += 1;
            for widget in run.shown_widgets() {
                let body = run.page.hosted(run.index(widget)).body();
                if !matches!(body, Body::Picture | Body::NotRecorded { .. }) {
                    return Err(format!("widget {widget}: playing at {speed} h/s ({:?}) with answers {}..={} frames late, frame {frame}, after every lateness and step could have been learnt (frame {warm}), presents {body:?} at hour {}", case.pacing, case.floor, case.late, at.hour));
                }
            }
        }
    }
    if judged < JUDGED {
        return Err(format!("only {judged} frames of the steady phase were judged"));
    }
    Ok(())
}

#[derive(Clone, Debug)]
struct Case {
    start: i32,
    fine: i32,
    coarse: i32,
    then: bool,
    fail: bool,
    fades: bool,
    floor: u64,
    late: u64,
    pace: usize,
    pacing: Pacing,
    from: i32,
    seed: u64,
}

fn play(case: &Case, ops: &[Op]) -> Result<(), String> {
    let mut run = Run::new(case);
    run.frame()?;
    for op in ops {
        match *op {
            Op::Play { advance, speed, playing } => {
                let speed = SPEEDS[speed];
                run.clock = Clock { position: run.clock.position + advance, speed, playing: playing && speed > 0.0, ..run.clock };
                run.frame()?;
            }
            Op::Rate { thirty } => {
                run.clock.frame_rate = if thirty { 30.0 } else { 60.0 };
                run.frame()?;
            }
            Op::Seek { to, playing } => {
                run.clock = Clock { position: f64::from(to) + 0.25, generation: run.clock.generation + 1, playing: playing && run.clock.speed > 0.0, ..run.clock };
                run.frame()?;
            }
            Op::Bake { fine, coarse, report } => {
                run.world.now.fine += fine;
                run.world.now.coarse = (run.world.now.coarse + coarse).max(run.world.now.fine);
                if report {
                    run.report();
                }
            }
            Op::Report => {
                run.report();
                run.frame()?;
            }
            Op::Deliver { pick } | Op::Fail { pick } | Op::Damage { pick } if !run.pending.is_empty() => {
                let at = pick % run.pending.len();
                let how = match op {
                    Op::Fail { .. } => How::Fail,
                    Op::Damage { pick } => How::Damage(pick / 7),
                    _ if case.then => How::Then,
                    _ => How::Now,
                };
                run.deliver(at, how)?;
            }
            Op::Deliver { .. } | Op::Fail { .. } | Op::Damage { .. } => {}
            Op::DeliverAll => {
                while !run.pending.is_empty() {
                    let last = run.pending.len() - 1;
                    run.hand(last, How::Now)?;
                }
                run.check()?;
            }
            Op::Retry => run.retry()?,
            Op::Repair => run.repair(false)?,
            Op::Place { pick } => {
                let widget = pick % WIDGETS;
                if run.present[widget] {
                    let index = run.index(widget);
                    let other = if widget == STREAM_WIDGET { Rect::new(12.0, 40.0, 512.0, 300.0) } else { Rect::new(12.0, 40.0, 732.0, 300.0) };
                    let rect = if run.page.rect(index) == RECT { other } else { RECT };
                    run.page.place(index, rect);
                    run.check()?;
                }
            }
            Op::Hide { pick } => run.show(pick % WIDGETS, false)?,
            Op::Show { pick } => run.show(pick % WIDGETS, true)?,
            Op::Remove if run.present[TABLE_WIDGET] => {
                run.present[TABLE_WIDGET] = false;
                run.arrange()?;
                run.check()?;
            }
            Op::Restore if !run.present[TABLE_WIDGET] => {
                run.present[TABLE_WIDGET] = true;
                run.fresh_widget(TABLE_WIDGET);
                run.hidden[TABLE_WIDGET] = false;
                run.arrange()?;
                run.check()?;
            }
            Op::Remove | Op::Restore => {}
            Op::Rearrange { pick } if !run.pending.is_empty() && run.present[TABLE_WIDGET] => {
                let at = pick % run.pending.len();
                run.hand(at, How::Now)?;
                run.present[TABLE_WIDGET] = false;
                run.arrange()?;
                run.present[TABLE_WIDGET] = true;
                run.fresh_widget(TABLE_WIDGET);
                run.hidden[TABLE_WIDGET] = false;
                run.arrange()?;
                run.check()?;
            }
            Op::Rearrange { .. } => {}
            Op::Busy { pick } => {
                run.busy[pick % WIDGETS] = true;
                run.frame()?;
            }
            Op::Reopt => {
                let top = if run.views[0].1.count("top") == Some(5) { 10 } else { 5 };
                run.views[0].1 = run.views[0].0.options([("top".to_owned(), OptionValue::Count(Some(top)))]).unwrap();
                run.fresh_widget(0);
                run.arrange()?;
                run.check()?;
            }
        }
    }
    if case.fail {
        invariant_6_ahead_of_the_clock(&mut run, case)?;
    }
    invariant_5_at_rest_equals_fresh(&mut run, case.seed)?;
    if !case.fail {
        invariant_6_ahead_of_the_clock(&mut run, case)?;
    }
    Ok(())
}

fn case() -> impl Strategy<Value = Case> {
    let fine = prop_oneof![1 => Just(FIRST - 1), 1 => Just(FIRST), 6 => FIRST - 50..LAST];
    let coarse = prop_oneof![1 => Just(FIRST), 7 => FIRST - 50..LAST + 1];
    let position = (FIRST - 30..LAST + 30, fine, coarse, any::<bool>(), any::<bool>(), any::<bool>());
    let pacing = prop_oneof![Just(Pacing::Sixty), Just(Pacing::Thirty), Just(Pacing::Uneven)];
    let late = ((0..=LATE, 0..=LATE), 1..SPEEDS.len(), pacing, FIRST..FIRST + 60, any::<u64>());
    (position, late).prop_map(|((start, fine, coarse, then, fail, fades), ((a, b), pace, pacing, from, seed))| Case { start, fine, coarse, then, fail, fades, floor: a.min(b).min(2), late: a.max(b), pace, pacing, from, seed })
}

fn quiet(start: i32, fine: i32, coarse: i32) -> Case {
    Case { start, fine, coarse, then: false, fail: false, fades: true, floor: 0, late: 0, pace: 1, pacing: Pacing::Sixty, from: FIRST, seed: 1 }
}
#[test]
fn every_frame_at_top_speed_shows_the_slots_picture_when_answers_come_a_frame_late() {
    for pacing in [Pacing::Sixty, Pacing::Thirty, Pacing::Uneven] {
        for (late, pace) in [(1, SPEEDS.len() - 1), (1, SPEEDS.len() - 2), (2, 3), (3, 2), (1, 1)] {
            let case = Case { floor: late, late, pace, pacing, from: FIRST + 23, ..quiet(1_010, LAST, LAST) };
            assert_eq!(play(&case, &[]), Ok(()), "{late} frames late at {} h/s ({pacing:?})", SPEEDS[pace]);
        }
    }
}

#[test]
fn a_reading_ahead_is_due_by_the_hour_it_shows() {
    assert_eq!(play(&quiet(1_010, 1_005, 1_006), &[Op::Play { advance: 0.0, speed: 1, playing: true }, Op::Deliver { pick: 1 }]), Ok(()));
}

#[test]
fn a_failed_read_belongs_to_its_generation_and_is_asked_again_by_its_retry() {
    let case = quiet(1_010, LAST, LAST);
    let failed = [Op::Report, Op::Deliver { pick: 0 }, Op::Seek { to: 1_100, playing: false }, Op::Fail { pick: 0 }, Op::Report, Op::Report];
    assert_eq!(play(&case, &failed), Ok(()), "stopped on the failure");
    let advanced = [&failed[..4], &[Op::Play { advance: 1.0, speed: 0, playing: false }]].concat();
    assert_eq!(play(&case, &advanced), Ok(()), "advanced past the failure");
}

#[test]
fn a_widget_without_a_next_model_is_posed_at_its_own_hour() {
    assert_eq!(play(&quiet(1_003, 1_010, 1_010), &[Op::Play { advance: 0.5, speed: 1, playing: true }, Op::DeliverAll]), Ok(()));
}

#[test]
fn a_tentative_reading_one_widget_cannot_draw_does_not_hide_a_lower_one_it_can() {
    let ops = [Op::Deliver { pick: 0 }, Op::Seek { to: 1_003, playing: false }, Op::Play { advance: 2.0, speed: 1, playing: true }, Op::Deliver { pick: 2 }, Op::Deliver { pick: 0 }];
    assert_eq!(play(&quiet(1_001, 1_004, 1_004), &ops), Ok(()), "one at a time");
    assert_eq!(play(&quiet(1_001, 1_004, 1_004), &[&ops[..3], &[Op::DeliverAll]].concat()), Ok(()), "in one frame");
    assert_eq!(play(&quiet(1_001, 1_004, 1_004), &[&[Op::Fail { pick: 0 }], &ops[..]].concat()), Ok(()), "after a failure, with nothing held");
}

#[test]
fn a_cut_settles_what_an_earlier_transition_left_moving() {
    let ops = [
        Op::Fail { pick: 0 },
        Op::Play { advance: 26.75, speed: 0, playing: false },
        Op::Play { advance: 0.0, speed: 1, playing: true },
        Op::Fail { pick: 1 },
        Op::Report,
        Op::Play { advance: 0.0, speed: 3, playing: false },
        Op::DeliverAll,
        Op::Seek { to: 1_000, playing: false },
        Op::Deliver { pick: 0 },
    ];
    assert_eq!(play(&quiet(1_092, 1_130, 950), &ops), Ok(()));
}

#[test]
fn an_ask_the_bound_forgot_is_not_the_hour_a_stride_is_read_at() {
    let ops = [
        Op::Seek { to: 960, playing: false },
        Op::Seek { to: 1_076, playing: false },
        Op::Report,
        Op::Play { advance: 14.681_659_561_220_894, speed: 0, playing: false },
        Op::Play { advance: 25.542_252_258_580_12, speed: 3, playing: true },
        Op::Play { advance: 11.308_041_273_333_775, speed: 3, playing: true },
        Op::Play { advance: 4.509_423_985_616_923, speed: 3, playing: true },
        Op::Play { advance: 22.322_193_960_344_38, speed: 4, playing: true },
    ];
    assert_eq!(play(&Case { fades: false, ..quiet(970, 950, 950) }, &ops), Ok(()));
}

#[test]
fn a_kept_reading_survives_a_failure_and_its_retry() {
    let ops = [
        Op::Deliver { pick: 0 },
        Op::Play { advance: 5.0, speed: 0, playing: false },
        Op::Deliver { pick: 0 },
        Op::Bake { fine: 0, coarse: 24, report: true },
        Op::Report,
        Op::Fail { pick: 0 },
        Op::Retry,
    ];
    assert_eq!(play(&quiet(1_001, 1_004, 1_004), &ops), Ok(()));
}

#[test]
fn damage_found_again_after_a_repair_is_reported_once_per_finding() {
    let case = Case { start: 1_000, fine: 950, coarse: 950, then: false, fail: false, fades: false, floor: 0, late: 0, pace: 1, pacing: Pacing::Sixty, from: 1_000, seed: 0 };
    let ops = [
        Op::Damage { pick: 0 },
        Op::Retry,
        Op::Play { advance: 0.0, speed: 0, playing: false },
        Op::Place { pick: 0 },
        Op::Place { pick: 0 },
        Op::Play { advance: 7.012_316_793_043_909, speed: 1, playing: true },
        Op::Deliver { pick: 230_281_341_688_857_880 },
        Op::Deliver { pick: 85_098_944_712_980 },
        Op::Repair,
        Op::Damage { pick: 0 },
    ];
    assert_eq!(play(&case, &ops), Ok(()));
}

fn cases() -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(256)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(cases()))]

    #[test]
    fn the_reading_state_keeps_its_five_invariants_over_any_sequence(case in case(), ops in proptest::collection::vec(op(), 0..80)) {
        let outcome = play(&case, &ops);
        prop_assert!(outcome.is_ok(), "{}", outcome.unwrap_err());
    }
}

#[test]
fn a_damaged_unit_is_a_named_failure_reported_to_the_host_once_and_its_retry_draws_the_picture() {
    let kit = Kit::new();
    let cx = Ctx::new(&kit.tokens, &kit.styles, &kit.text, 0);
    let race = ::catalogue::view("factories", "race").unwrap();
    let mut page = Page::new(vec![Placement { key: 0, view: race, options: race.options(Vec::new()).unwrap(), rect: RECT }], Span::new(FIRST, LAST).unwrap()).unwrap();
    let mut world = World::new(Frontiers { fine: LAST, coarse: LAST });
    let chunk = Span::new(FIRST, FIRST + 167).unwrap();
    let instance = page.engine().instance(0).clone();
    let named = dataset::Failure::Damaged { instance: instance.clone(), chunk }.to_string();
    let mut clock = Clock { position: 1_010.5, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    let mut reports = Vec::new();
    for at in [1_010.5, 1_011.5, 1_012.5] {
        clock.position = at;
        let frame = page.frame(&clock);
        reports.extend(frame.damaged);
        for request in frame.requests {
            page.deliver(Delivery { request, found: Found::Damaged { chunk, why: FAILURE.to_owned(), bake: 0 } });
        }
        page.update(&cx, &clock, DT, Fades::NONE, |_, _| {});
        let Body::Failed { failure, retry } = page.hosted(0).body() else { panic!("at {at} the widget shows {:?}", page.hosted(0).body()) };
        assert_eq!((failure.reason.as_deref(), &failure.detail, *retry), (Some(named.as_str()), &named, Retry::Local), "the body names the damaged unit");
    }
    reports.extend(page.frame(&clock).damaged);
    assert_eq!(reports, [Damage { instance: instance.clone(), chunk }], "three damaged hours of one unit are one report");
    assert!(page.frame(&clock).requests.is_empty(), "nothing asks again on its own");
    assert!(!page.retry(0), "the user's retry does nothing to a damaged unit");
    page.repaired(&reports[0]);
    clock.position = f64::from(chunk.last()) + 0.5;
    let frame = page.frame(&clock);
    assert!(frame.damaged.is_empty());
    for request in frame.requests {
        let found = world.read(&instance, &request).found;
        page.deliver(Delivery { request, found });
    }
    page.update(&cx, &clock, DT, Fades::NONE, |_, _| {});
    assert_eq!(page.hosted(0).body(), &Body::Picture);
    clock.generation += 1;
    let frame = page.frame(&clock);
    for request in frame.requests {
        page.deliver(Delivery { request, found: Found::Damaged { chunk, why: FAILURE.to_owned(), bake: 0 } });
    }
    assert_eq!(page.frame(&clock).damaged.len(), 1, "damaged again after its repair, the unit is reported again");
}
