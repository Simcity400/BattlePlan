use std::collections::BTreeSet;
use std::sync::Arc;

use crate::history::{self, Declared, Presence, Said};
use crate::stream::{Dark, Decoder, Record};
use crate::stream_out::{HistoryOut, Light};
use crate::stream_replay::{HistoryEvent, HistoryReplay};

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
        out = out.into_iter().flat_map(|done| choices.iter().map(move |&(ended, p)| done.iter().copied().chain([(key, ended, p)]).collect())).collect();
    }
    out
}

fn saids(choices: &[(bool, Option<Presence>)]) -> Vec<Said> {
    let mut out = Vec::new();
    for light in std::iter::once(None).chain(lights().map(Some)) {
        for keys in per_key(choices) {
            let mut said = Said { light: light.clone(), ..Said::default() };
            for (key, ended, p) in keys {
                if ended {
                    said.ended.insert(key);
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

fn every_said() -> Vec<Said> {
    let mut choices = Vec::new();
    for ended in [false, true] {
        choices.push((ended, None));
        choices.extend(presences().into_iter().map(|p| (ended, Some(p))));
    }
    saids(&choices)
}

fn some_saids() -> Vec<Said> {
    let p = |lane, id, began| Some(Presence { lane, id, began });
    saids(&[(false, None), (true, None), (false, p(1, 0, false)), (false, p(2, 0, false)), (false, p(1, 1, false)), (false, p(1, 0, true)), (true, p(1, 0, false))])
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
            out.push(Declared { light: Light::Lit, ended: BTreeSet::new(), open });
        }
    }
    out
}

fn say(out: &mut HistoryOut, said: &Said, reversed: bool) {
    let mut keys: Vec<u64> = said.ended.iter().chain(said.presented.keys()).copied().collect::<BTreeSet<_>>().into_iter().collect();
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
        if !reversed && said.ended.contains(&key) {
            out.absent(key);
        }
        if let Some(p) = p {
            out.present(key, p.lane, p.id, p.began);
        }
        if reversed && said.ended.contains(&key) {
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

fn as_said(before: &Declared) -> Said {
    Said { light: (before.light != Light::Never).then(|| before.light.clone()), ended: BTreeSet::new(), presented: before.open.clone() }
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
        say(&mut out, &as_said(before), false);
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

type Facts = (Option<Dark>, BTreeSet<(u64, u64, i64, bool)>);

fn facts(replay: &HistoryReplay, hour: i32) -> Facts {
    (replay.dark().cloned(), replay.open().map(|run| (run.key, run.lane, run.id, run.start == hour && !run.held_before)).collect())
}

fn carried(declared: &Declared) -> (Light, Vec<(u64, u64, i64)>) {
    (declared.light.clone(), declared.open.iter().map(|(&key, p)| (key, p.lane, p.id)).collect())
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
    let mut continuous = replay_at(before);
    let mut warm = continuous.clone();
    let events = continuous.hour(HOUR, &delta);
    assert!(ordered(&events), "{case}: the delta's events come ends first, by key, then darkness, then opens, by key: {events:?}");
    assert_eq!(carried(&continuous.declared()), carried(&now), "{case}: the reader holds what the writer holds");
    let warm_events = warm.hour(HOUR, &seed);
    assert_eq!(warm, continuous, "{case}: a reader holding the hour before reads the seed as the delta: every run, its start, end and whether it was seen to end");
    assert_eq!(warm_events, events, "{case}: and is told the same, in the same order");
    let want = facts(&continuous, HOUR);
    for (state, reader) in readers {
        let mut reader = reader.clone();
        let events = reader.hour(HOUR, &seed);
        assert!(ordered(&events), "{case}: over {state:?}, the seed's events come ends first, by key, then darkness, then opens, by key: {events:?}");
        assert_eq!(facts(&reader, HOUR), want, "{case}: a reader holding {state:?} reads the seed to the same open runs, lanes, identities and starts");
    }
    let resumed = HistoryReplay::resume(continuous.open().copied(), continuous.dark().cloned());
    assert!(resumed.open().eq(continuous.open()) && resumed.dark() == continuous.dark(), "{case}: a replay resumed from the open runs holds them in the same order");
    let listed = said.light.is_some() && (before.light != Light::Lit || now.light != Light::Lit || before.open.keys().all(|k| said.ended.contains(k) || said.presented.contains_key(k)));
    if listed {
        let mut cold = HistoryOut::new();
        cold.begin(HOUR);
        say(&mut cold, said, false);
        assert_eq!(taken(&mut cold).1, w.seed, "{case}: a writer starting at the hour writes the same seed when nothing is carried into it");
    }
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

#[test]
fn every_two_hours_of_a_small_world_read_the_same_through_deltas_seeds_and_a_resume() {
    let saids = some_saids();
    let mut cases = 0;
    for first in &saids {
        for second in &saids {
            cases += 1;
            let case = format!("{first:?} then {second:?}");
            let mut out = HistoryOut::new();
            out.begin(HOUR - 1);
            say(&mut out, first, false);
            let (d1, s1) = taken(&mut out);
            out.begin(HOUR);
            say(&mut out, second, true);
            let (d2, s2) = taken(&mut out);
            let one = first.declare(&Declared::default());
            let two = second.declare(&one);
            if one.light == Light::Never || two.light == Light::Never {
                continue;
            }
            let first_delta = read(&[(HOUR - 1, &d1)]).remove(0);
            let seeded = read(&[(HOUR - 1, &s1), (HOUR, &d2)]);
            let seeds = read(&[(HOUR - 1, &s1), (HOUR, &s2)]);
            assert_eq!(seeded[1], history::delta(&one, &two), "{case}: the second hour's entry is its delta over the first");
            let mut through = HistoryReplay::default();
            through.hour(HOUR - 1, &first_delta);
            let mut continuous = HistoryReplay::default();
            continuous.hour(HOUR - 1, &seeded[0]);
            assert_eq!(through, continuous, "{case}: a first hour reads the same from its delta and its seed");
            let mut resumed = HistoryReplay::resume(continuous.open().copied(), continuous.dark().cloned());
            let mut reseeded = continuous.clone();
            let events = continuous.hour(HOUR, &seeded[1]);
            assert_eq!(reseeded.hour(HOUR, &seeds[1]), events, "{case}: a seed at the second hour tells a reader of the first what the delta does");
            assert_eq!(reseeded, continuous, "{case}: and leaves it holding the same runs");
            assert_eq!(resumed.hour(HOUR, &seeded[1]), events, "{case}: a replay resumed after the first hour is told the same");
            assert!(resumed.open().eq(continuous.open()) && resumed.dark() == continuous.dark(), "{case}: and holds the same open runs");
            let mut cold = HistoryReplay::default();
            cold.hour(HOUR, &seeds[1]);
            assert_eq!(facts(&cold, HOUR), facts(&continuous, HOUR), "{case}: a reader starting at the second hour's seed agrees on what is open");
        }
    }
    assert_eq!(cases, 196 * 196);
}
