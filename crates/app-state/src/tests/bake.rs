use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use proptest::collection::vec;
use proptest::prelude::any;

use crate::app::{App, AppEffect, AppEvent};
use crate::bake::{BakeEffect, BakeEvent, Bakes, Chain, Child, ChildEffect, ChildEvent, Exit, Holding, Order, Part, Rebaked, Wants, BUSY_TRIES, QUEUED, REBUILDING, STILL_HELD, STOP_SECONDS, UNASKED};
use crate::check::{token, Audit, Explore};
use crate::leaving::{Leave, LeavingEvent};
use crate::machine::{Ignored, Kind, Machine, Outcome, Token};
use crate::session::{CampaignEvent, RecordingId, Role};

const PID: u32 = 4242;

fn decode(child: &Child, choice: u8, pick: u32) -> ChildEvent {
    let token = token(&child.awaiting(), pick);
    match choice % 6 {
        0 => ChildEvent::Started { token, pid: PID + pick % 3 },
        1 => ChildEvent::NotStarted { token, why: "Couldn’t start the background bake: Access is denied.".into() },
        2 | 3 => ChildEvent::Exited { token, exit: Exit { code: [Some(0), Some(3), None][pick as usize % 3] } },
        4 => ChildEvent::Unwanted,
        _ => ChildEvent::Tick([0.5, STOP_SECONDS][pick as usize % 2]),
    }
}

fn child_holds(child: &Child) {
    let done = matches!(child.kind(), "ended" | "refused" | "gone");
    assert_eq!(child.awaiting().is_empty(), done, "a child that may still run is always awaited, so it can be stopped: {child:?}");
}

#[test]
fn a_bake_child_keeps_its_invariants_with_its_replies_in_any_order() {
    Explore::<Child> {
        seed: 0xbac0_0001,
        cases: 768,
        start: || Child::start(Token::raw(1)),
        decode,
        users: |_| vec![ChildEvent::Unwanted, ChildEvent::Tick(STOP_SECONDS)],
        holds: child_holds,
    }
    .run();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum World {
    Refuses,
    Runs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Spawned,
    Exited,
    Unwanted,
    Tick,
}

fn every_order(left: &mut Vec<Step>, done: &mut Vec<Step>, out: &mut Vec<Vec<Step>>) {
    if left.is_empty() {
        out.push(done.clone());
        return;
    }
    let mut tried = BTreeSet::new();
    for at in 0..left.len() {
        if !tried.insert(left[at]) {
            continue;
        }
        let step = left.remove(at);
        done.push(step);
        every_order(left, done, out);
        done.pop();
        left.insert(at, step);
    }
}

const NOT_IN_A_REAL_ORDER_OF_WHOLE_TICKS: [(&str, &str, &str); 3] = [("stopping", "tick", "stopping"), ("abandoned", "tick", "abandoned"), ("exited-early", "not-started", "refused")];

#[test]
fn every_order_of_a_childs_replies_ends_it_with_exactly_one_answer_and_at_most_one_stop() {
    let token = Token::raw(1);
    let mut audit = Audit::default();
    let mut orders = 0;
    for world in [World::Refuses, World::Runs] {
        for (unwanted, ticks) in [(false, 0), (true, 0), (true, 1), (true, 2)] {
            let mut left = vec![Step::Spawned];
            if world == World::Runs {
                left.push(Step::Exited);
            }
            if unwanted {
                left.push(Step::Unwanted);
            }
            left.extend(std::iter::repeat_n(Step::Tick, ticks));
            let mut all = Vec::new();
            every_order(&mut left, &mut Vec::new(), &mut all);
            for order in all {
                orders += 1;
                let mut child = Child::start(token);
                let (mut started, mut stops, mut seen_unwanted, mut exited) = (false, 0, false, false);
                let mut stop_due = false;
                for step in &order {
                    let event = match (step, world) {
                        (Step::Spawned, World::Runs) => ChildEvent::Started { token, pid: PID },
                        (Step::Spawned, World::Refuses) => ChildEvent::NotStarted { token, why: "Couldn’t start the background bake: Access is denied.".into() },
                        (Step::Exited, _) => ChildEvent::Exited { token, exit: Exit { code: Some(0) } },
                        (Step::Unwanted, _) => ChildEvent::Unwanted,
                        (Step::Tick, _) => ChildEvent::Tick(STOP_SECONDS),
                    };
                    let both_before = seen_unwanted && started;
                    match step {
                        Step::Unwanted => seen_unwanted = true,
                        Step::Exited => exited = true,
                        Step::Spawned => started = world == World::Runs,
                        Step::Tick => {}
                    }
                    if !both_before && seen_unwanted && started {
                        stop_due = !exited;
                    }
                    let outcome = audit.step(&mut child, event);
                    for ChildEffect::Stop { token: stopped } in outcome.effects() {
                        assert_eq!(stopped, token);
                        assert!(started, "{order:?}: a stop before the spawn was answered");
                        stops += 1;
                    }
                    child_holds(&child);
                }
                assert!(stops <= 1, "{order:?} in {world:?}: stopped {stops} times");
                assert_eq!(stops == 1, stop_due, "{order:?} in {world:?}: a child is stopped exactly when, once it is both unwanted and started, it has not yet exited");
                let end = child.kind();
                let expected: &[&str] = match (world, seen_unwanted) {
                    (_, true) => &["gone"],
                    (World::Refuses, false) => &["refused"],
                    (World::Runs, false) => &["ended"],
                };
                assert!(expected.contains(&end), "{order:?} in {world:?} ended {end}");
                assert!(child.awaiting().is_empty(), "{order:?}: every reply is in, so nothing is awaited");
            }
        }
    }
    assert!(orders > 50, "only {orders} orders were explored");
    let rows: Vec<_> = Child::TABLE.iter().copied().filter(|t| !NOT_IN_A_REAL_ORDER_OF_WHOLE_TICKS.contains(&(t.from, t.event, t.to))).collect();
    audit.covered(&rows, 0, true);
}

fn chain(revision: u32, branch: u64) -> Chain {
    Chain { revision: format!("revision-{}", revision % 2), branch, joins: BTreeMap::new() }
}

const HOST: &str = "land.army?count=host";
const FIGHTERS: &str = "air.wings?kind=fighter";
const FACTORIES: &str = "world.factories";

pub(crate) fn wants_of(pick: u32) -> Wants {
    let also: BTreeSet<String> = [HOST, FIGHTERS].iter().enumerate().filter(|(at, _)| pick >> at & 1 == 1).map(|(_, name)| (*name).to_owned()).collect();
    let first = if pick >> 2 & 1 == 1 { also.iter().cloned().chain([FACTORIES.to_owned()]).collect() } else { vec![FACTORIES.to_owned()] };
    Wants { first, also }
}

fn order(revision: u32, branch: u64) -> Order {
    Order { chain: chain(revision, branch), recording: RecordingId("campaign".into()), path: PathBuf::from(format!("campaign-{}.battleplan", revision % 2)), from: None, wants: wants_of(revision / 4) }
}

fn holding(revision: u32) -> Holding {
    Holding { revision: format!("revision-{}", revision % 2), joins: BTreeMap::new() }
}

fn part(n: u32) -> Part {
    Part { dataset: "army".into(), params: Vec::new(), first: 0, last: 719 + (n % 2) as i32 }
}

#[derive(Clone, Copy, Debug, Default)]
struct Real {
    replied: bool,
    refused: bool,
    exited: bool,
}

#[derive(Clone, Default)]
struct Answers {
    spawned: BTreeSet<Token>,
    started: BTreeSet<Token>,
    refused: BTreeSet<Token>,
    stopped: BTreeSet<Token>,
    children: BTreeMap<Token, (Chain, Real)>,
    discards: BTreeMap<Token, (Chain, Part)>,
    unclean: BTreeSet<(Chain, Part)>,
}

impl Answers {
    fn running(&self) -> Vec<Token> {
        self.children.iter().filter(|(_, (_, real))| !real.refused && !(real.exited && real.replied)).map(|(token, _)| *token).collect()
    }

    fn actors(&self) -> Vec<&Chain> {
        let children = self.children.values().filter(|(_, real)| !real.refused && !real.exited).map(|(chain, _)| chain);
        children.chain(self.discards.values().map(|(chain, _)| chain)).collect()
    }

    fn saw(&mut self, event: &BakeEvent) {
        fn real<'a>(answers: &'a mut Answers, token: &Token) -> Option<&'a mut Real> {
            answers.children.get_mut(token).map(|(_, real)| real)
        }
        match event {
            BakeEvent::Started { token, .. } => {
                if let Some(real) = real(self, token) {
                    real.replied = true;
                }
            }
            BakeEvent::NotStarted { token, .. } => {
                if let Some(real) = real(self, token) {
                    (real.replied, real.refused) = (true, true);
                }
            }
            BakeEvent::Exited { token, .. } => {
                if let Some(real) = real(self, token) {
                    real.exited = true;
                }
            }
            BakeEvent::Rebaked { token, outcome } => {
                if let Some(acted) = self.discards.remove(token) {
                    if *outcome == Rebaked::Done {
                        self.unclean.remove(&acted);
                    }
                }
            }
            _ => {}
        }
    }
}

