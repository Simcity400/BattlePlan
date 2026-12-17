use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use replay_data::rows::{ArmyMixRow, ArmyTotalRow, CountryFactoriesRow, CountryGameScoreRow, Field, Kind, LexicalTokenRow, List, Recorded, RowCodec, SubjectRow, SunkShipEntry, SunkShipsRow, TableId, TableRows, TagHolderRow, TagNameRow};
use replay_journal::synthetic::{Input, Sample, Synthetic};
mod recording;
pub use recording::Recording;
use timeline::Span;

mod commanded;
mod filled;
mod scripted;

pub use commanded::{BRANCH as COMMANDS_BRANCH, Packets};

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

pub fn relation_spellings() -> Vec<LexicalTokenRow> {
    let spellings: [&[u8]; 17] = [
        b"naval_blockade",
        b"air_base_access",
        b"offer_air_base_access",
        b"guarantee",
        b"military_access",
        b"offer_military_access",
        b"improve_relation",
        b"non_aggression_pact",
        b"boost_party_popularity",
        b"lend_lease",
        b"embargo",
        b"equipment_purchase_contract_relation",
        b"market_access_rights",
        b"send_attache",
        b"docking_rights",
        b"offer_docking_rights",
        b"licence_production_access",
    ];
    game_model::diplomacy::RELATIONS
        .into_iter()
        .zip(spellings)
        .map(|(row, literal)| LexicalTokenRow { token: row.id(), literal: literal.to_vec() })
        .collect()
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
    let mut tokens: Vec<LexicalTokenRow> = (0..2u8).map(|token| LexicalTokenRow { token: u32::from(token), literal: spelling(run, world, token).as_bytes().to_vec() }).collect();
    tokens.extend(relation_spellings());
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
        self.generate(&Covering::none(), None)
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

    fn written(&self, layout: Layout, recording: Recording) -> Campaign {
        let span = Span::new(self.first_hour(), layout.last.max(self.first_hour())).unwrap();
        let facts = crate::Facts { tenures: std::sync::Arc::new(crate::tenures::Tenures::read(&recording, &layout.stretches)), ..self.facts(span) };
        Campaign { facts, recording, stretches: layout.stretches, span, witnessed: layout.witnessed }
    }

    pub fn write_seen(&self, seen: &mut dyn FnMut(&replay_columnar::store::Store, u32, i32, bool)) -> Campaign {
        self.write_seen_covering(&Covering::none(), seen)
    }

    pub fn write_seen_covering(&self, covering: &Covering, seen: &mut dyn FnMut(&replay_columnar::store::Store, u32, i32, bool)) -> Campaign {
        self.generate(covering, Some(seen))
    }

    pub fn visit_covering(&self, covering: &Covering, seen: &mut dyn FnMut(&replay_columnar::store::Store, u32, i32, bool)) {
        let layout = self.layout();
        let mut generated = Generated::new(covering);
        for (index, (&first, run)) in layout.firsts.iter().zip(&self.runs).enumerate() {
            generated.begin_run();
            let mut synthetic = Synthetic::new(1, first).unwrap();
            let mut journal = replay_journal::synthetic::JournalStore::empty();
            journal.begin(first);
            for (ordinal, (world, coverage)) in layout.worlds[index].iter().enumerate() {
                let hour = first + ordinal as i32;
                write(&mut synthetic, run, world, *coverage, ordinal);
                generated.write(&mut synthetic, hour, true);
                let store = synthetic.end_encoded(|manifest, sections| journal.apply(manifest, sections)).unwrap();
                seen(store, index as u32, hour, run.hours[ordinal].recorded);
            }
        }
    }

    fn generate(&self, covering: &Covering, seen: Option<&mut dyn FnMut(&replay_columnar::store::Store, u32, i32, bool)>) -> Campaign {
        let layout = self.layout();
        let mut generated = Generated::new(covering);
        let runs: Vec<_> = layout.firsts.iter().zip(&self.runs).map(|(&first, run)| (first, u32::try_from(run.hours.len()).unwrap())).collect();
        let recording = Recording::generate(&runs, |synthetic, run, ordinal| {
            let index = run as usize;
            if ordinal == 0 { generated.begin_run(); }
            let (world, coverage) = &layout.worlds[index][ordinal as usize];
            let hour = runs[index].0 + ordinal as i32;
            write(synthetic, &self.runs[index], world, *coverage, ordinal as usize);
            generated.write(synthetic, hour, true);
        });
        if let Some(seen) = seen {
            for (index, &(first, count)) in runs.iter().enumerate() {
                let run = index as u32;
                let mut cursor = recording.cursor(run, &[]);
                for ordinal in 0..count {
                    let hour = first + ordinal as i32;
                    cursor.at(hour, ordinal == 0);
                    seen(cursor.store(), run, hour, self.runs[index].hours[ordinal as usize].recorded);
                }
            }
        }
        self.written(layout, recording)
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
        let name = |text: String| widget_data::TextValue::Known(widget_data::Text::new(text.as_str()).expect("a made-up name"));
        for (number, tag) in (0u8..).zip(TAGS) {
            let paint = widget_data::model::Paint::Series(number);
            identities.push(tag, first, crate::Identity { name: name(format!("{tag} land")), paint, art: None });
            identities.push(tag, within(content.renamed), crate::Identity { name: name(format!("{tag} union")), paint, art: None });
        }
        crate::Facts { identities: std::sync::Arc::new(identities), groups: std::sync::Arc::new(self.groups()), names: std::sync::Arc::new(crate::Names::default()), ..crate::Facts::default() }
    }

    pub fn groups(&self) -> crate::army::Groups {
        let mut groups = crate::army::Groups::default();
        if self.content.is_none() {
            return groups;
        }
        for (ordinal, literal) in (0u32..).zip(&LITERALS[..2]) {
            let key = format!("group:{literal}");
            groups.parts.insert((*literal).to_owned(), crate::army::Part { key: key.clone(), label: format!("{literal} group"), missing: None, support: Ok(false) });
            groups.order.insert(key, ordinal);
        }
        groups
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

pub fn unavailable<R: replay_data::rows::RowCodec>(synthetic: &mut Synthetic, table: TableId) {
    synthetic.table(table, Input::<R>::Unavailable { reason: WITHHELD, read: false, sample: Sample::FromReadBit }).unwrap();
}

pub fn snapshot_in_part<R: replay_data::rows::RowCodec>(synthetic: &mut Synthetic, table: TableId, rows: &[R]) {
    synthetic.table(table, Input::Snapshot { rows, partial: Some(1), read: true, sample: Sample::FromReadBit }).unwrap();
}

pub fn holder(tag: &str, number: u32, slot: u32, id: u32) -> TagHolderRow {
    TagHolderRow { number, epoch: 0, slot, id, tag: tag.as_bytes().to_vec() }
}

pub const WRITTEN: [TableId; 8] = [TableId::TagHolders, TableId::TagNames, TableId::LexicalTokens, TableId::CountryFactories, TableId::ArmyTotals, TableId::ArmyMix, TableId::CountryGameScores, TableId::Subjects];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Covering {
    pub tables: Vec<TableId>,
    pub seed: u64,
    pub quiet: bool,
}

impl Covering {
    pub fn none() -> Self {
        Self::default()
    }

    pub fn of(tables: impl IntoIterator<Item = TableId>, seed: u64) -> Self {
        let tables: BTreeSet<TableId> = tables.into_iter().filter(|table| !WRITTEN.contains(table)).collect();
        Self { tables: tables.into_iter().collect(), seed, quiet: false }
    }

    pub fn quiet(self) -> Self {
        Self { quiet: true, ..self }
    }
}

struct Rng(u64);

fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl Rng {
    fn new(parts: &[u64]) -> Self {
        Self(parts.iter().fold(0x9E37_79B9_7F4A_7C15, |state, &part| mix(state ^ part)))
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix(self.0)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len() as u64) as usize]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Val {
    Int(i128),
    Flag(bool),
    Absent,
    Missing,
    Text(Vec<u8>),
    U32s(Vec<u32>),
    U64s(Vec<u64>),
}

const TEXTS: [&str; 6] = ["AAA", "BBB", "CCC", "infantry", "armour", "artillery"];
const HOUR_WORDS: [&str; 12] = ["hour", "hours", "since", "start", "began", "begin", "date", "day", "first", "last", "until", "end"];
const LATER_WORDS: [&str; 3] = ["until", "end", "expires"];
const COUNTRY_WORDS: [&str; 24] = [
    "country", "owner", "holder", "attacker", "defender", "winner", "loser", "target", "raider", "overlord", "subject", "sender", "receiver", "giver", "recipient", "controller", "occupier", "member", "killer", "victim", "seller", "buyer", "capitulated", "leader",
];
const SMALL_WORDS: [&str; 14] = ["kind", "type", "class", "phase", "outcome", "status", "state", "level", "result", "category", "mode", "side", "rank", "reason"];

fn words(name: &str) -> Vec<&str> {
    name.split('_').collect()
}

fn number(words: &[&str], hour: i32, rng: &mut Rng) -> i128 {
    let has = |list: &[&str]| words.iter().any(|word| list.contains(word));
    let hour = i128::from(hour);
    if words.last().is_some_and(|word| COUNTRY_WORDS.contains(word)) {
        return 100 + i128::from(rng.below(5));
    }
    if has(&LATER_WORDS) {
        return hour + i128::from(rng.below(8)) - 2;
    }
    if has(&HOUR_WORDS) {
        return hour - i128::from(rng.below(8));
    }
    if words.iter().any(|word| word.contains("slot")) {
        return i128::from(rng.below(5));
    }
    if words.iter().any(|word| word.contains("token")) {
        return i128::from(rng.below(2));
    }
    if has(&COUNTRY_WORDS) {
        return 100 + i128::from(rng.below(5));
    }
    if words.iter().any(|word| *word == "id" || word.ends_with("id")) {
        return 1 + i128::from(rng.below(5));
    }
    if has(&SMALL_WORDS) {
        return i128::from(rng.below(4));
    }
    i128::from(rng.pick(&[0u8, 1, 2, 3, 5, 8, 13, 40, 100, 101, 250]))
}

fn value(kind: Kind, words: &[&str], hour: i32, nullable: bool, rng: &mut Rng) -> Val {
    if nullable && rng.chance(8) {
        return Val::Missing;
    }
    let small = |rng: &mut Rng| 1 + rng.below(5) + if rng.chance(30) { 99 } else { 0 };
    match kind {
        Kind::Bool => Val::Flag(rng.chance(50)),
        Kind::Bytes if words.contains(&"tag") => Val::Text(TAGS[rng.below(3) as usize].as_bytes().to_vec()),
        Kind::Bytes => Val::Text(rng.pick(&TEXTS).as_bytes().to_vec()),
        Kind::U32List => Val::U32s((0..rng.below(3)).map(|_| u32::try_from(small(rng)).unwrap_or(1)).collect()),
        Kind::U64List => Val::U64s((0..rng.below(3)).map(|_| small(rng)).collect()),
        Kind::OptionalI32 | Kind::OptionalU32 | Kind::OptionalI64 | Kind::OptionalU64 if rng.chance(15) => Val::Absent,
        _ => Val::Int(number(words, hour, rng)),
    }
}

fn ruled(table: TableId, words: &[&str], rng: &mut Rng) -> Option<Val> {
    Some(match (table, words) {
        (TableId::ResearchAssignments, ["outcome"]) => Val::Int(if rng.chance(80) { 0 } else { 1 + i128::from(rng.below(3)) }),
        (TableId::ResearchAssignments, ["ended", "by", "hour"]) if rng.chance(80) => Val::Absent,
        (TableId::Projects, ["state.current", "offset"]) => Val::Int(i128::from(rng.pick(&[0x18u16, 0x168, 0xe8, 0x1e8]))),
        (TableId::UnitLeaders, ["visibility", "choice"] | ["template", "visibility"]) if rng.chance(85) => Val::Int(0),
        (TableId::UnitLeaders, ["kind"]) => Val::Int(1 + i128::from(rng.below(2))),
        _ => return None,
    })
}

fn probe(kind: Kind) -> Val {
    match kind {
        Kind::Bool => Val::Flag(true),
        Kind::Bytes => Val::Text(b"AAA".to_vec()),
        Kind::U32List => Val::U32s(vec![7]),
        Kind::U64List => Val::U64s(vec![7]),
        _ => Val::Int(7),
    }
}

fn fit(n: i128, low: i128, high: i128) -> i128 {
    n.clamp(low, high)
}

fn wire(value: &Val, kind: Kind) -> Field<'_> {
    let int = |n: &i128, low: i128, high: i128| fit(*n, low, high);
    match (value, kind) {
        (Val::Missing, _) => Field::NotRecorded,
        (Val::Int(n), Kind::U8) => Field::U8(int(n, 0, u8::MAX.into()) as u8),
        (Val::Int(n), Kind::I8) => Field::I8(int(n, i8::MIN.into(), i8::MAX.into()) as i8),
        (Val::Int(n), Kind::U16) => Field::U16(int(n, 0, u16::MAX.into()) as u16),
        (Val::Int(n), Kind::I16) => Field::I16(int(n, i16::MIN.into(), i16::MAX.into()) as i16),
        (Val::Int(n), Kind::U32) => Field::U32(int(n, 0, u32::MAX.into()) as u32),
        (Val::Int(n), Kind::I32) => Field::I32(int(n, i32::MIN.into(), i32::MAX.into()) as i32),
        (Val::Int(n), Kind::U64) => Field::U64(int(n, 0, u64::MAX.into()) as u64),
        (Val::Int(n), Kind::I64) => Field::I64(int(n, i64::MIN.into(), i64::MAX.into()) as i64),
        (Val::Int(n), Kind::OptionalI32) => Field::OptionalI32(Some(int(n, i32::MIN.into(), i32::MAX.into()) as i32)),
        (Val::Int(n), Kind::OptionalU32) => Field::OptionalU32(Some(int(n, 0, u32::MAX.into()) as u32)),
        (Val::Int(n), Kind::OptionalI64) => Field::OptionalI64(Some(int(n, i64::MIN.into(), i64::MAX.into()) as i64)),
        (Val::Int(n), Kind::OptionalU64) => Field::OptionalU64(Some(int(n, 0, u64::MAX.into()) as u64)),
        (Val::Absent, Kind::OptionalI32) => Field::OptionalI32(None),
        (Val::Absent, Kind::OptionalU32) => Field::OptionalU32(None),
        (Val::Absent, Kind::OptionalI64) => Field::OptionalI64(None),
        (Val::Absent, Kind::OptionalU64) => Field::OptionalU64(None),
        (Val::Flag(flag), Kind::Bool) => Field::Bool(*flag),
        (Val::Text(text), Kind::Bytes) => Field::Bytes(text),
        (Val::U32s(list), Kind::U32List) => Field::U32List(List::Native(list)),
        (Val::U64s(list), Kind::U64List) => Field::U64List(List::Native(list)),
        _ => Field::Empty,
    }
}

fn built(table: TableId, mask: u64, keys: &[u128], values: &[&Vec<Val>]) -> std::io::Result<TableRows> {
    let kinds = table.schema();
    table.rows_from_wire_fields(keys, mask, &mut |row: usize, field: usize| Ok(wire(&values[row][field], kinds[field])))
}

fn fit_key(bits: u32, key: u128) -> u128 {
    match bits {
        0 => 0,
        128.. => key,
        bits => key & ((1u128 << bits) - 1),
    }
}

fn compose(bits: u32, x: u128, y: u128, z: u128) -> u128 {
    fit_key(bits, (x << 64) | ((y & 0xFFFF_FFFF) << 32) | (z & 0xFFFF_FFFF))
}

pub const LINKED: [TableId; 17] = [
    TableId::LandBattles,
    TableId::LandCombats,
    TableId::LandCombatSides,
    TableId::LandBattleEnds,
    TableId::LandCombatProgress,
    TableId::NavalBattles,
    TableId::NavalCombats,
    TableId::NavalCombatParticipants,
    TableId::NavalCombatShips,
    TableId::NavalCombatDetails,
    TableId::NavalResults,
    TableId::NavalResultSources,
    TableId::NavalResultCountries,
    TableId::NavalResultObservations,
    TableId::Operations,
    TableId::OperationCompletions,
    TableId::SunkShips,
];
pub const LATE: [TableId; 4] = [TableId::NavalResults, TableId::NavalResultCountries, TableId::NavalResultObservations, TableId::LandBattleEnds];
pub const BLIND_EARLY: [TableId; 1] = [TableId::Operations];
pub const EARLY: u32 = 3;
const WHOLE_ROWS: [TableId; 1] = [TableId::ProducedValues];
const COUNTRY_ROWS: [TableId; 2] = [TableId::CountryCivilWars, TableId::Projects];
const SLICED: [TableId; 2] = [TableId::Projects, TableId::ProjectHistory];
const LINK_WORDS: [&str; 4] = ["combat", "result", "battle", "operation"];

fn link(rng: &mut Rng) -> u128 {
    1 + u128::from(rng.below(2))
}

fn linked_key(table: TableId, rng: &mut Rng, slot: u128, hour: i32, counter: u128) -> Option<u128> {
    let link = link(rng);
    let began = u128::from(hour.saturating_sub(i32::try_from(rng.below(6)).unwrap_or(0)) as u32);
    Some(match table {
        TableId::LandBattles | TableId::LandCombats | TableId::NavalBattles | TableId::NavalCombats | TableId::NavalResults | TableId::NavalResultObservations | TableId::Operations => link,
        TableId::LandBattleEnds => (link << 33) | (u128::from(rng.chance(30)) << 32) | began,
        TableId::NavalCombatParticipants => (link << 33) | (u128::from(rng.below(2)) << 32) | u128::from(rng.below(3)),
        TableId::NavalResultCountries => (link << 40) | (u128::from(rng.below(2)) << 32) | (100 + slot),
        TableId::OperationCompletions => ((100 + slot) << 64) | counter,
        _ => return None,
    })
}

fn sunk(hour: i32, rng: &mut Rng) -> SunkShipEntry {
    let country = |rng: &mut Rng| u32::try_from(100 + rng.below(4)).unwrap_or(100);
    SunkShipEntry {
        ship_name: rng.pick(&TEXTS).as_bytes().to_vec(),
        class_name: rng.pick(&TEXTS).as_bytes().to_vec(),
        victim_country: country(rng),
        attacker_country: country(rng),
        sink_hour: hour,
        class_token: u32::try_from(rng.below(2)).unwrap_or(0),
        province: u32::try_from(1 + rng.below(3)).unwrap_or(1),
        province_present: 1,
        battle: u64::try_from(link(rng)).unwrap_or(1),
        cause_record: u8::try_from(rng.below(3)).unwrap_or(0),
        ..SunkShipEntry::default()
    }
}

struct TableShape {
    names: Vec<Vec<&'static str>>,
    settable: Vec<usize>,
    set: u64,
    nullable: u64,
    links: u64,
    linked: bool,
    late: bool,
    blind: bool,
    log: bool,
    scripted: bool,
    added: bool,
}

fn table_shape(table: TableId) -> &'static TableShape {
    static SHAPES: [std::sync::OnceLock<TableShape>; replay_data::rows::TABLE_COUNT] = [const { std::sync::OnceLock::new() }; replay_data::rows::TABLE_COUNT];
    SHAPES[table.index()].get_or_init(|| {
        let kinds = table.schema();
        let key = if table.key_bits() == 0 { 0 } else { 1 };
        let mut set = 0u64;
        let mut nullable = 0u64;
        for (field, &kind) in kinds.iter().enumerate().take(64) {
            if matches!(kind, Kind::Opaque) {
                continue;
            }
            let bit = 1u64 << field;
            let mut values = vec![Val::Int(0); kinds.len()];
            values[field] = probe(kind);
            if built(table, bit, &[key], &[&values]).is_ok() {
                set |= bit;
            }
            values[field] = Val::Missing;
            if built(table, bit, &[key], &[&values]).is_ok() {
                nullable |= bit;
            }
        }
        let names: Vec<Vec<&'static str>> = (0..kinds.len()).map(|field| words(table.field_name(field).unwrap_or(""))).collect();
        let settable: Vec<usize> = (0..names.len().min(64)).filter(|&field| set & (1u64 << field) != 0).collect();
        let linked = LINKED.contains(&table);
        let links = (0..kinds.len().min(64))
            .filter(|&field| linked && (names[field].iter().any(|word| LINK_WORDS.contains(word)) || (table == TableId::OperationCompletions && names[field] == ["id"])))
            .fold(0u64, |mask, field| mask | (1u64 << field));
        TableShape {
            names,
            settable,
            set,
            nullable,
            links,
            linked,
            late: LATE.contains(&table),
            blind: BLIND_EARLY.contains(&table),
            log: is_log(table),
            scripted: scripted::SCRIPTED.contains(&table) || filled::SCRIPTED.contains(&table),
            added: scripted::ADDED.contains(&table) || filled::ADDED.contains(&table),
        }
    })
}

