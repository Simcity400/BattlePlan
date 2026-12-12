use std::collections::BTreeSet;
use std::sync::Arc;

use crate::history::{self, Declared, Presence, Said};
use crate::stream::{Dark, Decoder, Record};
use crate::stream_out::{HistoryOut, Light};
use crate::stream_replay::{HistoryEvent, HistoryReplay, Run};

const KEYS: [u64; 2] = [9, 2];
const LANES: [u64; 2] = [1, 2];
const IDS: [i64; 2] = [0, 1];
const HOUR: i32 = 300;
const WHY: &str = "the relations cannot be read";

fn lights() -> [Light; 3] {
    [Light::Lit, Light::Dark(Dark::Gap(Arc::from(WHY))), Light::Dark(Dark::Blind(Arc::from(WHY)))]
}

fn presences() -> Vec<Presence> {
    let mut out = Vec::new();
    for lane in LANES {
        for id in IDS {
            for began in [false, true] {
                out.push(Presence { lane, id, began });
            }
        }
    }
    out
}

fn per_key(choices: &[(bool, Option<Presence>)]) -> Vec<Vec<(u64, bool, Option<Presence>)>> {
    let mut out = vec![Vec::new()];
    for key in KEYS {
        out = out.into_iter().flat_map(|done| choices.iter().map(move |&(absent, p)| done.iter().copied().chain([(key, absent, p)]).collect())).collect();
    }
    out
}

fn saids(lights: &[Option<Light>], choices: &[(bool, Option<Presence>)]) -> Vec<Said> {
    let mut out = Vec::new();
    for light in lights {
        for keys in per_key(choices) {
            let mut said = Said { light: light.clone(), ..Said::default() };
            for (key, absent, p) in keys {
                if absent {
                    said.absent.insert(key);
                }
                if let Some(p) = p {
                    said.presented.insert(key, p);
                }
            }
            out.push(said);
        }
    }
    out
}

fn every_light() -> Vec<Option<Light>> {
    std::iter::once(None).chain(lights().map(Some)).collect()
}

fn every_said() -> Vec<Said> {
    let mut choices = Vec::new();
    for absent in [false, true] {
        choices.push((absent, None));
        choices.extend(presences().into_iter().map(|p| (absent, Some(p))));
    }
    saids(&every_light(), &choices)
}

fn three_hour_saids() -> Vec<Said> {
    let p = |lane, id, began| Some(Presence { lane, id, began });
    saids(&every_light(), &[(false, None), (true, None), (false, p(1, 0, false)), (false, p(1, 0, true)), (false, p(2, 1, false))])
}

fn every_before() -> Vec<Declared> {
    let mut out = vec![Declared::default()];
    for light in lights() {
        if light != Light::Lit {
            out.push(Declared { light, ..Declared::default() });
            continue;
        }
        let carried: Vec<(bool, Option<Presence>)> = std::iter::once((false, None)).chain(presences().into_iter().filter(|p| !p.began).map(|p| (false, Some(p)))).collect();
        for keys in per_key(&carried) {
            let open = keys.into_iter().filter_map(|(key, _, p)| Some((key, p?))).collect();
            out.push(Declared { light: Light::Lit, open, ..Declared::default() });
        }
    }
    out
}

fn say(out: &mut HistoryOut, said: &Said, reversed: bool) {
    let mut keys: Vec<u64> = said.absent.iter().chain(said.presented.keys()).copied().collect::<BTreeSet<_>>().into_iter().collect();
    match (&said.light, reversed) {
        (Some(Light::Lit), true) => out.dark(Dark::Gap(Arc::from(WHY))),
        (Some(Light::Dark(_)), true) => {
            out.lit();
        }
        (Some(Light::Lit), false) => {
            out.lit();
        }
        (Some(Light::Dark(dark)), false) => out.dark(dark.clone()),
        _ => {}
    }
    if reversed {
        keys.reverse();
    }
    for key in keys {
        let p = said.presented.get(&key);
        if !reversed && said.absent.contains(&key) {
            out.absent(key);
        }
        if let Some(p) = p {
            out.present(key, p.lane, p.id, p.began);
        }
        if reversed && said.absent.contains(&key) {
            out.absent(key);
        }
    }
    if reversed {
        match &said.light {
            Some(Light::Lit) => {
                out.lit();
            }
            Some(Light::Dark(dark)) => out.dark(dark.clone()),
            _ => {}
        }
    }
}

