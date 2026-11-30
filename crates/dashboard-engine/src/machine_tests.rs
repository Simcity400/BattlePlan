use std::collections::HashMap;
use std::sync::Arc;

use dataset::{Instance, State};
use proptest::prelude::*;
use scene_marks::{Fades, Rect};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use timeline::{Quality, Span};
use widget_core::body::Retry;
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::testing::MonoMeasure;
use widget_core::{Body, Ctx, Fixed, Reason, TextValue, TimeChip, Value};

use crate::cadence::Clock;
use crate::core::{Decision, Delivery, Found, Progress, Request};
use crate::page::{Page, Placement};
use crate::store::Read;

const FIRST: i32 = 1_000;
const LAST: i32 = 1_191;
const SPEEDS: [f64; 7] = [0.0, 15.0, 30.0, 60.0, 240.0, 720.0, 1_440.0];
const FAILURE: &str = "the store could not read this hour";

fn refused(hour: i32) -> bool {
    hour.rem_euclid(37) == 0
}

fn recorded(hour: i32) -> bool {
    (FIRST..=LAST).contains(&hour)
}

#[derive(Clone, Copy, Debug)]
struct Frontiers {
    fine: i32,
    coarse: i32,
}

impl Frontiers {
    fn progress(self) -> Progress {
        let count = |through: i32| u64::try_from(through.min(LAST) - FIRST + 1).unwrap_or(0);
        Progress { hours_baked: count(self.fine), hours: count(LAST), days_baked: count(self.coarse) / 24, days: count(LAST) / 24 }
    }
}

struct World {
    now: Frontiers,
    states: HashMap<i32, Arc<State>>,
}

impl World {
    fn state(&mut self, hour: i32) -> Arc<State> {
        Arc::clone(self.states.entry(hour).or_insert_with(|| {
            if refused(hour) {
                return Arc::new(State { table: Table::default(), missing: Some(format!("hour {hour} is not recorded").into()) });
            }
            let mut table = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("battalions", "Battalions")]);
            let name = TextValue::from_option(Some("AAA"), Reason::new("no name").unwrap());
            table.push(RowKey::from("AAA"), vec![Cell::Text(name), Cell::Paint(Paint::Series(0)), Cell::Empty, Cell::Value(Value::known(Fixed::from(i64::from(hour))))]).unwrap();
            Arc::new(State::new(table))
        }))
    }

    fn answer(&mut self, at: Frontiers, hour: i32) -> Found {
        if !recorded(hour) {
            return Found::Outside;
        }
        if hour <= at.fine {
            return Found::Reading { shows: hour, quality: Quality::Exact, state: self.state(hour) };
        }
        if hour <= at.coarse {
            let shows = (hour - hour.rem_euclid(24)).max(at.fine).max(FIRST);
            return Found::Reading { shows, quality: Quality::Coarse, state: self.state(shows) };
        }
        if at.fine >= FIRST {
            return Found::Reading { shows: at.fine, quality: Quality::Beyond, state: self.state(at.fine) };
        }
        Found::Nothing
    }
}

impl Read for World {
    fn read(&mut self, _: &Instance, request: &Request) -> Delivery {
        let found = self.answer(self.now, request.hour);
        Delivery { request: *request, found }
    }

    fn progress(&mut self, _: &Instance) -> Progress {
        self.now.progress()
    }
}

fn battalions(state: &State) -> Option<Fixed> {
    let column = state.table.column("battalions")?;
    state.table.cell(0, column).value().and_then(Value::measured)
}

fn hour_value(hour: i32) -> Option<Fixed> {
    Some(Fixed::from(i64::from(hour)))
}

#[derive(Clone, Copy, Debug)]
enum How {
    Now,
    Then,
    Fail,
}

#[derive(Clone, Debug)]
enum Op {
    Play { advance: f64, speed: usize, playing: bool },
    Seek { to: i32, playing: bool },
    Bake { fine: i32, coarse: i32, report: bool },
    Report,
    Deliver { pick: usize },
    Fail { pick: usize },
    DeliverAll,
    Retry,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (0.0f64..30.0, 0..SPEEDS.len(), any::<bool>()).prop_map(|(advance, speed, playing)| Op::Play { advance, speed, playing }),
        1 => (FIRST - 40..LAST + 40, any::<bool>()).prop_map(|(to, playing)| Op::Seek { to, playing }),
        1 => (0..60i32, 0..90i32, any::<bool>()).prop_map(|(fine, coarse, report)| Op::Bake { fine, coarse, report }),
        1 => Just(Op::Report),
        4 => any::<usize>().prop_map(|pick| Op::Deliver { pick }),
        1 => any::<usize>().prop_map(|pick| Op::Fail { pick }),
        1 => Just(Op::DeliverAll),
        1 => Just(Op::Retry),
    ]
}