struct Generating {
    table: TableId,
    shape: &'static TableShape,
    planned: u32,
    sunk: Vec<SunkShipEntry>,
    rows: BTreeMap<u128, Vec<Val>>,
    counter: u128,
    refusal: Option<(Coverage, u8)>,
    written: Option<(TableRows, Coverage)>,
    snapshotted: bool,
    at: (u64, i32),
}

impl Generating {
    fn new(table: TableId) -> Self {
        Self { table, shape: table_shape(table), planned: 0, sunk: Vec::new(), rows: BTreeMap::new(), counter: 0, refusal: None, written: None, snapshotted: false, at: (0, 0) }
    }

    fn field_value(&self, field: usize, kind: Kind, hour: i32, rng: &mut Rng) -> Val {
        let bit = if field < 64 { 1u64 << field } else { 0 };
        if self.shape.set & bit == 0 {
            return Val::Int(0);
        }
        if self.shape.links & bit != 0 {
            return Val::Int(i128::try_from(link(rng)).unwrap_or(1));
        }
        if let Some(ruled) = ruled(self.table, &self.shape.names[field], rng) {
            return ruled;
        }
        value(kind, &self.shape.names[field], hour, self.shape.nullable & bit != 0, rng)
    }

    fn values(&self, hour: i32, rng: &mut Rng) -> Vec<Val> {
        self.table.schema().iter().enumerate().map(|(field, &kind)| self.field_value(field, kind, hour, rng)).collect()
    }