fn taken(out: &mut HistoryOut) -> (Vec<u8>, Vec<u8>) {
    let (mut delta, mut seed) = (Vec::new(), Vec::new());
    out.take(&mut delta);
    out.seed(&mut seed);
    (delta, seed)
}

fn listing(now: &Declared) -> Said {
    Said { light: (now.light != Light::Never).then(|| now.light.clone()), presented: now.open.clone(), ..Said::default() }
}

fn cold_seed(hour: i32, now: &Declared) -> Vec<u8> {
    let mut cold = HistoryOut::new();
    cold.begin(hour);
    say(&mut cold, &listing(now), false);
    let mut seed = Vec::new();
    cold.seed(&mut seed);
    seed
}

struct Written {
    before: Vec<u8>,
    delta: Vec<u8>,
    seed: Vec<u8>,
}

fn written(before: &Declared, said: &Said, reversed: bool) -> Written {
    let mut out = HistoryOut::new();
    let mut setup = Vec::new();
    if before.light != Light::Never {
        out.begin(HOUR - 1);
        say(&mut out, &listing(before), false);
        setup = taken(&mut out).1;
    }
    out.begin(HOUR);
    say(&mut out, said, reversed);
    let (delta, seed) = taken(&mut out);
    Written { before: setup, delta, seed }
}

fn replay_at(before: &Declared) -> HistoryReplay {
    let mut replay = HistoryReplay::default();
    if before.light != Light::Never {
        replay.hour(HOUR - 1, &history::seed(before));
    }
    replay
}

fn ordered(events: &[HistoryEvent]) -> bool {
    let rank = |e: &HistoryEvent| match e {
        HistoryEvent::Closed(run) => (0, run.key),
        HistoryEvent::GapEnds { .. } => (1, 0),
        HistoryEvent::GapBegins { .. } => (2, 0),
        HistoryEvent::Opened(run) => (3, run.key),
    };
    events.windows(2).all(|w| rank(&w[0]) < rank(&w[1]))
}

fn resumed(replay: &HistoryReplay, first: i32) -> HistoryReplay {
    let at = replay.shown(first);
    HistoryReplay::resume(at.open, at.dark)
}

fn held(declared: &Declared) -> (Option<&Dark>, Vec<(u64, u64, i64)>) {
    let dark = match &declared.light {
        Light::Dark(dark) => Some(dark),
        _ => None,
    };
    (dark, declared.open.iter().map(|(&key, p)| (key, p.lane, p.id)).collect())
}

fn read(bytes: &[(i32, &[u8])]) -> Vec<Vec<Record>> {
    let mut decoder = Decoder::default();
    bytes.iter().map(|(hour, b)| decoder.hour(*hour, b).unwrap_or_else(|e| panic!("hour {hour} does not decode: {e}"))).collect()
}