fn bake_event(answers: &Answers, choice: u8, pick: u32) -> BakeEvent {
    let child = token(&answers.running(), pick);
    let real = answers.children.get(&child).map(|(_, real)| *real).unwrap_or_default();
    let discards: Vec<Token> = answers.discards.keys().copied().collect();
    match choice % 10 {
        0 => BakeEvent::Held { held: (0..2).filter(|n| pick >> n & 1 == 1).map(holding).collect(), leaving: pick % 11 == 0 },
        1 | 2 => BakeEvent::Missing(order(pick, u64::from(pick / 2 % 2))),
        3 | 4 if !real.replied && (choice % 10 == 3 || real.exited) => BakeEvent::Started { token: child, pid: PID + pick % 5 },
        4 if !real.replied => BakeEvent::NotStarted { token: child, why: "Couldn’t start the background bake: Access is denied.".into() },
        3..=5 => BakeEvent::Exited { token: child, exit: Exit { code: Some(0) } },
        6 => BakeEvent::Damaged { chain: chain(pick, 0), part: part(pick / 2) },
        7 => BakeEvent::Rebaked { token: token(&discards, pick), outcome: [Rebaked::Done, Rebaked::Held("readers present".into()), Rebaked::Failed("Access is denied.".into())][pick as usize / 3 % 3].clone() },
        8 => BakeEvent::Retry(order(pick, u64::from(pick / 2 % 2))),
        _ => BakeEvent::Tick([0.5, 2.0, STOP_SECONDS][pick as usize % 3]),
    }
}

fn holds(bakes: &Bakes, answers: &Answers) {
    let awaited = bakes.awaiting();
    for (token, launch) in bakes.launches() {
        if launch.child.token().is_some() {
            assert!(awaited.contains(&token), "{token:?} may still run but is not awaited, so nothing could stop it: {bakes:?}");
        }
        if matches!(launch.child, Child::Running { .. } | Child::Starting { .. }) {
            assert!(bakes.wants(&launch.order.chain), "{token:?} runs for a chain nothing wants: {bakes:?}");
        }
        assert_ne!(launch.child, Child::Gone, "a gone child is still listed");
        let live = bakes.launches().filter(|(_, other)| other.order.chain == launch.order.chain && other.child.live()).count();
        assert!(live <= 1, "{live} live launches on one chain, so which one plans its data is not known: {bakes:?}");
    }
    let mut acting = BTreeSet::new();
    for chain in answers.actors() {
        assert!(acting.insert(chain), "two actors on one chain (a child from its spawn until its exit is reported, a discard from its dispatch until it answers): {chain:?} in {bakes:?}");
    }
}

fn answer_everything(bakes: &mut Bakes, answers: &mut Answers) {
    for _ in 0..4 {
        for token in answers.running() {
            let real = answers.children[&token].1;
            if !real.replied {
                record(bakes, BakeEvent::Started { token, pid: PID }, answers);
            }
            if !real.exited {
                record(bakes, BakeEvent::Exited { token, exit: Exit { code: None } }, answers);
            }
        }
        for token in answers.discards.keys().copied().collect::<Vec<_>>() {
            record(bakes, BakeEvent::Rebaked { token, outcome: Rebaked::Done }, answers);
        }
    }
}