#[derive(Clone, Debug)]
struct Told {
    found: Found,
    issued: u64,
    retried: bool,
}

impl Told {
    fn exact(&self, hour: i32) -> Option<&Arc<State>> {
        match &self.found {
            Found::Reading { shows, quality: Quality::Exact, state } if *shows == hour => Some(state),
            _ => None,
        }
    }

    fn is_final(&self, hour: i32) -> bool {
        self.exact(hour).is_some() || matches!(self.found, Found::Outside)
    }

    fn drawable_exact(&self, hour: i32) -> bool {
        self.exact(hour).is_some_and(|s| s.missing.is_none())
    }
}

#[derive(Clone, Copy, Debug)]
struct Delivered {
    generation: u64,
    hour: i32,
    shows: i32,
    exact: bool,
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
    generation: u64,
    next: Option<i32>,
    fraction: f32,
}

fn expected(clock: &Clock) -> Expected {
    let hour = clock.position.floor() as i32;
    let generation = clock.generation;
    if clock.playing && hour >= LAST {
        return Expected { hour: LAST, generation, next: None, fraction: 0.0 };
    }
    if clock.playing && clock.speed < clock.frame_rate {
        return Expected { hour, generation, next: Some(hour + 1), fraction: (clock.position - f64::from(hour)) as f32 };
    }
    Expected { hour, generation, next: None, fraction: 0.0 }
}

struct Run {
    page: Page,
    kit: Kit,
    world: World,
    clock: Clock,
    pending: Vec<(Request, Frontiers)>,
    coverage: Progress,
    revision: u64,
    outstanding: HashMap<(i32, u64), u64>,
    told: HashMap<(i32, u64), Told>,
    delivered: Vec<Delivered>,
    best: Option<(u64, i32)>,
    newest: u64,
}

