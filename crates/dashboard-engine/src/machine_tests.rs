use std::collections::HashMap;
use std::sync::Arc;

use dataset::{State, catalogue};
use proptest::prelude::*;
use timeline::{Quality, Span};
use widget_core::model::{Cell, Column, RowKey, Table};
use widget_core::{Body, Fixed, TimeChip, Value};

use crate::cadence::Clock;
use crate::core::{Decision, Delivery, Engine, Found, Progress, Reading, Request, SourceId, Verdict};

const FIRST: i32 = 1_000;
const LAST: i32 = 1_191;
const SPEEDS: [f64; 7] = [0.0, 15.0, 30.0, 60.0, 240.0, 720.0, 1_440.0];

struct World {
    fine: i32,
    coarse: i32,
    states: HashMap<i32, Arc<State>>,
}

impl World {
    fn refused(hour: i32) -> bool {
        hour.rem_euclid(37) == 0
    }

    fn state(&mut self, hour: i32) -> Arc<State> {
        Arc::clone(self.states.entry(hour).or_insert_with(|| {
            if World::refused(hour) {
                return Arc::new(State { table: Table::default(), missing: Some(format!("hour {hour} is not recorded").into()) });
            }
            let mut table = Table::new(vec![Column::new("battalions", "Battalions")]);
            table.push(RowKey::from("AAA"), vec![Cell::Value(Value::known(Fixed::from(i64::from(hour))))]).unwrap();
            Arc::new(State::new(table))
        }))
    }

    fn answer(&mut self, hour: i32) -> Found {
        if !(FIRST..=LAST).contains(&hour) {
            return Found::Outside;
        }
        if hour <= self.fine {
            return Found::Reading { shows: hour, quality: Quality::Exact, state: self.state(hour) };
        }
        if hour <= self.coarse {
            let shows = (hour - hour.rem_euclid(24)).max(self.fine).max(FIRST);
            return Found::Reading { shows, quality: Quality::Coarse, state: self.state(shows) };
        }
        if self.fine >= FIRST {
            return Found::Reading { shows: self.fine, quality: Quality::Beyond, state: self.state(self.fine) };
        }
        Found::Nothing
    }

    fn progress(&self) -> Progress {
        let count = |through: i32| u64::try_from(through.min(LAST) - FIRST + 1).unwrap_or(0);
        Progress { hours_baked: count(self.fine), hours: count(LAST), days_baked: count(self.coarse) / 24, days: count(LAST) / 24 }
    }
}

#[derive(Clone, Debug)]
enum Op {
    Play { advance: f64, speed: usize, playing: bool },
    Seek { to: i32, playing: bool },
    Bake { fine: i32, coarse: i32, report: bool },
    Report,
    Deliver { pick: usize },
    DeliverAll,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (0.0f64..30.0, 0..SPEEDS.len(), any::<bool>()).prop_map(|(advance, speed, playing)| Op::Play { advance, speed, playing }),
        1 => (FIRST - 40..LAST + 40, any::<bool>()).prop_map(|(to, playing)| Op::Seek { to, playing }),
        1 => (0..60i32, 0..90i32, any::<bool>()).prop_map(|(fine, coarse, report)| Op::Bake { fine, coarse, report }),
        1 => Just(Op::Report),
        4 => any::<usize>().prop_map(|pick| Op::Deliver { pick }),
        1 => Just(Op::DeliverAll),
    ]
}

struct Run {
    engine: Engine,
    source: SourceId,
    world: World,
    clock: Clock,
    pending: Vec<Request>,
    asked: HashMap<(i32, u64), (u64, bool)>,
    accepted: Vec<(Reading, u64)>,
    best: Option<(u64, (i32, u8))>,
    newest_presented: u64,
}