    fn key(&mut self, hour: i32, rng: &mut Rng) -> u128 {
        let key = self.composed(hour, rng);
        self.table.rows_from_wire_fields(&[key], 0, &mut |_, _| Ok(Field::Empty)).ok().and_then(|rows| rows.first().map(|row| row.key())).unwrap_or(key)
    }

    fn composed(&mut self, hour: i32, rng: &mut Rng) -> u128 {
        let bits = self.table.key_bits();
        if self.shape.log {
            self.counter += 1;
        }
        let slot = u128::from(rng.below(4));
        if self.shape.linked
            && let Some(key) = linked_key(self.table, rng, slot, hour, self.counter)
        {
            return fit_key(bits, key);
        }
        let hour = u128::try_from(hour).unwrap_or(0);
        let x = u128::from(rng.pick(&[0u8, 1, 2, 100]));
        if WHOLE_ROWS.contains(&self.table) {
            let part = if rng.chance(60) { u128::from(u32::MAX) } else { 1 + slot };
            return compose(bits, x, 100 + slot, part);
        }
        if COUNTRY_ROWS.contains(&self.table) {
            return compose(bits, x, 100 + slot, u128::from(rng.below(3)));
        }
        if self.table == TableId::SliceReads {
            let table = rng.pick(&SLICED).index() as u128;
            return compose(bits, x, table, 100 + slot);
        }
        if self.table == TableId::ResearchAssignments {
            return fit_key(bits, (slot << 80) | ((100 + slot) << 48) | (u128::from(rng.below(3)) << 16));
        }
        if self.table == TableId::DivisionEvents {
            return fit_key(bits, (u128::from(rng.below(3)) << 96) | (hour << 64) | self.counter);
        }
        if self.shape.log {
            let y = if rng.chance(70) { hour } else { slot };
            return compose(bits, x, y, self.counter);
        }
        let y = match rng.below(10) {
            0..=5 => slot,
            6 | 7 => hour,
            _ => u128::from(rng.pick(&[1u8, 2, 100, 101])),
        };
        let z = if rng.chance(50) { 100 + slot } else { u128::from(rng.pick(&[1u8, 2, 3, 101, 102])) };
        compose(bits, x, y, z)
    }