fn one_hour(before: &Declared, said: &Said, readers: &[(Declared, HistoryReplay)]) {
    let case = format!("{before:?} then {said:?}");
    let now = said.declare(before);
    let w = written(before, said, false);
    let r = written(before, said, true);
    assert_eq!((&r.delta, &r.seed), (&w.delta, &w.seed), "{case}: the hour is one value whatever order its calls come in");
    let delta = if before.light == Light::Never { read(&[(HOUR, &w.delta)]).remove(0) } else { read(&[(HOUR - 1, &w.before), (HOUR, &w.delta)]).remove(1) };
    assert_eq!(delta, history::delta(before, &now), "{case}: the writer's hour entry is the hour's delta");
    if now.light == Light::Never {
        let refused = Decoder::default().hour(HOUR, &w.seed).expect_err("a seed of an hour never lit nor dark");
        assert!(refused.to_string().contains("neither lit nor dark"), "{case}: a reader refuses it by name: {refused}");
        return;
    }
    let seed = read(&[(HOUR, &w.seed)]).remove(0);
    assert_eq!(seed, history::seed(&now), "{case}: the writer's seed is the hour's seed");
    assert_eq!(cold_seed(HOUR, &now), w.seed, "{case}: a writer starting cold at the hour, told its listing, writes the same seed bytes");
    let mut continuous = replay_at(before);
    let mut warm = continuous.clone();
    let events = continuous.hour(HOUR, &delta);
    assert!(ordered(&events), "{case}: the delta's events come ends first, by key, then darkness, then opens, by key: {events:?}");
    let want = continuous.shown(HOUR);
    let (dark, open) = held(&now);
    assert_eq!((want.dark.as_ref(), want.open.iter().map(|run| (run.key, run.lane, run.id)).collect::<Vec<_>>()), (dark, open), "{case}: the reader holds what the writer holds, in key order");
    let warm_events = warm.hour(HOUR, &seed);
    assert_eq!(warm, continuous, "{case}: a reader holding the hour before reads the seed as the delta: every run, its start, end and whether it was seen to end");
    assert_eq!(warm_events, events, "{case}: and is told the same, in the same order");
    for (state, reader) in readers {
        let mut reader = reader.clone();
        let events = reader.hour(HOUR, &seed);
        assert!(ordered(&events), "{case}: over {state:?}, the seed's events come ends first, by key, then darkness, then opens, by key: {events:?}");
        assert_eq!(reader.shown(HOUR), want, "{case}: a reader holding {state:?} shows the same from the seed's hour");
    }
    assert_eq!(resumed(&continuous, HOUR).shown(HOUR), want, "{case}: a replay resumed from what is shown shows the same");
}

#[test]
fn every_hour_of_a_small_world_reads_the_same_from_its_delta_its_seed_and_a_resume() {
    let befores = every_before();
    let readers: Vec<(Declared, HistoryReplay)> = befores.iter().map(|b| (b.clone(), replay_at(b))).collect();
    let saids = every_said();
    for before in &befores {
        for said in &saids {
            one_hour(before, said, &readers);
        }
    }
    assert_eq!((befores.len(), saids.len()), (28, 1_296), "the world: every state an hour can follow and every hour a dataset can declare");
}

fn seen_from(first: i32, events: &[HistoryEvent]) -> Vec<HistoryEvent> {
    let from = |run: &Run| if run.start < first { Run { start: first, held_before: true, ..*run } } else { *run };
    events
        .iter()
        .map(|event| match event {
            HistoryEvent::Closed(run) => HistoryEvent::Closed(from(run)),
            HistoryEvent::Opened(run) => HistoryEvent::Opened(from(run)),
            other => other.clone(),
        })
        .collect()
}

#[derive(Clone)]
struct Route {
    out: HistoryOut,
    decoder: Decoder,
    replay: HistoryReplay,
}

impl Route {
    fn new(out: HistoryOut) -> Self {
        Self { out, decoder: Decoder::default(), replay: HistoryReplay::default() }
    }

    fn hour(&mut self, hour: i32, said: &Said) -> (Vec<Record>, Vec<HistoryEvent>) {
        self.out.begin(hour);
        say(&mut self.out, said, false);
        let mut bytes = Vec::new();
        self.out.take(&mut bytes);
        let records = self.decoder.hour(hour, &bytes).unwrap_or_else(|e| panic!("hour {hour} does not decode: {e}"));
        let events = self.replay.hour(hour, &records);
        (records, events)
    }
}

#[derive(Clone)]
struct Routes {
    declared: Declared,
    continuous: Route,
    seeded: Vec<(i32, Route)>,
    resumed: Vec<(i32, HistoryReplay)>,
}

struct World<'a> {
    first: Vec<Said>,
    rest: &'a [Said],
    last: i32,
    hours: usize,
}