fn record(bakes: &mut Bakes, event: BakeEvent, answers: &mut Answers) -> Outcome<BakeEffect> {
    let before = bakes.clone();
    let awaited = bakes.awaiting();
    let shown = format!("{event:?}");
    let (applied_start, applied_refuse) = match &event {
        BakeEvent::Started { token, .. } => (Some(*token), None),
        BakeEvent::NotStarted { token, .. } => (None, Some(*token)),
        _ => (None, None),
    };
    let reply = crate::machine::Event::reply(&event);
    let rebuilt = matches!(event, BakeEvent::Rebaked { .. });
    answers.saw(&event);
    let outcome = bakes.step(event);
    if let (Some(token), false) = (reply, rebuilt) {
        if !awaited.contains(&token) {
            assert_eq!(outcome, Outcome::Ignored(Ignored::Stale), "{shown} answered nothing awaited");
        }
    }
    if !outcome.applied() {
        assert_eq!(*bakes, before, "the ignored {shown} changed the bakes");
        return outcome;
    }
    if let Some(token) = applied_start {
        answers.started.insert(token);
    }
    if let Some(token) = applied_refuse {
        assert!(!answers.started.contains(&token), "{token:?} was refused after it started");
        answers.refused.insert(token);
    }
    for effect in outcome.clone().effects() {
        match effect {
            BakeEffect::Spawn { token, order } => {
                assert!(answers.spawned.insert(token), "{token:?} was spawned twice");
                assert!(bakes.wants(&order.chain), "a spawn for a chain nothing wants");
                assert!(!answers.unclean.iter().any(|(chain, _)| *chain == order.chain), "a bake was launched on {:?}, whose discarded part has not been removed cleanly", order.chain);
                answers.children.insert(token, (order.chain, Real::default()));
            }
            BakeEffect::Stop { token } => {
                assert!(answers.started.contains(&token), "{token:?} was stopped before it started");
                assert!(!answers.refused.contains(&token), "{token:?} was stopped after it was refused");
                assert!(answers.stopped.insert(token), "{token:?} was stopped twice");
            }
            BakeEffect::Rebake { token, chain, part } => {
                answers.discards.insert(token, (chain.clone(), part.clone()));
                answers.unclean.insert((chain, part));
            }
            BakeEffect::Tell { .. } => {}
        }
    }
    outcome
}

#[test]
fn bakes_answer_every_spawn_once_stop_only_what_started_and_close_to_nothing() {
    let kinds = RefCell::new(BTreeSet::new());
    crate::check::run(512, 0xbac0_0002, vec((any::<u8>(), any::<u32>()), 0..64), |ops| {
        let mut bakes = Bakes::default();
        let mut answers = Answers::default();
        for (choice, pick) in ops {
            let event = bake_event(&answers, choice, pick);
            kinds.borrow_mut().insert(event.kind());
            record(&mut bakes, event, &mut answers);
            holds(&bakes, &answers);
            let mut closed = bakes.clone();
            let mut after = answers.clone();
            record(&mut closed, BakeEvent::Held { held: BTreeSet::new(), leaving: false }, &mut after);
            answer_everything(&mut closed, &mut after);
            holds(&closed, &after);
            assert!(closed.awaiting().is_empty() && closed.rebuilding().is_empty(), "after closing everything something is still awaited: {closed:?}");
            assert_eq!(closed.launches().count(), 0, "after closing everything a launch is still held: {closed:?}");
            assert!(!closed.in_flight(), "and nothing holds the app open");
            for token in &after.spawned {
                let answered = [after.refused.contains(token), after.stopped.contains(token), after.started.contains(token) && !after.stopped.contains(token)];
                assert_eq!(answered.iter().filter(|yes| **yes).count(), 1, "{token:?} was answered {answered:?}: exactly one of not started, stopped, or started and ended by itself");
            }
        }
        Ok(())
    });
    let kinds = kinds.into_inner();
    assert_eq!(kinds.len(), 9, "every kind of event was tried: {kinds:?}");
}

fn spawned(effects: &[AppEffect]) -> Vec<(Token, Order)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::Bake(BakeEffect::Spawn { token, order }) => Some((*token, order.clone())),
            _ => None,
        })
        .collect()
}

fn stopped(effects: &[AppEffect]) -> Vec<Token> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::Bake(BakeEffect::Stop { token }) => Some(*token),
            _ => None,
        })
        .collect()
}

fn opened(app: &mut App, path: &str, revision: &str) -> Role {
    let effects = app.step(AppEvent::Load(path.into())).effects();
    let Some((role, token)) = effects.iter().find_map(|effect| match effect {
        AppEffect::Campaign(role, crate::session::CampaignEffect::Open { token, .. }) => Some((*role, *token)),
        _ => None,
    }) else {
        panic!("{path} did not open: {effects:?}")
    };
    let recording = crate::session::Recording { id: RecordingId("one campaign".into()), revision: revision.into(), ..super::session::recording(&PathBuf::from(path), 2) };
    assert!(app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording })).applied());
    role
}

fn app() -> App {
    super::app::started(crate::settings::PathSyntax::Unix, crate::settings::Folders::default()).0
}

fn missing(app: &mut App, role: Role, revision: &str) -> Vec<AppEffect> {
    app.step(AppEvent::Missing { role, revision: revision.into(), branch: 1, from: Some(120), wants: Wants::default() }).effects()
}

#[test]
fn f14_a_bake_that_exits_before_its_spawn_reply_keeps_its_exit_status() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(token, _)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!("no bake was asked for") };
    assert!(app.step(AppEvent::Bake(BakeEvent::Exited { token, exit: Exit { code: Some(3) } })).applied(), "the exit is kept although the spawn reply has not come");
    assert!(app.step(AppEvent::Bake(BakeEvent::Started { token, pid: PID })).applied());
    let launch = app.bakes().launches().next().map(|(_, launch)| launch.child.clone());
    assert_eq!(launch, Some(Child::Ended { pid: PID, exit: Exit { code: Some(3) } }), "the child ended with its status, it is not running");
    assert!(!app.bakes().running() && app.bakes().awaiting().is_empty(), "nothing waits on it and no frame is kept for it");
    assert!(spawned(&missing(&mut app, role, "a1")).is_empty(), "and a bake that ended is not started again while the campaign stays open");
}