    fn evolve(&mut self, seed: u64, hour: i32, quiet: bool) -> bool {
        let mut rng = Rng::new(&[seed, self.table.index() as u64, u64::from(hour.unsigned_abs())]);
        let mut changed = false;
        self.refusal = match self.refusal {
            Some((coverage, left)) if left > 1 => Some((coverage, left - 1)),
            Some(_) => {
                changed = true;
                None
            }
            None if !quiet && rng.chance(2) => {
                changed = true;
                Some((rng.pick(&[Coverage::Truncated, Coverage::Unavailable, Coverage::NotRecorded]), 1 + rng.below(3) as u8))
            }
            None => None,
        };
        self.planned += 1;
        let early = self.planned <= EARLY;
        if self.shape.blind && early {
            self.refusal = Some((Coverage::NotRecorded, 1));
            changed = true;
        }
        if self.shape.scripted || self.shape.added {
            self.at = (seed, hour);
        }
        if self.shape.scripted {
            return true;
        }
        if self.table == TableId::SunkShips {
            if early || rng.chance(30) {
                self.sunk.push(sunk(hour, &mut rng));
                if self.sunk.len() > 8 {
                    self.sunk.remove(0);
                }
                changed = true;
            }
            return changed;
        }
        if self.shape.log {
            self.rows.clear();
            let appended = if self.shape.linked && early { 1 + rng.below(2) } else { rng.below(3) };
            for _ in 0..appended {
                let key = self.key(hour, &mut rng);
                let values = self.values(hour, &mut rng);
                self.rows.insert(key, values);
            }
            return true;
        }
        if self.shape.late && early {
            return changed;
        }
        let born = if self.rows.is_empty() { 3 } else { u64::from(self.rows.len() < 6 && rng.chance(10)) };
        for _ in 0..born {
            let key = self.key(hour, &mut rng);
            if !self.rows.contains_key(&key) {
                let values = self.values(hour, &mut rng);
                self.rows.insert(key, values);
                changed = true;
            }
        }
        if self.rows.len() > 1 && rng.chance(6) {
            let gone = self.rows.keys().nth(rng.below(self.rows.len() as u64) as usize).copied();
            if let Some(gone) = gone {
                self.rows.remove(&gone);
                changed = true;
            }
        }
        if !self.shape.settable.is_empty() {
            let keys: Vec<u128> = self.rows.keys().copied().collect();
            for key in keys {
                if rng.chance(15) {
                    let field = rng.pick(&self.shape.settable);
                    let kind = self.table.schema()[field];
                    let fresh = self.field_value(field, kind, hour, &mut rng);
                    if let Some(values) = self.rows.get_mut(&key)
                        && values[field] != fresh
                    {
                        values[field] = fresh;
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    fn rows(&self) -> TableRows {
        if filled::SCRIPTED.contains(&self.table) {
            return filled::rows(self.table, self.at.0, self.at.1);
        }
        if self.shape.scripted {
            return scripted::rows(self.table, self.at.0, self.at.1);
        }
        if self.table == TableId::SunkShips {
            return TableRows::SunkShips(vec![SunkShipsRow { entries: self.sunk.clone() }]);
        }
        let keys: Vec<u128> = self.rows.keys().copied().collect();
        let values: Vec<&Vec<Val>> = self.rows.values().collect();
        let rows = built(self.table, self.shape.set, &keys, &values)
            .or_else(|_| built(self.table, self.shape.set & !self.shape.nullable, &keys, &values))
            .or_else(|_| built(self.table, 0, &keys, &values))
            .unwrap_or_else(|_| TableRows::empty(self.table));
        let rows = distinct_slots(rows);
        if self.shape.added { filled::added(scripted::added(rows, self.at.0, self.at.1), self.at.0, self.at.1) } else { rows }
    }
}

fn put_rows(synthetic: &mut Synthetic, table: TableId, rows: &TableRows, coverage: Coverage) {
    let sample = Sample::FromReadBit;
    let written = match coverage {
        Coverage::Complete => synthetic.snapshot_rows(table, rows, None, true, sample),
        Coverage::Truncated if rows.is_empty() => synthetic.snapshot_rows(table, rows, None, true, sample),
        Coverage::Truncated => synthetic.snapshot_rows(table, rows, Some(1), true, sample),
        Coverage::Unavailable => synthetic.table::<TagNameRow>(table, Input::Unavailable { reason: WITHHELD, read: false, sample }),
        Coverage::NotRecorded => synthetic.table::<TagNameRow>(table, Input::NotRecorded { read: false, sample }),
    };
    written.unwrap();
}

fn distinct_slots(rows: TableRows) -> TableRows {
    match rows {
        TableRows::Countries(mut countries) => {
            let mut seen = BTreeSet::new();
            countries.retain(|country| seen.insert(country.canonical_slot));
            TableRows::Countries(countries)
        }
        rows => rows,
    }
}

pub fn is_log(table: TableId) -> bool {
    replay_data::rows::LOGS.contains(&table)
}

struct Generated {
    seed: u64,
    quiet: bool,
    tables: Vec<Generating>,
}

impl Generated {
    fn new(covering: &Covering) -> Self {
        Self { seed: covering.seed, quiet: covering.quiet, tables: covering.tables.iter().map(|&table| Generating::new(table)).collect() }
    }

    fn begin_run(&mut self) {
        for table in &mut self.tables {
            table.snapshotted = false;
        }
    }

    fn write(&mut self, synthetic: &mut Synthetic, hour: i32, planned: bool) {
        for table in &mut self.tables {
            if planned {
                let changed = table.evolve(self.seed, hour, self.quiet) || table.shape.added;
                let coverage = table.refusal.map_or(Coverage::Complete, |(coverage, _)| coverage);
                if !changed && !table.shape.log && table.snapshotted && coverage == Coverage::Complete {
                    synthetic.table::<TagNameRow>(table.table, Input::Same { read: true, sample: Sample::FromReadBit }).unwrap();
                    continue;
                }
                if changed || table.written.is_none() {
                    table.written = Some((table.rows(), coverage));
                } else if let Some((_, held)) = &mut table.written {
                    *held = coverage;
                }
            } else if table.shape.log {
                table.written = Some((TableRows::empty(table.table), Coverage::Complete));
            } else if table.snapshotted {
                synthetic.table::<TagNameRow>(table.table, Input::Same { read: true, sample: Sample::FromReadBit }).unwrap();
                continue;
            }
            let Some((rows, coverage)) = &table.written else { continue };
            let coverage = if planned { *coverage } else { Coverage::Complete };
            put_rows(synthetic, table.table, rows, coverage);
            table.snapshotted = !table.shape.log && coverage == Coverage::Complete;
        }
    }
}

pub fn recording(units: u32, mut write: impl FnMut(&mut Synthetic, u32)) -> Recording {
    Recording::generate(&[(0, units * replay_columnar::envelope::UNIT_ORDINALS)], |synthetic, _, ordinal| write(synthetic, ordinal))
}

pub fn recording_runs(runs: &[(i32, u32)], write: impl FnMut(&mut Synthetic, u32, u32)) -> Recording {
    Recording::generate(runs, write)
}

pub type Buckets = BTreeMap<i64, BTreeMap<u64, crate::level::Bucket>>;

fn content(sum: &crate::level::Sum) -> bool {
    use widget_data::model::series::flag;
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
    use widget_data::model::{Cell, Column, RowKey, Table};
    let mut table = Table::new(crate::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    if let Some(why) = &countries.missing {
        return crate::State::refused(&table, why);
    }
    let t = &countries.table;
    let cell = |row: usize, key: &str| t.column(key).map_or(Cell::Empty, |c| t.cell(row, c).clone());
    let n = |v: i64| Cell::Value(widget_data::Value::known(widget_data::Fixed::from(v)));
    for (row, held) in t.rows().iter().enumerate() {
        let Some((tag, slot)) = held.key.as_str().split_once('#').and_then(|(tag, slot)| Some((tag.to_owned(), slot.parse::<u32>().ok()?))) else { continue };
        let tag_cell = Cell::Text(widget_data::TextValue::Known(widget_data::Text::new(tag.as_str()).expect("a made-up tag")));
        let cells = vec![cell(row, crate::NAME.key), cell(row, crate::PAINT.key), cell(row, crate::ART.key), tag_cell, n(i64::from(slot)), n(i64::from(first)), Cell::Empty];
        table.push(RowKey::new(format!("{tag}#{slot}@{first}")), cells).expect("one row per holder");
    }
    crate::State::new(table)
}

pub fn missing_names(known: &[(&str, &str)], why: &str) -> crate::Names {
    struct Missing(std::collections::BTreeMap<String, String>, String);
    impl crate::NameSource for Missing {
        fn lookup(&self, key: &str) -> Result<Option<String>, String> {
            Ok(self.0.get(key).cloned())
        }
        fn withheld(&self, key: &str) -> Option<String> {
            (!self.0.contains_key(key)).then(|| self.1.clone())
        }
        fn present(&self, _key: &str) -> Option<bool> {
            Some(true)
        }
        fn holds(&self, key: &str) -> bool {
            self.0.contains_key(key)
        }
        fn digest(&self, hash: &mut blake3::Hasher) {
            hash.update(format!("{:?}{}", self.0, self.1).as_bytes());
        }
    }
    let known = known.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect();
    crate::Names::with_source(std::sync::Arc::new(Missing(known, why.to_owned())))
}

pub fn withholding_names(known: &[(&str, &str)], withheld: &[(&str, &str)]) -> crate::Names {
    struct Withholding(std::collections::BTreeMap<String, String>, std::collections::BTreeMap<String, String>);
    impl crate::NameSource for Withholding {
        fn lookup(&self, key: &str) -> Result<Option<String>, String> {
            match self.0.get(key) {
                Some(text) => match self.1.iter().find(|(withheld, _)| text.contains(&format!("${withheld}$"))) {
                    Some((_, why)) => Err(why.clone()),
                    None => Ok(Some(text.clone())),
                },
                None => Ok(None),
            }
        }
        fn withheld(&self, key: &str) -> Option<String> {
            self.1.get(key).cloned()
        }
        fn present(&self, key: &str) -> Option<bool> {
            Some(self.0.contains_key(key) || self.1.contains_key(key))
        }
        fn requires_argument(&self, key: &str, name: &str, _args: &[(&str, crate::Arg<'_>)]) -> Option<bool> {
            Some(self.0.get(key).is_some_and(|text| text.contains(&format!("${name}$"))))
        }
        fn digest(&self, hash: &mut blake3::Hasher) {
            hash.update(format!("{:?}{:?}", self.0, self.1).as_bytes());
        }
    }
    let owned = |pairs: &[(&str, &str)]| pairs.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect();
    crate::Names::with_source(std::sync::Arc::new(Withholding(owned(known), owned(withheld))))
}
