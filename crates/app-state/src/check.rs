use std::cell::RefCell;
use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::hash::BuildHasher;
use std::fmt::Debug;

use proptest::collection::vec;
use proptest::prelude::any;
use proptest::strategy::Strategy;
use proptest::test_runner::{Config, RngSeed, TestCaseError, TestRunner};

use crate::machine::{Event, Ignored, Kind, Machine, Outcome, Token, Transition};

pub const SEED_VARIABLE: &str = "APP_STATE_SEED";

fn seed(fixed: u64) -> u64 {
    match std::env::var(SEED_VARIABLE) {
        Err(_) => fixed,
        Ok(given) if given.trim().is_empty() => fixed,
        Ok(given) if given == "fresh" => RandomState::new().hash_one(fixed),
        Ok(given) => {
            let parsed = match given.strip_prefix("0x") {
                Some(hex) => u64::from_str_radix(hex, 16),
                None => given.parse(),
            };
            parsed.unwrap_or_else(|_| panic!("{SEED_VARIABLE} is \"fresh\" or a seed, not {given:?}"))
        }
    }
}

pub fn run<S: Strategy>(cases: u32, fixed: u64, strategy: S, test: impl Fn(S::Value) -> Result<(), TestCaseError>) -> u64 {
    let seed = seed(fixed);
    let config = Config { cases, rng_seed: RngSeed::Fixed(seed), failure_persistence: None, ..Config::default() };
    if let Err(failure) = TestRunner::new(config).run(&strategy, test) {
        panic!("{failure}
seed {seed:#x}; run again with {SEED_VARIABLE}={seed:#x}");
    }
    seed
}

pub fn token(awaiting: &[Token], pick: u32) -> Token {
    match awaiting {
        [] => Token::raw(u64::from(pick % 9)),
        _ if pick % 3 != 0 => awaiting[(pick as usize / 3) % awaiting.len()],
        _ => Token::raw(u64::from(pick % 9)),
    }
}

type Row = (&'static str, &'static str, &'static str, Vec<&'static str>);

#[derive(Debug, Default)]
pub struct Audit {
    seen: BTreeSet<Row>,
    strays: BTreeMap<Row, String>,
}

impl Audit {
    pub fn step<M>(&mut self, machine: &mut M, event: M::Event) -> Outcome<M::Effect>
    where
        M: Machine + Clone + PartialEq + Debug,
        M::Event: Debug,
        M::Effect: Debug,
    {
        let before = machine.clone();
        let awaited = machine.awaiting();
        let (from, kind, reply) = (machine.kind(), crate::machine::Kind::kind(&event), event.reply());
        let shown = format!("{event:?}");
        let outcome = machine.step(event);
        if let Some(token) = reply {
            if !awaited.contains(&token) {
                assert!(matches!(outcome, Outcome::Ignored(Ignored::Stale)), "a reply with stale {token:?} was not ignored: {shown} gave {outcome:?}");
            }
        }
        match &outcome {
            Outcome::Applied(effects) => {
                let row = (from, kind, machine.kind(), effects.iter().map(Kind::kind).collect::<Vec<_>>());
                if !M::TABLE.iter().any(|t| (t.from, t.event, t.to, t.effects.to_vec()) == row) {
                    self.strays.entry(row.clone()).or_insert(shown);
                }
                self.seen.insert(row);
            }
            _ => assert_eq!(*machine, before, "the refused or ignored {shown} changed the state"),
        }
        outcome
    }

    pub fn covered(&self, table: &[Transition], seed: u64, gate: bool) {
        let strays: Vec<String> = self.strays.iter().map(|((from, event, to, effects), shown)| format!("{from:?}, {event:?} => {to:?} {effects:?}; by {shown}")).collect();
        assert!(strays.is_empty(), "runs took transitions the table does not hold (seed {seed:#x}):
{}", strays.join("
"));
        if !gate {
            return;
        }
        let missing: Vec<_> = table.iter().filter(|t| !self.seen.contains(&(t.from, t.event, t.to, t.effects.to_vec()))).collect();
        assert!(missing.is_empty(), "the table holds transitions no run took: {missing:#?}");
    }
}

pub struct Explore<M: Machine> {
    pub seed: u64,
    pub cases: u32,
    pub start: fn() -> M,
    pub decode: fn(&M, u8, u32) -> M::Event,
    pub users: fn(&M) -> Vec<M::Event>,
    pub holds: fn(&M),
}

impl<M> Explore<M>
where
    M: Machine + Clone + PartialEq + Debug,
    M::Event: Clone + Debug,
    M::Effect: Debug,
{
    pub fn run(&self) {
        let audit = RefCell::new(Audit::default());
        let seed = run(self.cases, self.seed, vec((any::<u8>(), any::<u32>()), 0..48), |ops| {
            let mut machine = (self.start)();
            let mut audit = audit.borrow_mut();
            for (choice, pick) in ops {
                let event = (self.decode)(&machine, choice, pick);
                audit.step(&mut machine, event);
                (self.holds)(&machine);
                settles(&machine, &(self.users)(&machine), 4);
            }
            Ok(())
        });
        audit.borrow().covered(M::TABLE, seed, seed == self.seed);
    }
}

pub fn settles<M>(machine: &M, users: &[M::Event], depth: usize)
where
    M: Machine + Clone + Debug,
    M::Event: Clone,
{
    let mut queue = VecDeque::from([(machine.clone(), 0)]);
    while let Some((at, steps)) = queue.pop_front() {
        if M::RESTING.contains(&at.kind()) {
            return;
        }
        if steps == depth {
            continue;
        }
        for event in users {
            let mut next = at.clone();
            if next.step(event.clone()).applied() {
                queue.push_back((next, steps + 1));
            }
        }
    }
    panic!("no {depth} user events bring {machine:?} to rest");
}