#[test]
fn f15_reopening_rejects_the_old_spawn_reply_and_keeps_the_new_bake() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(old, _)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!() };
    app.step(AppEvent::Campaign(role, CampaignEvent::Close));
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    assert!(spawned(&missing(&mut app, role, "a1")).is_empty(), "the reopened chain waits for the old launch to end");
    let late = app.step(AppEvent::Bake(BakeEvent::Started { token: old, pid: 1111 })).effects();
    assert_eq!(stopped(&late), vec![old], "the old launch's child is stopped by its own token");
    assert!(app.step(AppEvent::Bake(BakeEvent::Exited { token: old, exit: Exit { code: None } })).applied());
    assert_eq!(app.bakes().launches().count(), 0, "the old child is forgotten once gone");
    let [(new, _)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!("reopening asks for a new bake once the old one has gone") };
    assert_ne!(old, new);
    assert!(app.step(AppEvent::Bake(BakeEvent::Started { token: new, pid: 2222 })).effects().is_empty(), "the new child is kept");
    let running: Vec<(Token, Child)> = app.bakes().launches().map(|(token, launch)| (token, launch.child.clone())).collect();
    assert!(running.contains(&(new, Child::Running { token: new, pid: 2222 })), "{running:?}");
    assert_eq!(app.step(AppEvent::Bake(BakeEvent::Started { token: old, pid: 1111 })), Outcome::Ignored(Ignored::Stale), "a reply to a forgotten launch is stale");
}

#[test]
fn f16_two_open_revisions_of_one_campaign_prepare_their_own_missing_data() {
    let mut app = app();
    let older = opened(&mut app, "/r/older.battleplan", "old");
    let newer = opened(&mut app, "/r/newer.battleplan", "new");
    assert_ne!(older, newer);
    let [(_, ref first)] = spawned(&missing(&mut app, older, "old"))[..] else { panic!() };
    let [(_, ref second)] = spawned(&missing(&mut app, newer, "new"))[..] else { panic!("the newer revision's bake was suppressed by the older one's") };
    assert_eq!((first.chain.revision.as_str(), first.path.as_path()), ("old", PathBuf::from("/r/older.battleplan").as_path()));
    assert_eq!((second.chain.revision.as_str(), second.path.as_path()), ("new", PathBuf::from("/r/newer.battleplan").as_path()), "the requesting reader's revision and file are baked");
    assert_eq!(app.step(AppEvent::Missing { role: newer, revision: "old".into(), branch: 1, from: None, wants: Wants::default() }), Outcome::Ignored(Ignored::NotNow), "a report naming another revision than the role holds is not acted on");
}

pub fn place_saved(app: &mut crate::app::App, effects: &[AppEffect]) {
    for effect in effects {
        if let AppEffect::Notes(crate::document::SaveEffect::Write { token, .. }) = effect {
            app.step(AppEvent::NotesWrite(crate::document::SaveEvent::Written(*token)));
        }
    }
}

#[test]
fn r6_leaving_stops_a_bake_whose_spawn_reply_is_pending_and_waits_for_it() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(token, _)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!() };
    let leave = app.step(AppEvent::Leave(Leave::Close)).effects();
    assert!(!leave.contains(&AppEffect::Exit), "the app does not leave while its child may run: {leave:?}");
    place_saved(&mut app, &leave);
    assert_eq!(app.leaving().kind(), "finishing");
    let started = app.step(AppEvent::Bake(BakeEvent::Started { token, pid: PID })).effects();
    assert_eq!(stopped(&started), vec![token], "the child whose reply came after leaving began is stopped");
    assert!(!started.contains(&AppEffect::Exit));
    let gone = app.step(AppEvent::Bake(BakeEvent::Exited { token, exit: Exit { code: None } })).effects();
    assert!(gone.contains(&AppEffect::Exit), "once it is gone the app leaves: {gone:?}");
}

#[test]
fn leaving_names_a_child_that_will_not_go_and_leaves_without_it() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(token, _)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!() };
    app.step(AppEvent::Bake(BakeEvent::Started { token, pid: PID }));
    let leave = app.step(AppEvent::Leave(Leave::Close)).effects();
    assert_eq!(stopped(&leave), vec![token]);
    place_saved(&mut app, &leave);
    assert!(app.prompt().is_some_and(|prompt| prompt.detail.contains("background bake")), "the finishing prompt says what it waits for: {:?}", app.prompt());
    assert!(!app.step(AppEvent::Tick(STOP_SECONDS / 2.0)).effects().contains(&AppEffect::Exit));
    let out = app.step(AppEvent::Tick(STOP_SECONDS)).effects();
    assert!(out.contains(&AppEffect::Exit), "the wait is bounded: {out:?}");
    let text = crate::bake::stuck(PID);
    assert!(app.notices().shown().iter().any(|notice| notice.text == text), "and the child that would not go is named: {:?}", app.notices().shown());
    assert_eq!(app.bakes().awaiting(), vec![token], "its exit is still accepted");
}

#[test]
fn the_closing_deadline_counts_from_the_request_and_an_abandoned_spawn_times_out() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(token, _)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!() };
    let leave = app.step(AppEvent::Leave(Leave::Close)).effects();
    assert!(!leave.contains(&AppEffect::Exit));
    place_saved(&mut app, &leave);
    assert!(!app.step(AppEvent::Tick(STOP_SECONDS / 2.0)).effects().contains(&AppEffect::Exit), "an abandoned spawn is waited for a while");
    let out = app.step(AppEvent::Tick(STOP_SECONDS)).effects();
    assert!(out.contains(&AppEffect::Exit), "a spawn that never answers holds the ending only until its timeout: {out:?}");
    assert!(app.notices().shown().iter().any(|notice| notice.text == crate::bake::unanswered()), "and it is named: {:?}", app.notices().shown());
    assert_eq!(stopped(&app.step(AppEvent::Bake(BakeEvent::Started { token, pid: PID })).effects()), vec![token], "a child that starts after all is stopped");

    let mut app = self::app();
    let mut changed = app.settings().value().clone();
    changed.sidebar.shown = !changed.sidebar.shown;
    assert!(app.step(AppEvent::Settings(changed)).applied());
    assert!(!app.step(AppEvent::Leave(Leave::Close)).effects().contains(&AppEffect::Exit), "a save in flight is waited for");
    assert_eq!(app.leaving().kind(), "finishing");
    assert!(!app.step(AppEvent::Tick(crate::leaving::FINISH_SECONDS / 2.0)).effects().contains(&AppEffect::Exit));
    assert!(!app.step(AppEvent::Leave(Leave::Close)).effects().contains(&AppEffect::Exit), "a second close does not restart the bound");
    let out = app.step(AppEvent::Tick(crate::leaving::FINISH_SECONDS / 2.0)).effects();
    assert!(out.contains(&AppEffect::Exit), "the bound counts from the close request: {out:?}");
    let crate::leaving::Leaving::Going { unfinished, .. } = app.leaving() else { panic!("{:?}", app.leaving()) };
    assert_eq!(unfinished.unfinished(), "the save of the settings", "the save still outstanding is named");
}