fn walk(world: &mut World<'_>, routes: &Routes, hour: i32, path: &mut Vec<Said>) {
    let saids = if path.is_empty() { world.first.clone() } else { world.rest.to_vec() };
    for said in saids {
        path.push(said.clone());
        let mut next = routes.clone();
        next.continuous.out.begin(hour);
        say(&mut next.continuous.out, &said, false);
        let folded = next.continuous.out.clone();
        let mut delta = Vec::new();
        next.continuous.out.take(&mut delta);
        let records = next.continuous.decoder.hour(hour, &delta).unwrap_or_else(|e| panic!("{path:?}: hour {hour} does not decode: {e}"));
        let events = next.continuous.replay.hour(hour, &records);
        for (from, route) in &mut next.seeded {
            assert_eq!(seen_from(*from, &route.hour(hour, &said).1), seen_from(*from, &events), "{path:?}: a route seeded at {from} is told at {hour} what the continuous route is told, seen from {from}, in its order");
        }
        for (from, replay) in &mut next.resumed {
            assert_eq!(seen_from(*from, &replay.hour(hour, &records)), seen_from(*from, &events), "{path:?}: a replay resumed at {from} is told at {hour} what the continuous route is told, seen from {from}, in its order");
        }
        next.declared = said.declare(&routes.declared);
        if next.declared.light != Light::Never {
            let mut route = Route::new(folded);
            let mut seed = Vec::new();
            route.out.seed(&mut seed);
            assert_eq!(cold_seed(hour, &next.declared), seed, "{path:?}: the seed at {hour} of a writer folding since the start is, byte for byte, a cold writer's");
            let records = route.decoder.hour(hour, &seed).unwrap_or_else(|e| panic!("{path:?}: the seed at {hour} does not decode: {e}"));
            route.replay.hour(hour, &records);
            next.seeded.push((hour, route));
            next.resumed.push((hour, resumed(&next.continuous.replay, hour)));
        }
        for (from, route) in &next.seeded {
            let shown = next.continuous.replay.shown(*from);
            assert!(shown.runs.windows(2).all(|w| (w[0].start, w[0].key) < (w[1].start, w[1].key)), "{path:?}: at {hour}, the runs shown from {from} are in (start, key) order and no two share a key and a start: {shown:?}");
            assert_eq!(route.replay.shown(*from), shown, "{path:?}: at {hour}, a replay seeded cold at {from} shows from {from} what the continuous replay shows");
        }
        for (from, replay) in &next.resumed {
            assert_eq!(replay.shown(*from), next.continuous.replay.shown(*from), "{path:?}: at {hour}, a replay resumed at {from} shows from {from} what the continuous replay shows");
        }
        world.hours += 1;
        if hour < world.last {
            walk(world, &next, hour + 1, path);
        }
        path.pop();
    }
}

#[test]
fn every_three_hours_of_a_small_world_show_the_same_from_each_hour_through_deltas_seeds_and_resumes() {
    let rest = three_hour_saids();
    let mut first: Vec<Said> = Vec::new();
    let mut reached: Vec<Declared> = Vec::new();
    for said in &rest {
        let now = said.declare(&Declared::default());
        if !reached.contains(&now) {
            reached.push(now);
            first.push(said.clone());
        }
    }
    let routes = Routes { declared: Declared::default(), continuous: Route::new(HistoryOut::new()), seeded: Vec::new(), resumed: Vec::new() };
    let mut world = World { first, rest: &rest, last: HOUR, hours: 0 };
    walk(&mut world, &routes, HOUR - 2, &mut Vec::new());
    let (first, rest) = (world.first.len(), rest.len());
    assert_eq!((first, rest), (19, 100), "the world: every distinct first hour, then every hour of a smaller space");
    assert_eq!(world.hours, first + first * rest + first * rest * rest);
}

fn replayed_allocations(open: u64) -> usize {
    let lit = Record::Sight { absent: Arc::from("") };
    let mut replay = HistoryReplay::default();
    let opening: Vec<Record> = std::iter::once(lit).chain((0..open).map(|key| Record::Open { key, lane: key, id: 0, known: true })).collect();
    replay.hour(0, &opening);
    let hours: Vec<Vec<Record>> = (1..=200).map(|hour| {
        let key = u64::try_from(hour).expect("a positive hour") % open;
        vec![Record::Close { key }, Record::Open { key, lane: key, id: i64::from(hour), known: true }]
    }).collect();
    let (events, made) = crate::test_allocator::allocations(|| (1..).zip(&hours).map(|(hour, records)| replay.hour(hour, records).len()).sum::<usize>());
    assert_eq!(events, 400, "each hour closes one run and opens its successor");
    made
}

#[test]
fn a_replayed_hour_costs_the_records_it_holds_not_the_runs_left_open() {
    let few = replayed_allocations(16);
    let many = replayed_allocations(16_384);
    assert!(many < 2 * few, "replaying 200 hours that each change one run allocated {many} times beside 16,384 open runs, against {few} beside 16");
}
