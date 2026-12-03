use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use replay_data::rows::{ArmyMixRow, ArmyTotalRow, CountryFactoriesRow, CountryGameScoreRow, LexicalTokenRow, Recorded, RowCodec, SubjectRow, TableId, TagHolderRow, TagNameRow};
use replay_journal::synthetic::{Input, Sample, Synthetic};
use replay_recording::columnar_frames::Recording;
use timeline::Span;

pub const TAGS: [&str; 5] = ["AAA", "BBB", "CCC", "DDD", "EEE"];
pub const LITERALS: [&str; 3] = ["infantry", "armour", "artillery"];
pub const WITHHELD: &str = "the generator withheld this table";
pub const FIRST_DAY: i32 = 29;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    Complete,
    Truncated,
    Unavailable,
    NotRecorded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Hold { slot: u8, number: u8 },
    Release { slot: u8, number: u8 },
    Unknown(bool),
    Unresolved { number: u8, on: bool },
    Factories { slot: u8, military: Option<u8> },
    Total { slot: u8, battalions: Option<Option<u8>> },
    Mix { slot: u8, token: u8, battalions: Option<u8> },
    Score { slot: u8, total: Option<Option<u8>> },
    Subject { overlord: u8, subject: u8, on: bool },
    Twin { slot: u8, on: bool },
    TwinFactories { slot: u8, military: Option<u8> },
    Spell { token: u8, literal: u8 },
    Handover { slot: u8, military: u8 },
    SubjectEnds { overlord: u8, subject: u8, after: Option<u8> },
    SubjectRenew { overlord: u8, subject: u8, back: u8 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Relation {
    start: i32,
    end: i32,
    cancel: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HourPlan {
    pub recorded: bool,
    pub ops: Vec<Op>,
    pub coverage: [Coverage; 7],
}

impl HourPlan {
    pub fn recorded(ops: Vec<Op>) -> Self {
        Self { recorded: true, ops, coverage: [Coverage::Complete; 7] }
    }

    pub fn gap() -> Self {
        Self { recorded: false, ops: Vec::new(), coverage: [Coverage::Complete; 7] }
    }

    pub fn covered(mut self, table: TableId, coverage: Coverage) -> Self {
        self.coverage[COVERED.iter().position(|&t| t == table).expect("a table the generator covers")] = coverage;
        self
    }
}

pub const COVERED: [TableId; 7] = [TableId::TagHolders, TableId::CountryFactories, TableId::ArmyTotals, TableId::ArmyMix, TableId::CountryGameScores, TableId::Subjects, TableId::LexicalTokens];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunPlan {
    pub after: u8,
    pub tags: [u8; 3],
    pub tokens: [u8; 2],
    pub hours: Vec<HourPlan>,
}

impl RunPlan {
    pub fn new(hours: Vec<HourPlan>) -> Self {
        Self { after: 0, tags: [0, 1, 2], tokens: [0, 1], hours }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub start: u8,
    pub begin: Begin,
    pub content: Option<Content>,
    pub runs: Vec<RunPlan>,
}

impl Plan {
    pub fn new(runs: Vec<RunPlan>) -> Self {
        Self { start: 0, begin: Begin::Held, content: None, runs }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Content {
    pub renamed: u8,
    pub unknown: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begin {
    Held,
    Empty,
    Unheld,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct World {
    holders: BTreeSet<(u8, u8)>,
    unknown: bool,
    unresolved: BTreeSet<u8>,
    factories: BTreeMap<u8, u8>,
    totals: BTreeMap<u8, Option<u8>>,
    mix: BTreeMap<(u8, u8), u8>,
    scores: BTreeMap<u8, Option<u8>>,
    subjects: BTreeMap<(u8, u8), Relation>,
    twins: BTreeSet<u8>,
    twin_factories: BTreeMap<u8, u8>,
    spelled: BTreeMap<u8, u8>,
}

impl World {
    fn start(begin: Begin) -> Self {
        match begin {
            Begin::Empty => Self::default(),
            Begin::Unheld => Self { factories: (0..2).map(|slot| (slot, 5 + slot)).collect(), totals: (0..2).map(|slot| (slot, Some(10 + slot))).collect(), ..Self::default() },
            Begin::Held => Self {
                holders: [(0, 0), (1, 1), (2, 2), (3, 0)].into_iter().collect(),
                factories: (0..4).map(|slot| (slot, 5 + slot)).collect(),
                totals: (0..4).map(|slot| (slot, Some(10 + slot))).collect(),
                mix: (0..4).map(|slot| ((slot, slot % 2), 3)).collect(),
                scores: (0..4).map(|slot| (slot, Some(20 + slot))).collect(),
                subjects: [((0, 1), Relation::default())].into_iter().collect(),
                ..Self::default()
            },
        }
    }

    fn apply(&mut self, op: Op, hour: i32) {
        match op {
            Op::Hold { slot, number } => {
                self.holders.insert((slot, number));
            }
            Op::Release { slot, number } => {
                self.holders.remove(&(slot, number));
            }
            Op::Unknown(on) => self.unknown = on,
            Op::Unresolved { number, on } => {
                if on {
                    self.unresolved.insert(number);
                } else {
                    self.unresolved.remove(&number);
                }
            }
            Op::Factories { slot, military: Some(n) } => {
                self.factories.insert(slot, n);
            }
            Op::Factories { slot, military: None } => {
                self.factories.remove(&slot);
            }
            Op::Total { slot, battalions: Some(n) } => {
                self.totals.insert(slot, n);
            }
            Op::Total { slot, battalions: None } => {
                self.totals.remove(&slot);
            }
            Op::Mix { slot, token, battalions: Some(n) } => {
                self.mix.insert((slot, token), n);
            }
            Op::Mix { slot, token, battalions: None } => {
                self.mix.remove(&(slot, token));
            }
            Op::Score { slot, total: Some(n) } => {
                self.scores.insert(slot, n);
            }
            Op::Score { slot, total: None } => {
                self.scores.remove(&slot);
            }
            Op::Subject { overlord, subject, on: true } => {
                self.subjects.insert((overlord, subject), Relation { start: hour, ..Relation::default() });
            }
            Op::Subject { overlord, subject, on: false } => {
                self.subjects.remove(&(overlord, subject));
            }
            Op::Twin { slot, on: true } => {
                self.twins.insert(slot);
            }
            Op::Twin { slot, on: false } => {
                self.twins.remove(&slot);
            }
            Op::TwinFactories { slot, military: Some(n) } => {
                self.twin_factories.insert(slot, n);
            }
            Op::TwinFactories { slot, military: None } => {
                self.twin_factories.remove(&slot);
            }
            Op::Spell { token, literal } => {
                self.spelled.insert(token, literal);
            }
            Op::Handover { slot, military } => {
                self.factories.remove(&slot);
                self.twin_factories.insert(slot, military);
            }
            Op::SubjectRenew { overlord, subject, back } => {
                self.subjects.insert((overlord, subject), Relation { start: hour - i32::from(back), ..Relation::default() });
            }
            Op::SubjectEnds { overlord, subject, after } => {
                if let Some(relation) = self.subjects.get_mut(&(overlord, subject)) {
                    match after {
                        Some(after) => relation.end = hour + i32::from(after),
                        None => relation.cancel = 1,
                    }
                }
            }
        }
    }
}

pub fn object(slot: u8) -> u32 {
    100 + u32::from(slot)
}

pub fn twin(slot: u8) -> u32 {
    150 + u32::from(slot)
}

pub const TWIN_CIVILIAN: i64 = 7;

fn put<R: RowCodec>(synthetic: &mut Synthetic, table: TableId, rows: &[R], coverage: Coverage) {
    let sample = Sample::FromReadBit;
    let input = match coverage {
        Coverage::Complete => Input::Snapshot { rows, partial: None, read: true, sample },
        Coverage::Truncated => Input::Snapshot { rows, partial: Some(1), read: true, sample },
        Coverage::Unavailable => Input::Unavailable { reason: WITHHELD, read: false, sample },
        Coverage::NotRecorded => Input::NotRecorded { read: false, sample },
    };
    synthetic.table(table, input).unwrap();
}

fn spelling(run: &RunPlan, world: &World, token: u8) -> &'static str {
    LITERALS[usize::from(world.spelled.get(&token).copied().unwrap_or(run.tokens[usize::from(token)])) % LITERALS.len()]
}

fn witnessed_token(ordinal: usize) -> u8 {
    u8::try_from(ordinal % 2).unwrap_or(0)
}

fn write(synthetic: &mut Synthetic, run: &RunPlan, world: &World, coverage: [Coverage; 7], ordinal: usize) {
    let name = |number: u8| TAGS[usize::from(run.tags[usize::from(number)]) % TAGS.len()].as_bytes().to_vec();
    let mut holders: Vec<TagHolderRow> = world.holders.iter().map(|&(slot, number)| TagHolderRow { number: u32::from(number), epoch: 0, slot: u32::from(slot), id: object(slot), tag: name(number) }).collect();
    holders.extend(world.holders.iter().filter(|(slot, _)| world.twins.contains(slot)).map(|&(slot, number)| TagHolderRow { number: u32::from(number), epoch: 0, slot: u32::from(slot), id: twin(slot), tag: name(number) }));
    if world.unknown {
        holders.push(TagHolderRow { number: TagHolderRow::UNKNOWN, epoch: 0, slot: 0, id: 0, tag: Vec::new() });
    }
    holders.extend(world.unresolved.iter().map(|&number| TagHolderRow { number: u32::from(number), epoch: 0, slot: TagHolderRow::NONE, id: 0, tag: name(number) }));
    put(synthetic, TableId::TagHolders, &holders, coverage[0]);
    let names: Vec<TagNameRow> = (0..3).map(|number| TagNameRow { number: u32::from(number), tag: name(number) }).collect();
    put(synthetic, TableId::TagNames, &names, Coverage::Complete);
    let tokens: Vec<LexicalTokenRow> = (0..2u8).map(|token| LexicalTokenRow { token: u32::from(token), literal: spelling(run, world, token).as_bytes().to_vec() }).collect();
    let read = if coverage[6] == Coverage::Truncated { &tokens[usize::from(witnessed_token(ordinal))..][..1] } else { &tokens[..] };
    put(synthetic, TableId::LexicalTokens, read, coverage[6]);
    let mut factories: Vec<CountryFactoriesRow> = world.factories.iter().map(|(&slot, &n)| CountryFactoriesRow { country: object(slot), military_total_raw: i64::from(n) * 100_000, ..Default::default() }).collect();
    factories.extend(world.twin_factories.iter().map(|(&slot, &n)| CountryFactoriesRow { country: twin(slot), military_total_raw: i64::from(n) * 100_000, civilian_total_raw: TWIN_CIVILIAN * 100_000, ..Default::default() }));
    put(synthetic, TableId::CountryFactories, &factories, coverage[1]);
    let recorded = |n: Option<u8>| n.map_or(Recorded::NotRecorded, |n| Recorded::Value(i64::from(n)));
    let totals: Vec<ArmyTotalRow> = world.totals.iter().map(|(&slot, &n)| ArmyTotalRow { slot: u32::from(slot), owner_battalions: recorded(n), host_battalions: recorded(n), ..Default::default() }).collect();
    put(synthetic, TableId::ArmyTotals, &totals, coverage[2]);
    let mix: Vec<ArmyMixRow> = world.mix.iter().map(|(&(slot, token), &n)| ArmyMixRow { slot: u32::from(slot), attribution: 0, token: u32::from(token), battalions: i64::from(n) }).collect();
    put(synthetic, TableId::ArmyMix, &mix, coverage[3]);
    let scores: Vec<CountryGameScoreRow> = world.scores.iter().map(|(&slot, &n)| score(object(slot), n.map(i64::from))).collect();
    put(synthetic, TableId::CountryGameScores, &scores, coverage[4]);
    let subjects: Vec<SubjectRow> = world.subjects.iter().map(|(&(overlord, subject), r)| SubjectRow { start_hour: r.start, end_hour: r.end, cancel: r.cancel, ..subject_row(object(overlord), object(subject)) }).collect();
    put(synthetic, TableId::Subjects, &subjects, coverage[5]);
}

pub fn score(country: u32, total: Option<i64>) -> CountryGameScoreRow {
    let recorded = total.map_or(Recorded::NotRecorded, Recorded::Value);
    CountryGameScoreRow { country, total: recorded, total_reason: if total.is_some() { CountryGameScoreRow::KNOWN } else { CountryGameScoreRow::INPUTS_INCOMPLETE }, ..Default::default() }
}

pub fn subject_row(overlord: u32, subject: u32) -> SubjectRow {
    SubjectRow { overlord, subject, ..Default::default() }
}

struct Layout {
    worlds: Vec<Vec<(World, [Coverage; 7])>>,
    firsts: Vec<i32>,
    stretches: Vec<(u32, i32, i32)>,
    witnessed: BTreeMap<i32, BTreeSet<&'static str>>,
    last: i32,
}

pub struct Campaign {
    pub facts: crate::Facts,
    pub recording: Recording,
    pub stretches: Vec<(u32, i32, i32)>,
    pub span: Span,
    pub witnessed: BTreeMap<i32, BTreeSet<&'static str>>,
}

impl Campaign {
    pub fn hours(&self) -> std::ops::RangeInclusive<i32> {
        self.span.first()..=self.span.last()
    }
}

impl Plan {
    pub fn first_hour(&self) -> i32 {
        FIRST_DAY * 24 + i32::from(self.start % 24)
    }

    pub fn write(&self) -> Campaign {
        self.write_with_derived(&[])
    }

    fn layout(&self) -> Layout {
        let mut world = World::start(self.begin);
        let mut worlds: Vec<Vec<(World, [Coverage; 7])>> = Vec::new();
        let mut firsts = Vec::new();
        let mut stretches: Vec<(u32, i32, i32)> = Vec::new();
        let mut witnessed = BTreeMap::new();
        let mut hour = self.first_hour();
        for (index, run) in (0u32..).zip(&self.runs) {
            if index > 0 {
                hour += i32::from(run.after);
            }
            firsts.push(hour);
            world.spelled.clear();
            let mut held = Vec::new();
            for planned in &run.hours {
                for &op in &planned.ops {
                    world.apply(op, hour);
                }
                if planned.recorded {
                    match planned.coverage[6] {
                        Coverage::Complete => {}
                        Coverage::Truncated => {
                            witnessed.insert(hour, BTreeSet::from([spelling(run, &world, witnessed_token(held.len()))]));
                        }
                        Coverage::Unavailable | Coverage::NotRecorded => {
                            witnessed.insert(hour, BTreeSet::new());
                        }
                    }
                }
                held.push((world.clone(), planned.coverage));
                if planned.recorded {
                    match stretches.last_mut() {
                        Some((at, _, last)) if *at == index && *last + 1 == hour => *last = hour,
                        _ => stretches.push((index, hour, hour)),
                    }
                }
                hour += 1;
            }
            worlds.push(held);
        }
        Layout { worlds, firsts, stretches, witnessed, last: hour - 1 }
    }

    fn written(&self, layout: Layout, bytes: Vec<u8>) -> Campaign {
        let span = Span::new(self.first_hour(), layout.last.max(self.first_hour())).unwrap();
        let recording = Recording::open(bytes).unwrap();
        let facts = crate::Facts { tenures: std::sync::Arc::new(crate::tenures::Tenures::read(&recording, &layout.stretches)), ..self.facts(span) };
        Campaign { facts, recording, stretches: layout.stretches, span, witnessed: layout.witnessed }
    }

    pub fn write_with_derived(&self, derived: &[(TableId, u32)]) -> Campaign {
        let layout = self.layout();
        let runs: Vec<(u64, i32, u32)> = layout.firsts.iter().zip(&self.runs).map(|(&first, run)| (1, first, u32::try_from(run.hours.len().div_ceil(720).max(1)).unwrap_or(u32::MAX))).collect();
        let bytes = write_runs_with_derived(b"generated campaign", &runs, derived, |synthetic, run, ordinal| {
            let plan = &self.runs[run as usize];
            let hours = &layout.worlds[run as usize];
            let (world, coverage) = &hours[(ordinal as usize).min(hours.len() - 1)];
            let coverage = if (ordinal as usize) < hours.len() { *coverage } else { [Coverage::Complete; 7] };
            write(synthetic, plan, world, coverage, ordinal as usize);
        });
        self.written(layout, bytes)
    }

    pub fn write_seen(&self, seen: &mut dyn FnMut(&replay_columnar::store::Store, u32, i32, bool)) -> Campaign {
        let layout = self.layout();
        let writers = recorder_derive_framework::framework::Writers::new(Vec::new());
        let mut file = replay_journal::fixtures::writer(writers, replay_journal::fixtures::identity(b"generated campaign", 0), |_| {});
        for (run, (&first, plan)) in (0u32..).zip(layout.firsts.iter().zip(&self.runs)) {
            let hours = &layout.worlds[run as usize];
            let units = u32::try_from(plan.hours.len().div_ceil(720).max(1)).unwrap_or(u32::MAX);
            let mut synthetic = Synthetic::new(1, first).unwrap();
            file.start_run(1, replay_columnar::envelope::epoch::START, first).unwrap();
            for ordinal in 0..units * replay_columnar::envelope::UNIT_ORDINALS {
                let at = ordinal as usize;
                let (world, coverage) = &hours[at.min(hours.len() - 1)];
                let coverage = if at < hours.len() { *coverage } else { [Coverage::Complete; 7] };
                write(&mut synthetic, plan, world, coverage, at);
                let recorded = plan.hours.get(at).is_some_and(|planned| planned.recorded);
                synthetic.end_encoded(|manifest, sections| file.hour_seen(manifest, sections, &mut |store, hour| seen(store, run, hour, recorded))).unwrap().unwrap();
            }
        }
        let bytes = file.finish().unwrap().finish_runs(&[], true, |_| Ok(())).unwrap().0.into_inner();
        self.written(layout, bytes)
    }

    pub fn facts(&self, span: Span) -> crate::Facts {
        let Some(content) = self.content else { return crate::Facts::default() };
        let (first, last) = (span.first(), span.last());
        let within = |offset: u8| first + i32::from(offset) % (last - first + 1);
        let mut identities = crate::Identities::default();
        match content.unknown.map(within) {
            Some(at) => {
                identities.known(first, at - 1);
                identities.known(at + 2, last);
            }
            None => identities.known(first, last),
        }
        let name = |text: String| widget_core::TextValue::Known(widget_core::Text::new(text.as_str()).expect("a made-up name"));
        for (number, tag) in (0u8..).zip(TAGS) {
            let paint = widget_core::model::Paint::Series(number);
            identities.push(tag, first, crate::Identity { name: name(format!("{tag} land")), paint, art: None });
            identities.push(tag, within(content.renamed), crate::Identity { name: name(format!("{tag} union")), paint, art: None });
        }
        let mut groups = crate::army::Groups::default();
        for (ordinal, literal) in (0u32..).zip(&LITERALS[..2]) {
            let key = format!("group:{literal}");
            groups.parts.insert((*literal).to_owned(), crate::army::Part { key: key.clone(), label: format!("{literal} group"), missing: None });
            groups.order.insert(key, ordinal);
        }
        crate::Facts { identities: std::sync::Arc::new(identities), groups: std::sync::Arc::new(groups), names: std::sync::Arc::new(crate::Names::default()), ..crate::Facts::default() }
    }
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => (0..5u8, 0..3u8).prop_map(|(slot, number)| Op::Hold { slot, number }),
        3 => (0..5u8, 0..3u8).prop_map(|(slot, number)| Op::Release { slot, number }),
        1 => any::<bool>().prop_map(Op::Unknown),
        1 => (0..3u8, any::<bool>()).prop_map(|(number, on)| Op::Unresolved { number, on }),
        4 => (0..5u8, proptest::option::weighted(0.85, 0..20u8)).prop_map(|(slot, military)| Op::Factories { slot, military }),
        4 => (0..5u8, proptest::option::weighted(0.85, proptest::option::weighted(0.8, 0..20u8))).prop_map(|(slot, battalions)| Op::Total { slot, battalions }),
        4 => (0..5u8, 0..2u8, proptest::option::weighted(0.8, 0..9u8)).prop_map(|(slot, token, battalions)| Op::Mix { slot, token, battalions }),
        4 => (0..5u8, proptest::option::weighted(0.85, proptest::option::weighted(0.8, 0..20u8))).prop_map(|(slot, total)| Op::Score { slot, total }),
        3 => (0..3u8, 0..5u8, any::<bool>()).prop_map(|(overlord, subject, on)| Op::Subject { overlord, subject, on }),
        2 => (0..5u8, any::<bool>()).prop_map(|(slot, on)| Op::Twin { slot, on }),
        3 => (0..5u8, proptest::option::weighted(0.85, 0..20u8)).prop_map(|(slot, military)| Op::TwinFactories { slot, military }),
        2 => (0..2u8, 0..3u8).prop_map(|(token, literal)| Op::Spell { token, literal }),
        2 => (0..5u8, 0..20u8).prop_map(|(slot, military)| Op::Handover { slot, military }),
        2 => (0..3u8, 0..5u8, proptest::option::weighted(0.7, 0..6u8)).prop_map(|(overlord, subject, after)| Op::SubjectEnds { overlord, subject, after }),
        2 => (0..3u8, 0..5u8, 0..40u8).prop_map(|(overlord, subject, back)| Op::SubjectRenew { overlord, subject, back }),
    ]
}

fn coverage() -> impl Strategy<Value = Coverage> {
    prop_oneof![12 => Just(Coverage::Complete), 1 => Just(Coverage::Truncated), 1 => Just(Coverage::Unavailable), 1 => Just(Coverage::NotRecorded)]
}

fn hour() -> impl Strategy<Value = HourPlan> {
    (proptest::bool::weighted(0.9), proptest::collection::vec(op(), 0..3), [coverage(), coverage(), coverage(), coverage(), coverage(), coverage(), coverage()]).prop_map(|(recorded, ops, coverage)| HourPlan { recorded, ops, coverage })
}

fn run() -> impl Strategy<Value = RunPlan> {
    (0..3u8, [0..5u8, 0..5u8, 0..5u8], [0..3u8, 0..3u8], proptest::collection::vec(hour(), 1..36)).prop_map(|(after, tags, tokens, hours)| RunPlan { after, tags, tokens, hours })
}

pub fn plans() -> impl Strategy<Value = Plan> {
    let begin = prop_oneof![8 => Just(Begin::Held), 1 => Just(Begin::Empty), 1 => Just(Begin::Unheld)];
    let content = proptest::option::weighted(0.6, (any::<u8>(), proptest::option::of(any::<u8>())).prop_map(|(renamed, unknown)| Content { renamed, unknown }));
    (0..24u8, begin, content, proptest::collection::vec(run(), 1..4)).prop_map(|(start, begin, content, runs)| Plan { start, begin, content, runs })
}

pub fn snapshot<R: replay_data::rows::RowCodec>(synthetic: &mut Synthetic, table: TableId, rows: &[R]) {
    synthetic.table(table, Input::Snapshot { rows, partial: None, read: true, sample: Sample::FromReadBit }).unwrap();
}

pub fn holder(tag: &str, number: u32, slot: u32, id: u32) -> TagHolderRow {
    TagHolderRow { number, epoch: 0, slot, id, tag: tag.as_bytes().to_vec() }
}

fn write_runs_with_derived(
    campaign: &[u8],
    runs: &[(u64, i32, u32)],
    derived: &[(TableId, u32)],
    mut write: impl FnMut(&mut Synthetic, u32, u32),
) -> Vec<u8> {
    let writers = recorder_derive_framework::framework::Writers::new(Vec::new());
    if derived.is_empty() {
        return replay_journal::fixtures::written(writers, campaign, runs, &[], write).0;
    }
    let mut file = replay_journal::fixtures::writer(writers, replay_journal::fixtures::identity(campaign, 0), |_| {});
    let versions: Vec<(usize, u32)> = derived.iter().map(|&(table, version)| (table.index(), version)).collect();
    file.file().record_derived_versions(replay_data::rows::TABLE_COUNT, &versions).unwrap();
    for (run, &(branch, first_hour, units)) in (0u32..).zip(runs) {
        let mut synthetic = Synthetic::new(branch, first_hour).unwrap();
        file.start_run(branch, replay_columnar::envelope::epoch::START, first_hour).unwrap();
        for ordinal in 0..units * replay_columnar::envelope::UNIT_ORDINALS {
            write(&mut synthetic, run, ordinal);
            synthetic.end_encoded(|manifest, sections| file.hour(manifest, sections)).unwrap().unwrap();
        }
    }
    file.finish().unwrap().finish_runs(&[], true, |_| Ok(())).unwrap().0.into_inner()
}

pub fn recording(hours: u32, write: impl FnMut(&mut Synthetic, u32)) -> Recording {
    recording_with_derived(hours, &[], write)
}

pub fn recording_with_derived(hours: u32, derived: &[(TableId, u32)], mut write: impl FnMut(&mut Synthetic, u32)) -> Recording {
    let bytes = write_runs_with_derived(b"fold tests", &[(1, 0, hours)], derived, |synthetic, _, ordinal| write(synthetic, ordinal));
    Recording::open(bytes).unwrap()
}

pub fn recording_bytes(units: u32, identity_content: Vec<u8>, mut write: impl FnMut(&mut Synthetic, u32)) -> Vec<u8> {
    use replay_columnar::envelope::{self, Identity};
    let writers = recorder_derive_framework::framework::Writers::new(Vec::new());
    let identity = Identity {
        schema: envelope::schema_digest(&replay_recording::schema::schema().unwrap()),
        campaign: b"fold tests".to_vec(),
        content: identity_content,
        capture_mode: 0,
    };
    let mut file = replay_journal::fixtures::writer(writers, identity, |_| {});
    file.start_run(1, envelope::epoch::START, 0).unwrap();
    let mut synthetic = Synthetic::new(1, 0).unwrap();
    for ordinal in 0..units * envelope::UNIT_ORDINALS {
        write(&mut synthetic, ordinal);
        synthetic.end_encoded(|manifest, sections| file.hour(manifest, sections)).unwrap().unwrap();
    }
    file.finish().unwrap().finish_runs(&[], true, |_| Ok(())).unwrap().0.into_inner()
}

pub type Buckets = BTreeMap<i64, BTreeMap<u64, crate::level::Bucket>>;

fn content(sum: &crate::level::Sum) -> bool {
    use widget_core::model::series::flag;
    sum.flags & !(flag::ABSENT | flag::BREAK_BEFORE | flag::BREAK_AFTER) != 0
}

pub fn stored_buckets(entries: &[(i32, Vec<u8>)]) -> Result<Buckets, String> {
    let mut reader = crate::level::LevelReader::default();
    let mut out = Buckets::new();
    for (bucket, bytes) in entries {
        reader.entry(i64::from(*bucket), bytes, |at, b| {
            out.insert(at, b);
        }).map_err(|e| format!("bucket {bucket} does not decode: {e}"))?;
    }
    reader.finish(|at, b| {
        out.insert(at, b);
    });
    for buckets in out.values_mut() {
        buckets.retain(|_, b| content(&b.sum));
    }
    Ok(out)
}

pub type HourState = (i32, BTreeMap<u64, crate::level::Held>);

pub fn hour_states(hours: &[(i32, Vec<u8>)]) -> Result<Vec<HourState>, String> {
    let mut decoder = crate::stream::Decoder::default();
    let mut population = crate::level::Population::default();
    hours
        .iter()
        .map(|(hour, bytes)| {
            let records = decoder.hour(*hour, bytes).map_err(|e| format!("hour {hour} does not decode: {e}"))?;
            population.hour(*hour, &records);
            Ok((*hour, population.state.iter().filter(|(_, h)| **h != crate::level::Held::Absent).map(|(k, h)| (*k, h.clone())).collect()))
        })
        .collect()
}

pub fn summed(sum: crate::level::Sum, first: &mut Option<crate::level::Held>, held: &crate::level::Held) -> crate::level::Sum {
    let sum = sum.then(crate::level::Sum::held(held));
    if held.missing().is_none() {
        return sum;
    }
    match first {
        Some(was) => sum.vary(was != held),
        None => {
            *first = Some(held.clone());
            sum
        }
    }
}

pub fn bucketed(states: &[HourState], shift: u32) -> Buckets {
    use crate::level::{Bucket, Held, Sum, bucket_of};
    let keys: BTreeSet<u64> = states.iter().flat_map(|(_, s)| s.keys().copied()).collect();
    let mut out: BTreeMap<i64, BTreeMap<u64, (Bucket, Option<Held>)>> = BTreeMap::new();
    for (hour, state) in states {
        let at = out.entry(bucket_of(*hour, shift)).or_default();
        for &key in &keys {
            let held = state.get(&key).cloned().unwrap_or_default();
            let (b, first) = at.entry(key).or_insert((Bucket { sum: Sum::EMPTY, end: Held::Absent, reason: None, dark: None }, None));
            b.sum = summed(b.sum, first, &held);
            b.reason = first.as_ref().and_then(Held::missing).cloned();
            b.dark = match first {
                Some(Held::Dark(dark)) => Some(dark.clone()),
                _ => None,
            };
            b.end = held;
        }
    }
    out.into_iter().map(|(at, buckets)| (at, buckets.into_iter().map(|(k, (b, _))| (k, b)).filter(|(_, b)| content(&b.sum)).collect())).collect()
}

pub fn holders_of(countries: &crate::State, first: i32) -> crate::State {
    use widget_core::model::{Cell, Column, RowKey, Table};
    let mut table = Table::new(crate::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    if let Some(why) = &countries.missing {
        return crate::State::refused(&table, std::sync::Arc::clone(why));
    }
    let t = &countries.table;
    let cell = |row: usize, key: &str| t.column(key).map_or(Cell::Empty, |c| t.cell(row, c).clone());
    let n = |v: i64| Cell::Value(widget_core::Value::known(widget_core::Fixed::from(v)));
    for (row, held) in t.rows().iter().enumerate() {
        let Some((tag, slot)) = held.key.as_str().split_once('#').and_then(|(tag, slot)| Some((tag.to_owned(), slot.parse::<u32>().ok()?))) else { continue };
        let tag_cell = Cell::Text(widget_core::TextValue::Known(widget_core::Text::new(tag.as_str()).expect("a made-up tag")));
        let cells = vec![cell(row, crate::NAME.key), cell(row, crate::PAINT.key), cell(row, crate::ART.key), tag_cell, n(i64::from(slot)), n(i64::from(first)), Cell::Empty];
        table.push(RowKey::new(format!("{tag}#{slot}@{first}")), cells).expect("one row per holder");
    }
    crate::State::new(table)
}