#[test]
fn r10_reopening_an_incomplete_campaign_restarts_its_bake() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(first, _)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!() };
    app.step(AppEvent::Bake(BakeEvent::Started { token: first, pid: 1111 }));
    let close = app.step(AppEvent::Campaign(role, CampaignEvent::Close)).effects();
    assert_eq!(stopped(&close), vec![first], "closing the campaign stops its child");
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    assert!(spawned(&missing(&mut app, role, "a1")).is_empty(), "the reopened chain waits while its old child is stopping");
    app.step(AppEvent::Bake(BakeEvent::Exited { token: first, exit: Exit { code: None } }));
    let [(again, _)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!("reopening restarts the bake once the old child has gone") };
    assert_ne!(again, first);
}

#[test]
fn a_changed_join_choice_stops_the_bake_made_under_the_old_one() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(token, ref order)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!() };
    assert!(order.chain.joins.is_empty());
    app.step(AppEvent::Bake(BakeEvent::Started { token, pid: PID }));
    let chosen = app.step(AppEvent::ChooseJoin { role, segment: "s1".into(), parent: Some("p1".into()) }).effects();
    assert_eq!(stopped(&chosen), vec![token], "the child baking under the old parent is stopped: {chosen:?}");
}

#[test]
fn a_held_damaged_unit_is_retried_and_then_named() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let part = part(0);
    let rebake = |effects: Vec<AppEffect>| {
        effects.into_iter().find_map(|effect| match effect {
            AppEffect::Bake(BakeEffect::Rebake { token, .. }) => Some(token),
            _ => None,
        })
    };
    let mut token = rebake(app.step(AppEvent::Damaged { role, revision: "a1".into(), branch: 1, part: part.clone() }).effects()).expect("a damaged part is rebuilt");
    assert_eq!(app.step(AppEvent::Damaged { role, revision: "a1".into(), branch: 1, part }), Outcome::Ignored(Ignored::Unchanged), "a part already being rebuilt is not asked again");
    for wait in [1.0, 2.0, 4.0, 8.0, 16.0] {
        app.step(AppEvent::Bake(BakeEvent::Rebaked { token, outcome: Rebaked::Held("readers present".into()) }));
        assert_eq!(app.bakes().wake(), Some(wait), "the next try waits {wait} seconds");
        assert!(rebake(app.step(AppEvent::Tick(wait - 0.25)).effects()).is_none(), "not before its time");
        assert!(spawned(&missing(&mut app, role, "a1")).is_empty(), "no bake is launched over a unit not yet discarded");
        token = rebake(app.step(AppEvent::Tick(0.25)).effects()).expect("then it is tried again");
    }
    app.step(AppEvent::Bake(BakeEvent::Rebaked { token, outcome: Rebaked::Held("readers present".into()) }));
    assert!(app.bakes().rebuilds().is_empty() && app.bakes().wake().is_none(), "after {BUSY_TRIES} tries nothing waits");
    let named = app.notices().shown().iter().find(|notice| notice.text.contains(STILL_HELD)).map(|notice| notice.text.clone()).unwrap_or_default();
    assert!(named.contains(&format!("after {BUSY_TRIES} tries over 31 seconds (readers present)")), "the failure is named with its bound: {named}");
}

#[test]
fn closing_the_campaign_drops_its_waiting_retry() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let effects = app.step(AppEvent::Damaged { role, revision: "a1".into(), branch: 1, part: part(0) }).effects();
    let Some(AppEffect::Bake(BakeEffect::Rebake { token, .. })) = effects.first().cloned() else { panic!() };
    app.step(AppEvent::Bake(BakeEvent::Rebaked { token, outcome: Rebaked::Held("readers present".into()) }));
    app.step(AppEvent::Campaign(role, CampaignEvent::Close));
    assert!(app.bakes().rebuilds().is_empty(), "a retry for a campaign no longer open is dropped");
    assert!(!app.step(AppEvent::Tick(60.0)).effects().iter().any(|effect| matches!(effect, AppEffect::Bake(_))), "and nothing is tried again");
}

#[test]
fn a_leaving_that_is_cancelled_bakes_again_when_data_is_still_missing() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(token, _)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!() };
    app.step(AppEvent::Bake(BakeEvent::Started { token, pid: PID }));
    app.step(AppEvent::Leave(Leave::Close));
    app.step(AppEvent::Leaving(LeavingEvent::Stay));
    assert_eq!(app.leaving().kind(), "staying");
    assert!(spawned(&missing(&mut app, role, "a1")).is_empty(), "the stopping child's chain waits for it to go");
    app.step(AppEvent::Bake(BakeEvent::Exited { token, exit: Exit { code: None } }));
    assert!(spawned(&missing(&mut app, role, "a1")).len() == 1, "the stopped child's chain is baked again on the next report");
}

fn rebake_of(effects: &[AppEffect]) -> Option<Token> {
    effects.iter().find_map(|effect| match effect {
        AppEffect::Bake(BakeEffect::Rebake { token, .. }) => Some(*token),
        _ => None,
    })
}

fn damaged(app: &mut App, role: Role, revision: &str) -> Vec<AppEffect> {
    app.step(AppEvent::Damaged { role, revision: revision.into(), branch: 1, part: part(0) }).effects()
}

#[test]
fn a_reopened_chain_finishes_after_its_previous_baker_releases_the_writer() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(old, _)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!() };
    app.step(AppEvent::Campaign(role, CampaignEvent::Close));
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    assert!(spawned(&missing(&mut app, role, "a1")).is_empty(), "no second baker starts while the first may still be starting");
    assert_eq!(stopped(&app.step(AppEvent::Bake(BakeEvent::Started { token: old, pid: 1111 })).effects()), vec![old]);
    assert!(spawned(&missing(&mut app, role, "a1")).is_empty(), "nor while it is stopping and may hold the writer");
    let in_flight = app.bakes().launches().filter(|(_, launch)| launch.child.in_flight()).count();
    assert_eq!(in_flight, 1, "one child for the chain at a time");
    app.step(AppEvent::Bake(BakeEvent::Exited { token: old, exit: Exit { code: None } }));
    let [(new, _)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!("the chain bakes once its previous baker has gone") };
    app.step(AppEvent::Bake(BakeEvent::Started { token: new, pid: 2222 }));
    app.step(AppEvent::Bake(BakeEvent::Exited { token: new, exit: Exit { code: Some(0) } }));
    let ended: Vec<Child> = app.bakes().launches().map(|(_, launch)| launch.child.clone()).collect();
    assert_eq!(ended, vec![Child::Ended { pid: 2222, exit: Exit { code: Some(0) } }], "the replacement finished on its own, with the writer to itself");
}