impl Run {
    fn new(start: i32, fine: i32, coarse: i32) -> Self {
        let mut engine = Engine::new();
        engine.set_extent(Span::new(FIRST, LAST).unwrap());
        let source = engine.source(catalogue::ARMY.instance(catalogue::ARMY.defaults()));
        let clock = Clock { position: f64::from(start), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
        let world = World { fine, coarse: coarse.max(fine), states: HashMap::new() };
        Run { engine, source, world, clock, pending: Vec::new(), asked: HashMap::new(), accepted: Vec::new(), best: None, newest_presented: 0 }
    }

    fn hour(&self) -> i32 {
        self.engine.cadence().map_or(0, |c| c.hour)
    }

    fn frame(&mut self) -> Result<(), String> {
        let revision = self.engine.sources[self.source].revision;
        let requests = self.engine.frame(&self.clock);
        invariant_4_asked_once(&mut self.asked, &requests, revision)?;
        self.pending.extend(requests);
        self.check()
    }

    fn deliver(&mut self, at: usize) -> Result<(), String> {
        let request = self.pending.remove(at);
        let found = self.world.answer(request.hour);
        let final_answer = match &found {
            Found::Reading { shows, quality, .. } => *quality == Quality::Exact && *shows == request.hour,
            Found::Outside => true,
            Found::Nothing | Found::Failed(_) => false,
        };
        let reading = match &found {
            Found::Reading { shows, quality, state } => Some(Reading { hour: request.hour, shows: *shows, quality: *quality, state: Arc::clone(state), generation: request.generation }),
            _ => None,
        };
        if self.engine.deliver(Delivery { request, found }) {
            if let Some(entry) = self.asked.get_mut(&(request.hour, request.generation)) {
                entry.1 = final_answer;
            }
            if let Some(r) = reading.filter(|r| r.state.missing.is_none()) {
                self.accepted.push((r, request.generation));
            }
        }
        self.check()
    }

    fn check(&mut self) -> Result<(), String> {
        let decision = self.engine.decide(self.source, self.clock.playing);
        let hour = self.hour();
        invariant_1_shown_says_what_it_is(&self.engine, self.source, &decision, hour)?;
        invariant_2_never_worse(&self.engine, self.source, &self.accepted, &mut self.best, hour)?;
        invariant_3_no_older_generation(&mut self.newest_presented, &decision)
    }
}

fn invariant_1_shown_says_what_it_is(engine: &Engine, source: SourceId, d: &Decision, hour: i32) -> Result<(), String> {
    let generation = engine.generation();
    let s = &engine.sources[source];
    let same = |a: &Option<Arc<State>>, b: &Arc<State>| a.as_ref().is_some_and(|a| Arc::ptr_eq(a, b));
    match &d.body {
        Body::Picture => {
            let r = s.picture.as_ref().ok_or("a picture with nothing to draw")?;
            if !(r.generation == generation && r.is_final() && r.hour == hour && d.hour == hour && same(&d.now, &r.state)) {
                return Err(format!("a picture labelled hour {} draws {r:?} at clock hour {hour}", d.hour));
            }
            if !matches!(d.chip, TimeChip::Live { .. }) || d.generation != Some(generation) {
                return Err(format!("a current picture is labelled {:?}", d.chip));
            }
        }
        Body::Held { since } => {
            let r = s.picture.as_ref().ok_or("held with nothing to hold")?;
            if !(r.shows == *since && d.hour == *since && d.chip == TimeChip::Held { hour: *since } && same(&d.now, &r.state)) {
                return Err(format!("held from {since} draws {r:?} labelled {:?}", d.chip));
            }
            if r.generation == generation && r.is_final() && r.hour == hour {
                return Err("the current exact reading is labelled held".into());
            }
            if d.generation != Some(r.generation) {
                return Err("a held reading names another generation".into());
            }
        }
        Body::NotRecorded { .. } => match s.verdict_for(hour, generation) {
            Some(Verdict::NotRecorded(r)) if r.is_final() && r.hour == hour && World::refused(hour) => {}
            other => return Err(format!("not recorded at {hour} from {other:?}")),
        },
        Body::OutsideRecording { .. } => {
            if !matches!(s.verdict_for(hour, generation), Some(Verdict::Outside)) || (FIRST..=LAST).contains(&hour) {
                return Err(format!("outside the recording at {hour}"));
            }
        }
        Body::Waiting | Body::Loading { .. } => {
            if d.now.is_some() || d.generation.is_some() {
                return Err("waiting with a picture".into());
            }
        }
        other => return Err(format!("unexpected body {other:?}")),
    }
    Ok(())
}

fn invariant_2_never_worse(engine: &Engine, source: SourceId, accepted: &[(Reading, u64)], best: &mut Option<(u64, (i32, u8))>, hour: i32) -> Result<(), String> {
    let generation = engine.generation();
    let s = &engine.sources[source];
    let shown = s.picture.as_ref().filter(|r| r.generation == generation).map(Reading::rank);
    if let Some((g, rank)) = *best
        && g == generation
        && shown.is_none_or(|now| now < rank)
    {
        return Err(format!("the picture got worse within generation {g}: {rank:?} then {shown:?}"));
    }
    let due = accepted.iter().filter(|(r, g)| *g == generation && r.hour <= hour).map(|(r, _)| r.rank()).max();
    if let Some(due) = due
        && shown.is_none_or(|now| now < due)
    {
        return Err(format!("a completed reading {due:?} at or before hour {hour} is not shown; shown {shown:?}"));
    }
    if let Some(rank) = shown {
        *best = Some((generation, rank));
    }
    Ok(())
}

fn invariant_3_no_older_generation(newest: &mut u64, d: &Decision) -> Result<(), String> {
    if let Some(g) = d.generation {
        if g < *newest {
            return Err(format!("generation {g} shown after generation {newest}"));
        }
        *newest = g;
    }
    Ok(())
}

fn invariant_4_asked_once(asked: &mut HashMap<(i32, u64), (u64, bool)>, requests: &[Request], revision: u64) -> Result<(), String> {
    for r in requests {
        let key = (r.hour, r.generation);
        if let Some(&(issued, final_answer)) = asked.get(&key)
            && (final_answer || revision <= issued)
        {
            return Err(format!("{key:?} asked again (final {final_answer}, issued at coverage {issued}, now {revision})"));
        }
        asked.insert(key, (revision, false));
    }
    Ok(())
}

fn invariant_5_ends_exact(run: &mut Run) -> Result<(), String> {
    run.world.fine = LAST;
    run.world.coarse = LAST;
    let progress = run.world.progress();
    run.engine.set_progress(run.source, progress);
    run.clock = Clock { playing: false, speed: 0.0, ..run.clock };
    for _ in 0..4 {
        run.frame()?;
        while !run.pending.is_empty() {
            run.deliver(0)?;
        }
    }
    let hour = run.hour();
    let d = run.engine.decide(run.source, false);
    let ok = match &d.body {
        Body::Picture => (FIRST..=LAST).contains(&hour) && !World::refused(hour),
        Body::NotRecorded { .. } => World::refused(hour),
        Body::OutsideRecording { .. } => !(FIRST..=LAST).contains(&hour),
        _ => false,
    };
    if ok { Ok(()) } else { Err(format!("stopped at {hour} with everything baked, the widget shows {:?}", d.body)) }
}

fn play(start: i32, fine: i32, coarse: i32, ops: &[Op]) -> Result<(), String> {
    let mut run = Run::new(start, fine, coarse);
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
                run.world.fine += fine;
                run.world.coarse = (run.world.coarse + coarse).max(run.world.fine);
                if report {
                    let progress = run.world.progress();
                    run.engine.set_progress(run.source, progress);
                }
            }
            Op::Report => {
                let progress = run.world.progress();
                run.engine.set_progress(run.source, progress);
                run.frame()?;
            }
            Op::Deliver { pick } if !run.pending.is_empty() => {
                let at = pick % run.pending.len();
                run.deliver(at)?;
            }
            Op::Deliver { .. } => {}
            Op::DeliverAll => {
                while !run.pending.is_empty() {
                    let last = run.pending.len() - 1;
                    run.deliver(last)?;
                }
            }
        }
    }
    invariant_5_ends_exact(&mut run)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4_096))]

    #[test]
    fn the_reading_state_keeps_its_five_invariants_over_any_sequence(
        start in FIRST - 30..LAST + 30,
        fine in FIRST - 50..LAST,
        coarse in FIRST - 50..LAST + 1,
        ops in proptest::collection::vec(op(), 0..80),
    ) {
        let outcome = play(start, fine, coarse, &ops);
        prop_assert!(outcome.is_ok(), "{}", outcome.unwrap_err());
    }
}