impl Run {
    fn new(start: i32, fine: i32, coarse: i32) -> Self {
        let race = views::find("army-size", "race").unwrap();
        let placement = Placement { view: race, options: race.options(Vec::new()).unwrap(), rect: Rect::new(0.0, 0.0, 480.0, 300.0) };
        let page = Page::new(vec![placement], Span::new(FIRST, LAST).unwrap()).unwrap();
        let clock = Clock { position: f64::from(start), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
        let world = World { now: Frontiers { fine, coarse: coarse.max(fine) }, states: HashMap::new() };
        Run {
            page,
            kit: Kit::new(),
            world,
            clock,
            pending: Vec::new(),
            coverage: Progress::default(),
            revision: 0,
            outstanding: HashMap::new(),
            told: HashMap::new(),
            delivered: Vec::new(),
            best: None,
            newest: 0,
        }
    }

    fn told(&self, hour: i32) -> Option<&Told> {
        self.told.get(&(hour, self.clock.generation)).filter(|t| !t.retried)
    }

    fn retry(&mut self) -> Result<(), String> {
        if !matches!(self.page.panel(0).body, Body::Failed { .. }) {
            return Ok(());
        }
        if !self.page.retry(0) {
            return Err("the retry the failure advertises does nothing".into());
        }
        let key = (expected(&self.clock).hour, self.clock.generation);
        self.told.get_mut(&key).ok_or("a retry for an hour never answered")?.retried = true;
        self.check()
    }

    fn report(&mut self) {
        let progress = self.world.now.progress();
        if progress != self.coverage {
            self.coverage = progress;
            self.revision += 1;
        }
        self.page.progress(&mut self.world);
    }

    fn frame(&mut self) -> Result<(), String> {
        let requests = self.page.requests(&self.clock);
        invariant_4_asked_again_only_once_coverage_moves_or_the_user_retries(self, &requests)?;
        let snapshot = self.world.now;
        self.pending.extend(requests.into_iter().map(|r| (r, snapshot)));
        self.check()
    }

    fn deliver(&mut self, at: usize, how: How) -> Result<(), String> {
        let (request, then) = self.pending.remove(at);
        let found = match how {
            How::Now => self.world.answer(self.world.now, request.hour),
            How::Then => self.world.answer(then, request.hour),
            How::Fail => Found::Failed(FAILURE.into()),
        };
        let key = (request.hour, request.generation);
        if request.generation == self.clock.generation
            && let Some(issued) = self.outstanding.remove(&key)
        {
            if let Found::Reading { shows, quality, state } = &found
                && state.missing.is_none()
            {
                self.delivered.push(Delivered { generation: request.generation, hour: request.hour, shows: *shows, exact: *quality == Quality::Exact && *shows == request.hour });
            }
            self.told.insert(key, Told { found: found.clone(), issued, retried: false });
        }
        self.page.deliver(Delivery { request, found });
        self.check()
    }

    fn decision(&self) -> Decision {
        self.page.engine().decide(0, self.clock.playing)
    }

    fn check(&mut self) -> Result<(), String> {
        let decision = self.decision();
        let cx = Ctx::new(&self.kit.tokens, &self.kit.styles, &self.kit.text, 0);
        self.page.update(&cx, &self.clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
        invariant_1_shown_says_what_it_is(self, &decision)?;
        invariant_2_never_worse(self, &decision)?;
        invariant_3_no_older_generation(self, &decision)
    }
}

fn invariant_1_shown_says_what_it_is(run: &Run, d: &Decision) -> Result<(), String> {
    let at = expected(&run.clock);
    let (hour, g) = (at.hour, at.generation);
    let told = run.told(hour);
    let value = |s: &Option<Arc<State>>| s.as_deref().and_then(battalions);
    if d.at != hour {
        return Err(format!("the decision is for hour {} at clock hour {hour}", d.at));
    }
    if !matches!(d.body, Body::Picture) && (d.next.is_some() || d.next_hour.is_some() || d.fraction != 0.0) {
        return Err(format!("{:?} carries a lookahead", d.body));
    }
    match &d.body {
        Body::Picture => {
            if !told.is_some_and(|t| t.drawable_exact(hour)) {
                return Err(format!("a picture at hour {hour} with no exact reading delivered for it: {told:?}"));
            }
            if d.hour != hour || value(&d.now) != hour_value(hour) {
                return Err(format!("a picture labelled hour {} draws the value {:?} at clock hour {hour}", d.hour, value(&d.now)));
            }
            if d.chip != (TimeChip::Live { playing: run.clock.playing }) || d.generation != Some(g) {
                return Err(format!("a current picture is labelled {:?} in generation {:?}", d.chip, d.generation));
            }
            let ready = at.next.filter(|&n| run.told(n).is_some_and(|t| t.drawable_exact(n)));
            match (d.next_hour, &d.next) {
                (Some(n), Some(_)) if Some(n) == ready && value(&d.next) == hour_value(n) && (d.fraction - at.fraction).abs() < 1e-6 => {}
                (None, None) if ready.is_none() && d.fraction == 0.0 => {}
                _ => return Err(format!("lookahead {:?} drawing {:?} at fraction {} where {ready:?} is ready at {}", d.next_hour, value(&d.next), d.fraction, at.fraction)),
            }
        }
        Body::Held { since } => {
            if d.hour != *since || d.chip != (TimeChip::Held { hour: *since }) || value(&d.now) != hour_value(*since) {
                return Err(format!("held from {since} labelled {:?} at hour {} draws the value {:?}", d.chip, d.hour, value(&d.now)));
            }
            let generation = d.generation.ok_or("a held reading names no generation")?;
            if generation > g || !run.delivered.iter().any(|r| r.generation == generation && r.shows == *since) {
                return Err(format!("held from {since} in generation {generation}, which never delivered a reading showing it"));
            }
            if generation == g && *since > hour {
                return Err(format!("held from {since}, after the clock hour {hour}"));
            }
        }
        Body::NotRecorded { reason, .. } => {
            let exact = told.and_then(|t| t.exact(hour));
            if !(exact.is_some() && refused(hour) && recorded(hour)) || reason.as_deref() != Some(format!("hour {hour} is not recorded").as_str()) {
                return Err(format!("not recorded at {hour} ({reason:?}) from {told:?}"));
            }
            if d.chip != (TimeChip::Live { playing: run.clock.playing }) || d.generation != Some(g) || d.now.is_some() {
                return Err(format!("not recorded at {hour} labelled {:?} in generation {:?}", d.chip, d.generation));
            }
        }
        Body::OutsideRecording { .. } => {
            if !told.is_some_and(|t| matches!(t.found, Found::Outside)) || recorded(hour) {
                return Err(format!("outside the recording at {hour} from {told:?}"));
            }
            if d.chip != (TimeChip::Reading { hour, spinner: false }) || d.generation != Some(g) || d.now.is_some() {
                return Err(format!("outside at {hour} labelled {:?} in generation {:?}", d.chip, d.generation));
            }
        }
        Body::Failed { failure, retry } => {
            let failed = told.is_some_and(|t| matches!(&t.found, Found::Failed(why) if *why == failure.detail));
            if !failed || *retry != Retry::Local || d.chip != (TimeChip::Reading { hour, spinner: false }) || d.generation != Some(g) || d.now.is_some() {
                return Err(format!("failed at {hour} ({failure:?}, {retry:?}, {:?}) from {told:?}", d.chip));
            }
        }
        Body::Waiting | Body::Loading { .. } => {
            let answered = matches!(d.body, Body::Waiting);
            if answered != told.is_some() || d.now.is_some() || d.generation.is_some() || d.chip != (TimeChip::Reading { hour, spinner: true }) {
                return Err(format!("{:?} labelled {:?} at {hour} from {told:?}", d.body, d.chip));
            }
        }
        other => return Err(format!("unexpected body {other:?}")),
    }
    let panel = run.page.panel(0);
    if panel.body != d.body || panel.frame.time != Some(d.chip) {
        return Err(format!("the page shows {:?} under {:?} for the decision {:?} under {:?}", panel.body, panel.frame.time, d.body, d.chip));
    }
    let model = panel.model().map(|m| (m.hour, m.rows.cell(0, m.rows.column(widget_bars::col::VALUE).unwrap()).value().and_then(Value::measured)));
    let drawn = matches!(d.body, Body::Picture | Body::Held { .. });
    if model != drawn.then(|| (d.hour, hour_value(d.hour))) {
        return Err(format!("the page draws {model:?} for {:?} labelled hour {}", d.body, d.hour));
    }
    Ok(())
}

fn invariant_2_never_worse(run: &mut Run, d: &Decision) -> Result<(), String> {
    let at = expected(&run.clock);
    let (hour, g) = (at.hour, at.generation);
    if let Some(t) = run.told(hour) {
        let instead = match &t.found {
            Found::Outside => Some(matches!(d.body, Body::OutsideRecording { .. })),
            Found::Failed(_) => Some(matches!(d.body, Body::Failed { .. })),
            _ if t.is_final(hour) && !t.drawable_exact(hour) => Some(matches!(d.body, Body::NotRecorded { .. })),
            _ => None,
        };
        match instead {
            Some(true) => return Ok(()),
            Some(false) => return Err(format!("the answer {:?} for the clock hour {hour} is not presented; presented {:?}", t.found, d.body)),
            None => {}
        }
    }
    let presented = match d.body {
        Body::Picture => Some((hour, true)),
        Body::Held { since } if d.generation == Some(g) => Some((since, false)),
        _ => None,
    };
    if let Some((generation, best)) = run.best
        && generation == g
        && presented.is_none_or(|(shown, _)| shown < best)
    {
        return Err(format!("the picture got worse within generation {g}: hour {best} then {:?}", d.body));
    }
    let due = run.delivered.iter().filter(|r| r.generation == g && r.shows <= hour).map(|r| (r.shows, r.exact && r.hour == hour)).max();
    if let Some(due) = due
        && presented.is_none_or(|p| p < due)
    {
        return Err(format!("a completed reading {due:?} at or before hour {hour} is not shown; presented {:?}", d.body));
    }
    if let Some((shown, _)) = presented {
        run.best = Some((g, shown));
    }
    Ok(())
}

fn invariant_3_no_older_generation(run: &mut Run, d: &Decision) -> Result<(), String> {
    let g = run.clock.generation;
    let shown = match d.body {
        Body::Picture | Body::NotRecorded { .. } | Body::OutsideRecording { .. } | Body::Failed { .. } => Some(g),
        Body::Held { .. } => d.generation,
        _ => None,
    };
    if let Some(shown) = shown {
        if shown < run.newest {
            return Err(format!("generation {shown} shown after generation {}", run.newest));
        }
        run.newest = shown;
    }
    Ok(())
}

fn invariant_4_asked_again_only_once_coverage_moves_or_the_user_retries(run: &mut Run, requests: &[Request]) -> Result<(), String> {
    for r in requests {
        let key = (r.hour, r.generation);
        if r.generation != run.clock.generation {
            return Err(format!("{key:?} asked in generation {}", run.clock.generation));
        }
        if run.outstanding.contains_key(&key) {
            return Err(format!("{key:?} asked while its request is outstanding"));
        }
        if let Some(t) = run.told.get(&key)
            && (t.is_final(r.hour) || run.revision <= t.issued && !t.retried)
        {
            return Err(format!("{key:?} asked again after {:?} (issued at coverage {}, now {}, retried {})", t.found, t.issued, run.revision, t.retried));
        }
        run.outstanding.insert(key, run.revision);
    }
    Ok(())
}

fn invariant_5_ends_exact(run: &mut Run, then: bool, fail: bool) -> Result<(), String> {
    run.world.now = Frontiers { fine: LAST, coarse: LAST };
    run.report();
    run.clock = Clock { playing: false, speed: 0.0, ..run.clock };
    let mut fail = fail;
    let hour = expected(&run.clock).hour;
    for _ in 0..6 {
        run.frame()?;
        run.retry()?;
        while !run.pending.is_empty() {
            let (request, _) = run.pending[0];
            let how = if fail && request.hour == hour && request.generation == run.clock.generation {
                fail = false;
                How::Fail
            } else if then {
                How::Then
            } else {
                How::Now
            };
            run.deliver(0, how)?;
        }
    }
    let d = run.decision();
    let ok = match &d.body {
        Body::Picture => recorded(hour) && !refused(hour),
        Body::NotRecorded { .. } => recorded(hour) && refused(hour),
        Body::OutsideRecording { .. } => !recorded(hour),
        _ => false,
    };
    if ok && run.page.panel(0).body == d.body { Ok(()) } else { Err(format!("stopped at {hour} with everything baked, the widget shows {:?}", run.page.panel(0).body)) }
}

#[derive(Clone, Debug)]
struct Case {
    start: i32,
    fine: i32,
    coarse: i32,
    then: bool,
    fail: bool,
}

fn play(case: &Case, ops: &[Op]) -> Result<(), String> {
    let mut run = Run::new(case.start, case.fine, case.coarse);
    run.frame()?;
    for op in ops {
        match *op {
            Op::Play { advance, speed, playing } => {
                let speed = SPEEDS[speed];
                run.clock = Clock { position: run.clock.position + advance, speed, playing: playing && speed > 0.0, ..run.clock };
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
            Op::Deliver { pick } | Op::Fail { pick } if !run.pending.is_empty() => {
                let at = pick % run.pending.len();
                run.deliver(at, if matches!(op, Op::Fail { .. }) { How::Fail } else { How::Now })?;
            }
            Op::Deliver { .. } | Op::Fail { .. } => {}
            Op::DeliverAll => {
                while !run.pending.is_empty() {
                    let last = run.pending.len() - 1;
                    run.deliver(last, How::Now)?;
                }
            }
            Op::Retry => run.retry()?,
        }
    }
    invariant_5_ends_exact(&mut run, case.then, case.fail)
}

fn case() -> impl Strategy<Value = Case> {
    (FIRST - 30..LAST + 30, FIRST - 50..LAST, FIRST - 50..LAST + 1, any::<bool>(), any::<bool>()).prop_map(|(start, fine, coarse, then, fail)| Case { start, fine, coarse, then, fail })
}

#[test]
fn a_reading_ahead_is_due_by_the_hour_it_shows() {
    let case = Case { start: 1_010, fine: 1_005, coarse: 1_006, then: false, fail: false };
    assert_eq!(play(&case, &[Op::Play { advance: 0.0, speed: 1, playing: true }, Op::Deliver { pick: 1 }]), Ok(()));
}

#[test]
fn a_failed_read_belongs_to_its_generation_and_is_asked_again_by_its_retry() {
    let case = Case { start: 1_010, fine: LAST, coarse: LAST, then: false, fail: false };
    let failed = [Op::Report, Op::Deliver { pick: 0 }, Op::Seek { to: 1_100, playing: false }, Op::Fail { pick: 0 }, Op::Report, Op::Report];
    assert_eq!(play(&case, &failed), Ok(()), "stopped on the failure");
    let advanced = [&failed[..4], &[Op::Play { advance: 1.0, speed: 0, playing: false }]].concat();
    assert_eq!(play(&case, &advanced), Ok(()), "advanced past the failure");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4_096))]

    #[test]
    fn the_reading_state_keeps_its_five_invariants_over_any_sequence(case in case(), ops in proptest::collection::vec(op(), 0..80)) {
        let outcome = play(&case, &ops);
        prop_assert!(outcome.is_ok(), "{}", outcome.unwrap_err());
    }
}