#[test]
fn a_signalled_bake_reports_its_terminal_failure() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(token, _)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!() };
    app.step(AppEvent::Bake(BakeEvent::Started { token, pid: PID }));
    assert!(app.step(AppEvent::Bake(BakeEvent::Exited { token, exit: Exit { code: None } })).applied());
    let launch = app.bakes().launches().next().map(|(_, launch)| launch.child.clone());
    assert_eq!(launch, Some(Child::Ended { pid: PID, exit: Exit { code: None } }), "the end is kept, not cleared");
    let named: Vec<String> = app.notices().shown().iter().map(|notice| notice.text.clone()).filter(|text| text.contains(crate::bake::SIGNALLED)).collect();
    assert!(named.len() == 1 && named[0].contains(&PID.to_string()), "an end without an exit status is named as unexpected: {:?}", app.notices().shown());
}

#[test]
fn a_damage_report_during_a_running_bake_waits_for_it_and_then_discards() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(child, _)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!() };
    app.step(AppEvent::Bake(BakeEvent::Started { token: child, pid: PID }));
    let effects = damaged(&mut app, role, "a1");
    assert_eq!(stopped(&effects), vec![child], "the running child is asked to stop: it would call the damaged unit present");
    assert!(rebake_of(&effects).is_none(), "nothing is discarded beside a running bake: {effects:?}");
    assert!(spawned(&missing(&mut app, role, "a1")).is_empty());
    let exited = app.step(AppEvent::Bake(BakeEvent::Exited { token: child, exit: Exit { code: None } })).effects();
    let discard = rebake_of(&exited).expect("the discard runs once the child has gone");
    assert!(spawned(&missing(&mut app, role, "a1")).is_empty(), "no bake is launched while the discard runs");
    app.step(AppEvent::Bake(BakeEvent::Rebaked { token: discard, outcome: Rebaked::Done }));
    assert_eq!(spawned(&missing(&mut app, role, "a1")).len(), 1, "the ordinary bake follows the discard");
    let starting = app.bakes().launches().find(|(_, launch)| matches!(launch.child, Child::Starting { .. })).map(|(token, _)| token).expect("a starting child");
    let effects = damaged(&mut app, role, "a1");
    assert!(stopped(&effects).is_empty() && rebake_of(&effects).is_none(), "a child not yet started is abandoned, and nothing is discarded yet: {effects:?}");
    assert_eq!(stopped(&app.step(AppEvent::Bake(BakeEvent::Started { token: starting, pid: PID })).effects()), vec![starting]);
    assert!(rebake_of(&app.step(AppEvent::Bake(BakeEvent::Exited { token: starting, exit: Exit { code: None } })).effects()).is_some(), "and the discard runs when it has gone");
}

#[test]
fn repairing_a_damaged_unit_discards_the_variant_that_failed_and_the_bake_child_rewrites_it() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(child, _)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!() };
    app.step(AppEvent::Bake(BakeEvent::Started { token: child, pid: PID }));
    app.step(AppEvent::Bake(BakeEvent::Exited { token: child, exit: Exit { code: Some(0) } }));
    assert!(spawned(&missing(&mut app, role, "a1")).is_empty(), "an ended bake is not started again by itself");
    let effects = damaged(&mut app, role, "a1");
    let [AppEffect::Bake(BakeEffect::Rebake { token, ref chain, ref part })] = effects[..] else { panic!("the damaged unit is discarded at once: {effects:?}") };
    assert_eq!((app.holders(chain).collect::<Vec<_>>(), chain.branch, part.clone()), (vec![role], 1, super::bake::part(0)), "for the chain the reader holds");
    assert!(spawned(&missing(&mut app, role, "a1")).is_empty(), "no bake while the discard runs");
    app.step(AppEvent::Bake(BakeEvent::Rebaked { token, outcome: Rebaked::Done }));
    let [(again, ref order)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!("once the unit is gone the ordinary bake writes it again") };
    assert_ne!(again, child);
    assert_eq!((order.chain.revision.as_str(), order.path.as_path()), ("a1", std::path::Path::new("/r/a.battleplan")));
}

#[test]
fn a_held_units_retry_waits_for_a_child_that_came_back_and_discards_after_it_exits() {
    let rebakes = |outcome: Outcome<BakeEffect>| outcome.effects().into_iter().filter_map(|effect| match effect { BakeEffect::Rebake { token, .. } => Some(token), _ => None }).collect::<Vec<Token>>();
    let mut bakes = Bakes::default();
    let held = || BakeEvent::Held { held: BTreeSet::from([holding(0)]), leaving: false };
    bakes.step(held());
    let [BakeEffect::Spawn { token: child, .. }] = bakes.step(BakeEvent::Missing(order(0, 0))).effects()[..] else { panic!() };
    bakes.step(BakeEvent::Held { held: BTreeSet::new(), leaving: false });
    bakes.step(held());
    bakes.step(BakeEvent::Tick(STOP_SECONDS));
    assert_eq!(bakes.launches().map(|(_, launch)| launch.child.kind()).collect::<Vec<_>>(), ["unanswered"], "a child whose spawn reply never came may still start");
    let mut asked = rebakes(bakes.step(BakeEvent::Damaged { chain: chain(0, 0), part: part(0) }));
    if let [discard] = asked[..] {
        bakes.step(BakeEvent::Rebaked { token: discard, outcome: Rebaked::Held("readers present".into()) });
        asked.clear();
    }
    assert!(asked.is_empty());
    let started = bakes.step(BakeEvent::Started { token: child, pid: PID }).effects();
    assert!(started.contains(&BakeEffect::Stop { token: child }), "the late child is stopped: {started:?}");
    for _ in 0..4 {
        assert!(rebakes(bakes.step(BakeEvent::Tick(1.0))).is_empty(), "no discard while the child is stopping: {bakes:?}");
    }
    let tries = bakes.rebuilds()[0].tries;
    let exited = rebakes(bakes.step(BakeEvent::Exited { token: child, exit: Exit { code: None } }));
    assert_eq!(exited.len(), 1, "the discard runs once the child has gone: {bakes:?}");
    assert_eq!(bakes.rebuilds()[0].tries, tries, "waiting spent no try");
}

#[test]
fn reopening_waits_for_a_discard_already_on_the_pool() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let discard = rebake_of(&damaged(&mut app, role, "a1")).expect("a damaged part is discarded");
    app.step(AppEvent::Campaign(role, CampaignEvent::Close));
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    assert!(spawned(&missing(&mut app, role, "a1")).is_empty(), "no bake while the first discard may still be removing files");
    app.step(AppEvent::Bake(BakeEvent::Rebaked { token: discard, outcome: Rebaked::Done }));
    assert_eq!(spawned(&missing(&mut app, role, "a1")).len(), 1, "once the discard answers, the chain bakes");
}

#[test]
fn a_waiting_discard_cannot_use_a_recycled_role() {
    let mut app = app();
    let first = opened(&mut app, "/r/a.battleplan", "a1");
    let copy = opened(&mut app, "/r/copy.battleplan", "a1");
    let [(child, _)] = spawned(&missing(&mut app, first, "a1"))[..] else { panic!() };
    app.step(AppEvent::Bake(BakeEvent::Started { token: child, pid: PID }));
    assert!(rebake_of(&damaged(&mut app, first, "a1")).is_none(), "the discard waits for the running child");
    app.step(AppEvent::Campaign(first, CampaignEvent::Close));
    let other = opened(&mut app, "/r/other.battleplan", "b1");
    assert_eq!(other, first, "the closed role is given to the next recording");
    let exited = app.step(AppEvent::Bake(BakeEvent::Exited { token: child, exit: Exit { code: None } })).effects();
    let reached = exited.iter().find_map(|effect| match effect {
        AppEffect::Bake(BakeEffect::Rebake { chain, .. }) => app.holders(chain).next(),
        _ => None,
    });
    let revision = |role: Role| match app.campaigns().slot(role).map(crate::session::Slot::state) {
        Some(crate::session::Campaign::Open { recording, .. }) => recording.revision.clone(),
        _ => String::new(),
    };
    let reached = reached.expect("the discard runs once the child has gone");
    assert_eq!(revision(reached), "a1", "the discard reaches a reader that holds the damaged chain");
    assert_eq!(reached, copy);
}

#[test]
fn a_stuck_child_blocks_a_replacement_until_its_exit() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(token, _)] = spawned(&missing(&mut app, role, "a1"))[..] else { panic!() };
    app.step(AppEvent::Bake(BakeEvent::Started { token, pid: PID }));
    assert_eq!(stopped(&app.step(AppEvent::Campaign(role, CampaignEvent::Close)).effects()), vec![token]);
    app.step(AppEvent::Tick(STOP_SECONDS));
    assert_eq!(app.bakes().launches().map(|(_, launch)| launch.child.kind()).collect::<Vec<_>>(), ["stuck"]);
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    assert!(spawned(&missing(&mut app, role, "a1")).is_empty(), "a child that did not stop may still hold a unit");
    assert!(rebake_of(&damaged(&mut app, role, "a1")).is_none(), "nor is anything discarded beside it");
    let exited = app.step(AppEvent::Bake(BakeEvent::Exited { token, exit: Exit { code: None } })).effects();
    let discard = rebake_of(&exited).expect("its exit frees the chain for the discard");
    app.step(AppEvent::Bake(BakeEvent::Rebaked { token: discard, outcome: Rebaked::Done }));
    assert_eq!(spawned(&missing(&mut app, role, "a1")).len(), 1, "and then for the bake");
}

#[test]
fn an_exhausted_partial_discard_cannot_launch_a_bake() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let discard = rebake_of(&damaged(&mut app, role, "a1")).expect("a damaged part is discarded");
    app.step(AppEvent::Bake(BakeEvent::Rebaked { token: discard, outcome: Rebaked::Failed("Access is denied.".into()) }));
    assert!(spawned(&missing(&mut app, role, "a1")).is_empty(), "a part that failed to be discarded may be half removed");
    let mut token = rebake_of(&damaged(&mut app, role, "a1")).expect("a later damage report discards it again");
    for wait in [1.0, 2.0, 4.0, 8.0, 16.0] {
        app.step(AppEvent::Bake(BakeEvent::Rebaked { token, outcome: Rebaked::Held("readers present".into()) }));
        token = rebake_of(&app.step(AppEvent::Tick(wait)).effects()).expect("retried");
    }
    app.step(AppEvent::Bake(BakeEvent::Rebaked { token, outcome: Rebaked::Held("readers present".into()) }));
    assert!(app.bakes().rebuilds().is_empty(), "the bounded retries ended");
    assert!(spawned(&missing(&mut app, role, "a1")).is_empty(), "an exhausted discard leaves the part unclean");
    let token = rebake_of(&damaged(&mut app, role, "a1")).expect("another damage report discards it again");
    app.step(AppEvent::Bake(BakeEvent::Rebaked { token, outcome: Rebaked::Done }));
    assert_eq!(spawned(&missing(&mut app, role, "a1")).len(), 1, "a discard that succeeds makes the chain clean");
}

fn missing_wanting(app: &mut App, role: Role, wants: Wants) -> Vec<AppEffect> {
    app.step(AppEvent::Missing { role, revision: "a1".into(), branch: 1, from: Some(120), wants }).effects()
}

fn host() -> Wants {
    Wants { first: vec![HOST.to_owned()], also: BTreeSet::from([HOST.to_owned()]) }
}

fn chain_of(app: &App) -> Chain {
    app.bakes().launches().next().map(|(_, launch)| launch.order.chain.clone()).expect("a launch names the chain")
}

#[test]
fn a_bake_order_carries_the_instances_the_pages_place_with_the_shown_page_first() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let wants = Wants { first: vec![FACTORIES.to_owned(), HOST.to_owned()], also: BTreeSet::from([HOST.to_owned(), FIGHTERS.to_owned()]) };
    let [(_, ref order)] = spawned(&missing_wanting(&mut app, role, wants.clone()))[..] else { panic!("no bake was asked for") };
    assert_eq!(order.wants, wants, "the order hands the bake the instances the pages place, the shown page's first");
}

#[test]
fn a_view_placed_after_a_bake_ended_starts_a_bake_of_its_instance_when_the_chain_is_free() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(first, _)] = spawned(&missing_wanting(&mut app, role, Wants::default()))[..] else { panic!() };
    app.step(AppEvent::Bake(BakeEvent::Started { token: first, pid: PID }));
    app.step(AppEvent::Bake(BakeEvent::Exited { token: first, exit: Exit { code: Some(0) } }));
    assert!(spawned(&missing_wanting(&mut app, role, Wants { first: vec![FACTORIES.to_owned()], also: BTreeSet::new() })).is_empty(), "an ended bake that planned every wanted instance is not started again");
    let chain = chain_of(&app);
    assert_eq!(app.bakes().waits(&chain, |wants| wants.also.contains(HOST)).as_deref(), Some(UNASKED), "an instance the ended bake never planned waits, and says for what");
    let [(again, ref order)] = spawned(&missing_wanting(&mut app, role, host()))[..] else { panic!("a placed instance no bake planned starts a bake of it") };
    assert_ne!(again, first);
    assert_eq!(order.wants, host(), "the new bake is asked for the placed instance");
    assert_eq!(app.bakes().launches().map(|(token, _)| token).collect::<Vec<_>>(), vec![again], "the ended launch is replaced, so one launch says what the chain's bake plans");
    assert_eq!(app.bakes().waits(&chain, |wants| wants.also.contains(HOST)), None, "once a bake plans it, nothing is said beside its progress");
}

#[test]
fn a_view_placed_during_a_bake_waits_for_it_and_never_starts_a_second_beside_it() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(running, _)] = spawned(&missing_wanting(&mut app, role, Wants::default()))[..] else { panic!() };
    app.step(AppEvent::Bake(BakeEvent::Started { token: running, pid: PID }));
    assert_eq!(app.step(AppEvent::Missing { role, revision: "a1".into(), branch: 1, from: None, wants: host() }), Outcome::Ignored(Ignored::NotNow), "no second bake runs beside the first on one chain");
    let chain = chain_of(&app);
    assert_eq!(app.bakes().waits(&chain, |wants| wants.also.contains(HOST)).as_deref(), Some(QUEUED));
    assert_eq!(app.bakes().waits(&chain, |_| true), None, "an instance the running bake plans says nothing beside its progress");
    app.step(AppEvent::Bake(BakeEvent::Exited { token: running, exit: Exit { code: Some(0) } }));
    let [(next, ref order)] = spawned(&missing_wanting(&mut app, role, host()))[..] else { panic!("the placed instance is baked once the running bake has ended") };
    assert_ne!(next, running);
    assert!(order.wants.also.contains(HOST));
}

#[test]
fn an_instance_no_bake_will_produce_is_named() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(token, _)] = spawned(&missing_wanting(&mut app, role, Wants::default()))[..] else { panic!() };
    let blocked = "Couldn’t start the background bake: Access is denied.";
    app.step(AppEvent::Bake(BakeEvent::NotStarted { token, why: blocked.into() }));
    let chain = chain_of(&app);
    assert_eq!(app.bakes().waits(&chain, |_| true).as_deref(), Some(blocked), "a refused bake names why nothing will be baked, even for what it planned");
    assert!(spawned(&missing_wanting(&mut app, role, host())).is_empty(), "a refused bake is not tried again by placing a view");

    let mut app = self::app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let discard = rebake_of(&damaged(&mut app, role, "a1")).expect("a damaged part is discarded");
    let chain = Chain { revision: "a1".into(), branch: 1, joins: BTreeMap::new() };
    assert_eq!(app.bakes().waits(&chain, |_| false).as_deref(), Some(REBUILDING));
    app.step(AppEvent::Bake(BakeEvent::Rebaked { token: discard, outcome: Rebaked::Failed("Access is denied.".into()) }));
    let named = app.bakes().waits(&chain, |_| false).unwrap_or_default();
    assert!(named.starts_with("Not baked while a damaged part") && named.contains("Access is denied."), "an unclean chain is never baked, and says so: {named}");
}

#[test]
fn retrying_a_refused_bake_starts_it_again_when_the_chain_is_free() {
    let mut app = app();
    let role = opened(&mut app, "/r/a.battleplan", "a1");
    let [(first, _)] = spawned(&missing_wanting(&mut app, role, Wants::default()))[..] else { panic!() };
    let blocked = "Couldn’t start the background bake: Access is denied.";
    app.step(AppEvent::Bake(BakeEvent::NotStarted { token: first, why: blocked.into() }));
    let chain = chain_of(&app);
    assert_eq!(app.bakes().waits(&chain, |_| true).as_deref(), Some(blocked));
    assert!(spawned(&missing_wanting(&mut app, role, Wants::default())).is_empty(), "progress polling does not retry a refused bake on its own");

    let retried = app.step(AppEvent::RetryBake { role, revision: "a1".into(), branch: 1, from: Some(120), wants: host() }).effects();
    let [(second, ref order)] = spawned(&retried)[..] else { panic!("retrying a refused bake starts a fresh attempt: {retried:?}") };
    assert_ne!(second, first);
    assert_eq!(order.wants, host(), "the retry asks for the current wanted instances");
    assert_eq!(app.bakes().launches().map(|(token, _)| token).collect::<Vec<_>>(), vec![second], "the refused launch is replaced, keeping one actor per chain");
    assert_eq!(app.bakes().waits(&chain, |wants| wants.also.contains(HOST)), None, "while the retry is starting, the refusal reason is gone");
    assert_eq!(app.step(AppEvent::RetryBake { role, revision: "a1".into(), branch: 1, from: Some(120), wants: host() }), Outcome::Ignored(Ignored::Unchanged), "retrying a bake that is not refused does nothing");

    app.step(AppEvent::Bake(BakeEvent::NotStarted { token: second, why: blocked.into() }));
    let discard = rebake_of(&damaged(&mut app, role, "a1")).expect("a damaged part is discarded");
    assert_eq!(app.step(AppEvent::RetryBake { role, revision: "a1".into(), branch: 1, from: Some(120), wants: host() }), Outcome::Ignored(Ignored::NotNow), "no retry runs while a rebuild holds the chain");
    app.step(AppEvent::Bake(BakeEvent::Rebaked { token: discard, outcome: Rebaked::Failed("Access is denied.".into()) }));
    assert_eq!(app.step(AppEvent::RetryBake { role, revision: "a1".into(), branch: 1, from: Some(120), wants: host() }), Outcome::Ignored(Ignored::NotNow), "no retry runs on an unclean chain");
}
