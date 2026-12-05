use dataset::testing::{Begin, Campaign, Coverage, HourPlan, Op, Plan, RunPlan, plans};
use dataset::{Dataset, Instance, Registration, State, StateCodec};
use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use replay_data::rows::TableId;
use timeline::{Cache, Span};
use widget_core::Value;
use widget_core::model::{Cell, RowKey};

use crate::Cost;
use crate::carried::Carrying;
use crate::drive::{Feed, Folding, Readers};
use crate::testing::{Chunking, assert_pin, check_dataset, check_units, countries_campaign, dir, fixed_campaign, hourly, instances_of, job_units, key, same, seeded};

fn all_units() -> Vec<(Registration, Instance)> {
    catalogue::datasets()
        .chain(std::iter::once(Registration::Stream(&DIARY_SET)))
        .flat_map(|registration| instances_of(registration.descriptor()).into_iter().map(move |instance| (registration, instance)))
        .collect()
}

static DIARY: dataset::Descriptor = dataset::Descriptor {
    name: "test.factory-diary",
    version: 1,
    title: "Factory diary",
    shape: dataset::Shape::Log,
    key: "One occurrence for each country slot's first military count of the stretch, amended by every later count",
    columns: &[dataset::ColumnSpec::new("military", dataset::CellKind::Value, "The slot's military count"), dataset::ColumnSpec::new("slot", dataset::CellKind::Value, "The slot").indexed()],
    cadence: dataset::Cadence::Hourly,
    content: false,
    params: &[],
    missing: "Dark while factories are not complete or no session recorded",
};

static DIARY_SET: dataset::StreamDataset = dataset::StreamDataset {
    descriptor: &DIARY,
    inputs: &[dataset::fold::Input { table: TableId::CountryFactories, columns: &["military_total_raw"], keyed: false }],
    kind: dataset::Kind::Log,
    seed: dataset::Seed::RunStart,
    open: |_, _| Box::new(Diary { out: dataset::log::LogOut::new(&DIARY), born: std::collections::BTreeMap::new() }),
};

struct Diary {
    out: dataset::log::LogOut,
    born: std::collections::BTreeMap<u64, i32>,
}

impl dataset::Stream for Diary {
    fn hour(&mut self, at: &dataset::Hour<'_>) {
        self.out.begin(at.hour);
        if at.fresh {
            self.born.clear();
        }
        let factories = at.input(0);
        if !factories.complete() {
            self.out.dark(dataset::stream::Dark::Blind(std::sync::Arc::from(factories.refusal(TableId::CountryFactories))));
            return;
        }
        self.out.lit();
        let column = dataset::fold::column(TableId::CountryFactories, "military_total_raw");
        let rows = if factories.whole { factories.rows() } else { factories.touched() };
        for (slot, key) in rows {
            let id = u64::try_from(key).unwrap_or(u64::MAX);
            let cells = vec![factories.number(column, slot).map_or(Cell::Empty, Cell::Int), Cell::Empty];
            match self.born.get(&id) {
                Some(&born) => self.out.amend(dataset::log::Amendment { born, id, index: Vec::new(), cells: cells.clone(), children: vec![dataset::log::Child { hour: at.hour, cells, named: None }] }),
                None => {
                    self.born.insert(id, at.hour);
                    self.out.born(dataset::log::Birth { id, index: vec![(1, id % 7)], cells, children: Vec::new() });
                }
            }
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.out.dark(dataset::stream::Dark::Gap(std::sync::Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}

pub(crate) fn instances() -> Vec<(&'static Dataset, Instance)> {
    all_units()
        .into_iter()
        .filter_map(|(registration, instance)| match registration {
            Registration::Chain(dataset) => Some((dataset, instance)),
            Registration::Stream(_) => None,
        })
        .collect()
}

const DERIVED: &[(TableId, u32)] = &[(TableId::SupplyHealth, 2)];

pub(crate) fn check(plan: &Plan, cuts: &[u8], kill: (bool, u8, u8)) -> Result<(), TestCaseError> {
    let cuts: Vec<i32> = cuts.iter().map(|&c| i32::from(c)).collect();
    let kill = kill.0.then_some((kill.1, kill.2));
    check_units(&plan.write_with_derived(DERIVED), &all_units(), &Chunking { cuts: &cuts, order: &[], kill, commit: 5 }).map_err(TestCaseError::fail)
}

fn at_stretch_starts(mut plan: Plan, mut cuts: Vec<u8>, boundary: bool, renew: bool) -> (Plan, Vec<u8>) {
    let renewals = [Op::SubjectRenew { overlord: 0, subject: 1, back: 5 }, Op::SubjectRenew { overlord: 0, subject: 0, back: 0 }];
    let segment = 1i32 << dataset::stream::SEGMENT_SHIFT;
    let first_hour = plan.first_hour();
    let mut offset = 0i32;
    for (index, run) in plan.runs.iter_mut().enumerate() {
        if index > 0 {
            if renew {
                run.after = 0;
            }
            offset += i32::from(run.after);
            if boundary && let Ok(cut) = u8::try_from(offset) {
                cuts.push(cut);
            }
            if renew && let Some(first) = run.hours.first_mut() {
                first.ops.splice(0..0, renewals);
            }
        }
        if renew {
            let start = first_hour + offset;
            let at = (start + segment - 1).div_euclid(segment) * segment - start;
            if let Some(hour) = usize::try_from(at).ok().and_then(|at| run.hours.get_mut(at)) {
                hour.ops.splice(0..0, renewals);
            }
        }
        offset += i32::try_from(run.hours.len()).unwrap_or(0);
    }
    (plan, cuts)
}

fn cases() -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(48)
}

const SHARDS: usize = 24;

fn shard(of: usize) -> Vec<(Registration, Instance)> {
    all_units().into_iter().enumerate().filter(|(at, _)| at % SHARDS == of).map(|(_, unit)| unit).collect()
}

macro_rules! stored_state {
    ($($name:ident: $of:expr),* $(,)?) => {
        proptest! {
            #![proptest_config(ProptestConfig { cases: cases(), failure_persistence: None, ..ProptestConfig::default() })]
            $(
                #[test]
                fn $name(plan in plans(), cuts in proptest::collection::vec(any::<u8>(), 0..4), order in proptest::collection::vec(any::<u8>(), 0..5), kill in (any::<bool>(), any::<u8>(), any::<u8>()), commit in 1u8..12, boundary in any::<bool>(), renew in any::<bool>()) {
                    let (plan, cuts) = at_stretch_starts(plan, cuts, boundary, renew);
                    let cuts: Vec<i32> = cuts.into_iter().map(i32::from).collect();
                    let kill = kill.0.then_some((kill.1, kill.2));
                    check_units(&plan.write_with_derived(DERIVED), &shard($of), &Chunking { cuts: &cuts, order: &order, kill, commit }).map_err(TestCaseError::fail)?;
                }
            )*
        }
    };
}

stored_state! {
    a_datasets_stored_state_is_a_function_of_the_recording_0: 0,
    a_datasets_stored_state_is_a_function_of_the_recording_1: 1,
    a_datasets_stored_state_is_a_function_of_the_recording_2: 2,
    a_datasets_stored_state_is_a_function_of_the_recording_3: 3,
    a_datasets_stored_state_is_a_function_of_the_recording_4: 4,
    a_datasets_stored_state_is_a_function_of_the_recording_5: 5,
    a_datasets_stored_state_is_a_function_of_the_recording_6: 6,
    a_datasets_stored_state_is_a_function_of_the_recording_7: 7,
    a_datasets_stored_state_is_a_function_of_the_recording_8: 8,
    a_datasets_stored_state_is_a_function_of_the_recording_9: 9,
    a_datasets_stored_state_is_a_function_of_the_recording_10: 10,
    a_datasets_stored_state_is_a_function_of_the_recording_11: 11,
    a_datasets_stored_state_is_a_function_of_the_recording_12: 12,
    a_datasets_stored_state_is_a_function_of_the_recording_13: 13,
    a_datasets_stored_state_is_a_function_of_the_recording_14: 14,
    a_datasets_stored_state_is_a_function_of_the_recording_15: 15,
    a_datasets_stored_state_is_a_function_of_the_recording_16: 16,
    a_datasets_stored_state_is_a_function_of_the_recording_17: 17,
    a_datasets_stored_state_is_a_function_of_the_recording_18: 18,
    a_datasets_stored_state_is_a_function_of_the_recording_19: 19,
    a_datasets_stored_state_is_a_function_of_the_recording_20: 20,
    a_datasets_stored_state_is_a_function_of_the_recording_21: 21,
    a_datasets_stored_state_is_a_function_of_the_recording_22: 22,
    a_datasets_stored_state_is_a_function_of_the_recording_23: 23,
}

#[test]
fn every_catalogued_unit_is_in_exactly_one_shard_of_the_stored_state_property() {
    let all = all_units().len();
    let sharded: usize = (0..SHARDS).map(|of| shard(of).len()).sum();
    assert_eq!(sharded, all, "the shards of the stored-state property cover every catalogued unit once");
    assert!((0..SHARDS).all(|of| !shard(of).is_empty()), "no shard is empty: {all} units over {SHARDS} shards");
}

fn day(mut hours: Vec<HourPlan>) -> Vec<HourPlan> {
    hours.resize(24, HourPlan::recorded(Vec::new()));
    hours
}

fn states_of(plan: &Plan, name: &str) -> Vec<State> {
    let campaign = plan.write();
    let (dataset, instance) = instances().into_iter().find(|(_, i)| i.to_string() == name).expect("an instance the property bakes");
    hourly(&campaign, dataset, &instance)
}

fn cell<'a>(state: &'a State, key: &str, column: &str) -> &'a Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("no row {key} in {:?}", state.table.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
    state.table.cell(row, state.table.column(column).unwrap_or_else(|| panic!("no column {column}")))
}

const FACTORIES: &str = "world.factories";
const ARMY: &str = "land.army?count=owner&parts=line";

#[test]
fn catalogue_enumeration_covers_every_registered_dataset_and_its_parameter_choices() {
    let listed: Vec<String> = all_units().into_iter().map(|(_, instance)| instance.to_string()).collect();
    for registration in catalogue::datasets() {
        for instance in instances_of(registration.descriptor()) {
            assert!(listed.contains(&instance.to_string()), "{instance} is missing from the property's catalogued units");
        }
    }
    assert!(listed.contains(&"land.army?count=owner&parts=none".to_owned()));
    assert!(listed.contains(&"land.army?count=host&parts=equipment".to_owned()));
    assert!(listed.contains(&"world.factories".to_owned()));
    assert!(listed.contains(&"world.countries".to_owned()));
    assert!(listed.contains(&"world.score".to_owned()));
    assert!(listed.contains(&"diplomacy.subjects".to_owned()));
    assert!(listed.contains(&"economy.market-ledger".to_owned()), "the property bakes log datasets too");
    assert!(listed.contains(&"test.factory-diary".to_owned()), "and a log that amends and children its occurrences on the generated campaigns");
}

#[test]
fn check_dataset_rejects_a_fold_whose_seeded_state_differs_from_continuous() {
    struct Drift {
        shown: dataset::Shown<u32>,
        calls: i64,
    }
    impl dataset::Fold for Drift {
        fn hour(&mut self, _: &dataset::Hour<'_>) {
            self.calls += 1;
            self.shown.set(1, RowKey::from("A"), vec![Cell::Value(Value::known(widget_core::Fixed::from(self.calls)))]);
        }
        fn gap(&mut self, why: &str) {
            self.shown.refuse(Some(std::sync::Arc::from(why)));
        }
        fn take(&mut self, out: &mut Vec<u8>) -> bool {
            self.shown.take(out)
        }

        fn settle(&mut self) -> bool {
            self.shown.settle()
        }
        fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
            self.shown.take_day(out)
        }
        fn fault(&self) -> Option<&str> {
            None
        }
        fn shown(&self) -> &State {
            self.shown.shown()
        }
    }
    static DRIFT: Dataset = Dataset {
        descriptor: &dataset::factories::FACTORIES,
        inputs: &[],
        stored: dataset::Stored::Chain,
        seed: dataset::Seed::HourBefore,
        series: false,
        open: |_, _| Box::new(Drift { shown: dataset::Shown::new(vec![widget_core::model::Column::new("calls", "Calls")]), calls: 0 }),
    };
    let campaign = Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new()); 4])]).write();
    let registration = Registration::Chain(&DRIFT);
    let instance = DRIFT.descriptor.instance(DRIFT.descriptor.defaults());
    let err = check_dataset(&campaign, registration, &instance, &[2]).expect_err("a fold whose seeded state differs from continuous must fail check_dataset");
    assert!(err.contains("continuous against seeded"), "unexpected failure: {err}");
}

#[test]
fn gap_clears_pending_daily_rows() {
    let hours = day(vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(vec![Op::Hold { slot: 0, number: 0 }, Op::Factories { slot: 0, military: Some(7) }]), HourPlan::gap(), HourPlan::recorded(vec![Op::Release { slot: 0, number: 0 }])]);
    check(&Plan { begin: Begin::Empty, ..Plan::new(vec![RunPlan::new(hours)]) }, &[], (false, 0, 0)).unwrap();
}

#[test]
fn new_run_uses_its_own_names() {
    let first = RunPlan { tags: [0, 1, 2], tokens: [0, 1], ..RunPlan::new(vec![HourPlan::recorded(Vec::new()); 3]) };
    let second = RunPlan { tags: [1, 0, 2], tokens: [2, 2], ..RunPlan::new(vec![HourPlan::recorded(Vec::new()); 3]) };
    let plan = Plan { content: Some(dataset::testing::Content { renamed: 200, unknown: None }), ..Plan::new(vec![first, second]) };
    let army = states_of(&plan, ARMY);
    assert!(army[4].table.position(&RowKey::from("BBB#0")).is_some(), "in the second run tag number 0 is BBB");
    assert!(army[1].table.column("part:group:infantry").is_some() && army[4].table.column("part:group:infantry").is_none(), "in the second run token 0 is no longer infantry");
    assert!(not_recorded_naming(cell(&army[4], "BBB#0", "battalions"), "artillery"), "it is artillery, which the content does not class: {:?}", cell(&army[4], "BBB#0", "battalions"));
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn unavailable_holder_is_not_reused() {
    let hours = vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(vec![Op::Factories { slot: 0, military: Some(9) }]).covered(TableId::TagHolders, Coverage::Unavailable)];
    let plan = Plan::new(vec![RunPlan::new(hours)]);
    let factories = states_of(&plan, FACTORIES);
    assert!(factories[1].table.is_empty(), "no reading is attributed while who holds what is not recorded");
    assert!(factories[1].missing.as_deref().is_some_and(|why| why.contains(dataset::testing::WITHHELD)), "the rows say why: {:?}", factories[1].missing);
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn army_shape_tracks_coverage() {
    let hours = vec![
        HourPlan::recorded(vec![Op::Mix { slot: 0, token: 1, battalions: None }, Op::Mix { slot: 0, token: 0, battalions: Some(6) }, Op::Total { slot: 0, battalions: Some(Some(6)) }]).covered(TableId::ArmyMix, Coverage::Truncated),
        HourPlan::recorded(Vec::new()),
        HourPlan::gap(),
        HourPlan::recorded(Vec::new()),
    ];
    let plan = Plan { content: Some(dataset::testing::Content { renamed: 200, unknown: None }), ..Plan::new(vec![RunPlan::new(hours)]) };
    let army = states_of(&plan, ARMY);
    assert_eq!(cell(&army[1], "AAA#0", "part:group:infantry"), &Cell::Value(Value::known(widget_core::Fixed::from(6))), "once the mix is complete the breakdown is recorded");
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn unplaced_survives_recovery() {
    let hours = vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(vec![Op::Factories { slot: 4, military: Some(3) }]).covered(TableId::CountryFactories, Coverage::Truncated), HourPlan::recorded(Vec::new())];
    let plan = Plan::new(vec![RunPlan::new(hours)]);
    let factories = states_of(&plan, FACTORIES);
    assert_eq!(dataset::rows::population(&factories[2]).unplaced, 1, "the reading of a slot nobody holds is counted once the table is whole again");
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn refused_hour_has_no_part_columns() {
    let hours = vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(Vec::new()).covered(TableId::TagHolders, Coverage::Truncated), HourPlan::recorded(Vec::new()).covered(TableId::TagHolders, Coverage::Truncated)];
    check(&Plan::new(vec![RunPlan::new(hours)]), &[], (false, 0, 0)).unwrap();
}

#[test]
fn unplaced_survives_empty_population() {
    let plan = Plan {
        begin: Begin::Unheld,
        ..Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(vec![Op::Unknown(true)]), HourPlan::recorded(vec![Op::Unknown(false)]).covered(TableId::ArmyMix, Coverage::Unavailable)])])
    };
    for name in [ARMY, FACTORIES] {
        let states = states_of(&plan, name);
        assert!(states[0].table.is_empty(), "{name}: no reading has a holder");
        let (placed, unknown) = (dataset::rows::population(&states[0]), dataset::rows::population(&states[1]));
        assert_eq!((placed.unplaced, placed.refused.is_some()), (2, false), "{name}: an empty table still says two readings were not placed");
        assert_eq!((unknown.unplaced, unknown.refused.is_some()), (2, true), "{name}: and that the count is a floor while a holder is unknown");
    }
    let army = dataset::rows::population(&states_of(&plan, ARMY)[2]);
    assert_eq!(army.unplaced, 2);
    assert!(army.breakdown.as_ref().is_some_and(|why| why.as_str().contains(dataset::testing::WITHHELD)), "with no placed row, the mix table's own coverage says why the breakdown is missing: {:?}", army.breakdown);
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn land_army_stored_bytes_and_version_pin() {
    let planned = fixed_campaign();
    let wide = countries_campaign(40, 100);
    let registration = Registration::Chain(&dataset::army::DATASET);
    let owner = dataset::army::ARMY.instance(dataset::army::ARMY.defaults());
    let host = dataset::army::ARMY.instance(dataset::army::ARMY.params([("count", "host")]).unwrap());
    let line = dataset::army::ARMY.instance(dataset::army::ARMY.params([("parts", "line")]).unwrap());
    check_dataset(&planned, registration, &owner, &[50, 120]).unwrap();
    check_dataset(&planned, registration, &host, &[50, 120]).unwrap();
    check_dataset(&planned, registration, &line, &[50, 120]).unwrap();
    assert_pin(&planned, registration, &owner, &[50, 120], 12, "88533 bytes fe10438222d22d80f287b707f6f643e5c25574f2b9547f512471659d9d08b827");
    assert_pin(&planned, registration, &host, &[50, 120], 12, "72907 bytes f726b4776fb74dcc3ac76f53ea5ee63a71248aaf47d99beca5664db0cb4b0ce2");
    assert_pin(&planned, registration, &line, &[50, 120], 12, "109713 bytes fae96737d3116bdfefef7cfee597a54f7d085ae5a6913fa9e910cb932a427b0e");
    assert_pin(&wide, registration, &owner, &[45], 12, "40661 bytes 11679ff54d331b9b311c7b670c2804a23510d1238c7162d4327a92270202dc5a");
    assert_pin(&wide, registration, &host, &[45], 12, "39402 bytes 436bf15e13989823d5d60cdfb32c42c26fb631cb2e8264dd1e769beca04e8ec4");
}

#[test]
fn world_factories_stored_bytes_and_version_pin() {
    let planned = fixed_campaign();
    let wide = countries_campaign(40, 100);
    let registration = Registration::Chain(&dataset::factories::DATASET);
    let instance = dataset::factories::FACTORIES.instance(dataset::factories::FACTORIES.defaults());
    check_dataset(&planned, registration, &instance, &[50, 120]).unwrap();
    assert_pin(&planned, registration, &instance, &[50, 120], 13, "102059 bytes 724a912816ad2e1a179d16451c9d7f606249d9e1a8ad856cbf1d4203e307f2f2");
    assert_pin(&wide, registration, &instance, &[45], 13, "209759 bytes ad5e5a8ed298eab6a9295bea398af59d3cce3e24f02859d9da6ded0518e469ca");
}

#[test]
fn world_countries_stored_bytes_and_version_pin() {
    let planned = fixed_campaign();
    let wide = countries_campaign(40, 100);
    let registration = Registration::Chain(&dataset::countries::DATASET);
    let instance = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
    check_dataset(&planned, registration, &instance, &[50, 120]).unwrap();
    assert_pin(&planned, registration, &instance, &[50, 120], 1, "12718 bytes e1f56da2daf086c4f90705131e77855f7f54213cddd772a381b1516f7f6290ed");
    assert_pin(&wide, registration, &instance, &[45], 1, "13361 bytes 5d70a872444374df5c9789d29e86db16151958d9950763696e1a69cb80511eb8");
}

fn alone(campaign: &Campaign, dataset: &'static Dataset, instance: &Instance) -> Vec<State> {
    use replay_recording::cells::TableReader;
    let mut fold = (dataset.open)(instance, &campaign.facts);
    let mut readers: Vec<TableReader> = dataset
        .inputs
        .iter()
        .map(|input| {
            let columns: Vec<usize> = input.columns.iter().map(|name| dataset::fold::column(input.table, name)).collect();
            let mut reader = TableReader::new(&campaign.recording, 0, input.table, Some(&columns)).unwrap();
            if input.keyed {
                reader.index_keys();
            }
            reader.seek(&campaign.recording, 0).unwrap();
            reader
        })
        .collect();
    let map: Vec<usize> = (0..readers.len()).collect();
    let mut before = vec![None; readers.len()];
    campaign
        .hours()
        .map(|hour| {
            if hour > campaign.span.first() {
                readers.iter_mut().for_each(|reader| assert!(reader.step(&campaign.recording).unwrap()));
            }
            fold.hour(&dataset::Hour::new(hour, hour == campaign.span.first(), &readers, &map, &before));
            fold.take(&mut Vec::new());
            before.iter_mut().zip(&readers).for_each(|(b, r)| *b = Some(r.status()));
            fold.shown().clone()
        })
        .collect()
}

#[test]
fn a_fold_alone_shows_what_it_shows_in_a_job() {
    let campaign = countries_campaign(12, 100);
    for (dataset, instance) in instances() {
        for ((hour, a), b) in campaign.hours().zip(alone(&campaign, dataset, &instance)).zip(hourly(&campaign, dataset, &instance)) {
            same("a fold holding its own holders against one lent the job's", &instance, hour, &a, &b).unwrap();
        }
    }
}

#[test]
fn a_killed_job_resumes_over_a_committed_prefix() {
    let hours = (0..30u8).map(|n| HourPlan::recorded(vec![Op::Factories { slot: 0, military: Some(n % 7) }])).collect();
    let campaign = Plan::new(vec![RunPlan::new(hours)]).write_with_derived(DERIVED);
    let root = dir();
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let chunk = campaign.span;
    let units = all_units();
    job_units(&cache, &campaign, &units, chunk, Some(chunk.first() + 20), 4).unwrap();
    for (_, instance) in instances() {
        let cursor = cache.open(&key(&instance, chunk), chunk, StateCodec::default()).unwrap().expect("the killed unit is stored");
        let through = cursor.frontier().fine_through;
        assert!(through >= chunk.first() + 4 && through < chunk.last(), "{instance}: the kill left a committed prefix to resume over, through {through}");
    }
    job_units(&cache, &campaign, &units, chunk, None, 4).unwrap();
    for ((dataset, instance), hour) in instances().into_iter().flat_map(|unit| campaign.hours().map(move |hour| (unit.clone(), hour))) {
        let mut cursor = cache.open(&key(&instance, chunk), chunk, StateCodec::default()).unwrap().unwrap();
        cursor.seek(hour).unwrap();
        assert_eq!(**cursor.state().unwrap(), seeded(&campaign, dataset, &instance, hour), "{instance} hour {hour}");
    }
}

fn job_states(campaign: &Campaign, registered: &[&'static Dataset], hours: std::ops::RangeInclusive<i32>) -> Vec<State> {
    let mut folds: Vec<Folding> = registered.iter().map(|d| Folding::open(Registration::Chain(d), &d.descriptor.instance(d.descriptor.defaults()), &campaign.facts)).collect();
    let mut feed = Readers::new(&campaign.recording, &campaign.stretches, registered, &campaign.facts);
    let mut costs = vec![Cost::default(); folds.len()];
    hours
        .map(|hour| {
            feed.hour(hour, &mut folds, &mut costs).unwrap();
            for fold in &mut folds {
                fold.chain().take(&mut Vec::new());
            }
            folds[0].chain().shown().clone()
        })
        .collect()
}

fn factories_campaign(hours: u32) -> Campaign {
    use dataset::testing::{recording, snapshot};
    use replay_data::rows::CountryFactoriesRow;
    let recording = recording(1, |synthetic, hour| {
        let rows = [CountryFactoriesRow { country: 100, military_total_raw: 100_000, naval_total_raw: i64::from(hour + 1) * 100_000, ..Default::default() }];
        snapshot(synthetic, TableId::CountryFactories, &rows);
    });
    let last = i32::try_from(hours).unwrap() - 1;
    Campaign { facts: dataset::Facts::default(), recording, stretches: vec![(0, 0, last)], span: Span::new(0, last).unwrap(), witnessed: std::collections::BTreeMap::new() }
}

#[test]
fn a_fold_sees_the_same_touched_rows_beside_a_fold_reading_other_columns() {
    let campaign = factories_campaign(6);
    let alone = job_states(&campaign, &[&crate::test_fold::MILITARY], campaign.hours());
    let beside = job_states(&campaign, &[&crate::test_fold::MILITARY, &crate::test_fold::NAVAL], campaign.hours());
    for (hour, (a, b)) in campaign.hours().zip(alone.iter().zip(&beside)) {
        assert_eq!(cell(a, "T1#1", "touched"), cell(b, "T1#1", "touched"), "hour {hour}: a fold reading military sees the rows touched in its own column, beside a fold reading naval or alone");
    }
    assert_eq!(cell(&alone[3], "T1#1", "touched"), &Cell::Value(Value::Zero), "a naval-only write touches no military row");
}

fn refusal(job: impl FnOnce()) -> String {
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).expect_err("an undeclared holder read is refused");
    caught.downcast_ref::<String>().cloned().or_else(|| caught.downcast_ref::<&str>().map(|s| (*s).to_owned())).unwrap_or_default()
}

#[test]
fn an_undeclared_holder_read_is_refused_in_every_job_composition() {
    let campaign = Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new()); 2])]).write();
    let alone = refusal(|| drop(job_states(&campaign, &[&crate::test_fold::PEEKS], campaign.hours())));
    let beside = refusal(|| drop(job_states(&campaign, &[&crate::test_fold::PEEKS, &dataset::army::DATASET], campaign.hours())));
    for (composition, why) in [("alone", &alone), ("beside army", &beside)] {
        assert!(why.contains("declares"), "{composition}: refused by name: {why}");
    }
    assert_eq!(alone, beside, "the same refusal in every composition");
}

#[test]
fn partial_holder_declarations_and_undeclared_values_cannot_observe_a_neighbour() {
    let held = Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new()); 2])]).write();
    let factories = factories_campaign(6);
    let cases: [(&str, &Campaign, &'static Dataset, &'static Dataset); 3] = [
        ("the holder tables declared with no columns, beside army", &held, &crate::test_fold::PARTIAL_HOLDERS, &dataset::army::DATASET),
        ("military declared and naval read, beside a fold declaring naval", &factories, &crate::test_fold::READS_NAVAL, &crate::test_fold::NAVAL),
        ("a holder's tag read undeclared, beside army", &held, &crate::test_fold::READS_TAG, &dataset::army::DATASET),
    ];
    for (case, campaign, fold, neighbour) in cases {
        let alone = refusal(|| drop(job_states(campaign, &[fold], campaign.hours())));
        let beside = refusal(|| drop(job_states(campaign, &[fold, neighbour], campaign.hours())));
        assert!(alone.contains("declare"), "{case}: refused by name alone: {alone}");
        assert_eq!(alone, beside, "{case}: the same refusal beside a neighbour that declares what the fold did not");
    }
}

#[test]
fn run_start_warmup_drains_day_history_at_day_boundaries() {
    let campaign = Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new()); 300])]).write();
    let churning = crate::test_fold::Churning::new();
    let shown = std::sync::Arc::clone(&churning.shown);
    let mut folds = [Folding::Chain(Box::new(churning))];
    let mut feed = Readers::new(&campaign.recording, &campaign.stretches, &[&crate::test_fold::RUN_START], &campaign.facts);
    feed.hour(campaign.span.last(), &mut folds, &mut [Cost::default()]).unwrap();
    let records = shown.lock().unwrap().day_records();
    assert!(records <= 48, "a row came and went every hour of a 300-hour warm-up and the day still holds {records} records");
}

#[test]
fn the_fixed_campaign_rekeys_slot_five_in_both_continuous_and_seeded_reads() {
    let campaign = countries_campaign(40, 100);
    for (dataset, instance) in instances() {
        let states = hourly(&campaign, dataset, &instance);
        let index = usize::try_from(61 - campaign.span.first()).unwrap();
        same("continuous against seeded", &instance, 61, &states[index], &seeded(&campaign, dataset, &instance, 61)).unwrap();
        if dataset.descriptor.name == dataset::army::ARMY.name || dataset.descriptor.name == dataset::factories::FACTORIES.name {
            assert!(states[index].table.position(&RowKey::from("T006#5")).is_some(), "{instance}: slot 5 holds T006 from hour 60: {:?}", states[index].table.rows().iter().map(|r| r.key.as_str()).take(8).collect::<Vec<_>>());
        }
    }
}

#[test]
fn switching_factory_readings_replaces_every_figure_in_the_slot() {
    let hours = vec![
        HourPlan::recorded(vec![Op::Twin { slot: 0, on: true }, Op::TwinFactories { slot: 0, military: Some(4) }]),
        HourPlan::recorded(vec![Op::Factories { slot: 0, military: None }, Op::TwinFactories { slot: 0, military: Some(5) }]),
        HourPlan::recorded(Vec::new()),
    ];
    let plan = Plan::new(vec![RunPlan::new(hours)]);
    let factories = states_of(&plan, FACTORIES);
    let known = |n: i64| Cell::Value(Value::known(widget_core::Fixed::from(n)));
    assert_eq!(cell(&factories[1], "AAA#0", "military.built"), &known(5), "slot 0 now shows the second id's military count");
    assert_eq!(cell(&factories[1], "AAA#0", "civilian.built"), &known(dataset::testing::TWIN_CIVILIAN), "and its civilian count, not the first id's");
    check(&plan, &[], (false, 0, 0)).unwrap();
}

fn grouped(hours: Vec<HourPlan>) -> Plan {
    let mut hours = hours;
    hours[0].ops.extend((0..2).map(|slot| Op::Total { slot, battalions: Some(Some(3)) }));
    Plan { content: Some(dataset::testing::Content { renamed: 200, unknown: None }), ..Plan::new(vec![RunPlan::new(hours)]) }
}

fn not_recorded_naming(cell: &Cell, what: &str) -> bool {
    matches!(cell, Cell::Value(Value::NotRecorded(why)) if why.as_str().contains(what))
}

#[test]
fn a_rewritten_mix_token_moves_its_battalions_at_the_recorded_hour() {
    let plan = grouped(vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(vec![Op::Spell { token: 0, literal: 1 }]), HourPlan::recorded(Vec::new())]);
    let army = states_of(&plan, ARMY);
    assert!(army[0].table.column("part:group:infantry").is_some(), "token 0 is infantry at first");
    for at in [1, 2] {
        assert!(army[at].table.column("part:group:infantry").is_none(), "hour {at}: token 0 is spelled armour now, so no row is counted as infantry");
        assert_eq!(cell(&army[at], "AAA#0", "part:group:armour"), &Cell::Value(Value::known(widget_core::Fixed::from(3))), "hour {at}: slot 0's three battalions moved with the spelling");
    }
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn an_unavailable_dictionary_leaves_line_battalions_not_recorded_by_name_and_withholds_their_groups() {
    let plan = grouped(vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(Vec::new()).covered(TableId::LexicalTokens, Coverage::Unavailable), HourPlan::recorded(Vec::new())]);
    let army = states_of(&plan, ARMY);
    let known = |n: i64| Cell::Value(Value::known(widget_core::Fixed::from(n)));
    assert_eq!(cell(&army[0], "AAA#0", "battalions"), &known(3));
    assert!(not_recorded_naming(cell(&army[1], "AAA#0", "battalions"), "Unresolved sub-unit token 0"), "a sub-unit whose spelling is not witnessed cannot be told a line battalion: {:?}", cell(&army[1], "AAA#0", "battalions"));
    assert!(army[1].table.column("part:group:infantry").is_none(), "no battalion is assigned to a group whose spelling is not witnessed");
    assert_eq!(cell(&army[2], "AAA#0", "battalions"), &known(3), "line battalions come back with the dictionary");
    assert!(army[2].table.column("part:group:infantry").is_some(), "and so does the group");
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn truncated_dictionary_groups_only_the_tokens_witnessed_this_hour() {
    let truncated = || HourPlan::recorded(Vec::new()).covered(TableId::LexicalTokens, Coverage::Truncated);
    let plan = grouped(vec![HourPlan::recorded(Vec::new()), truncated(), truncated(), HourPlan::recorded(Vec::new())]);
    let army = states_of(&plan, ARMY);
    let known = |n: i64| Cell::Value(Value::known(widget_core::Fixed::from(n)));
    assert!(not_recorded_naming(cell(&army[1], "AAA#0", "battalions"), "Unresolved sub-unit token 0"), "hour 1 witnesses only token 1, so token 0 is named by no sub-unit");
    assert!(army[1].table.column("part:group:infantry").is_none(), "and its battalions are named by no group");
    assert_eq!((cell(&army[1], "BBB#1", "battalions"), cell(&army[1], "BBB#1", "part:group:armour")), (&known(3), &known(3)), "token 1 is witnessed at hour 1");
    assert!(army[2].table.column("part:group:armour").is_none(), "hour 2 is read only in part with the same count, but witnesses token 0 instead");
    assert!(not_recorded_naming(cell(&army[2], "BBB#1", "battalions"), "Unresolved sub-unit token 1"), "token 1 is unresolved at hour 2");
    assert_eq!(cell(&army[2], "AAA#0", "part:group:infantry"), &known(3), "token 0 is witnessed at hour 2");
    assert!(army[3].table.column("part:group:infantry").is_some() && army[3].table.column("part:group:armour").is_some(), "both groups come back with the whole dictionary");
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn army_part_columns_follow_the_recorded_content_order() {
    let plan = Plan { content: Some(dataset::testing::Content { renamed: 200, unknown: None }), ..Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new())])]) };
    let army = states_of(&plan, ARMY);
    let parts: Vec<(&str, Option<widget_core::model::Paint>)> = army[0].table.columns().iter().filter(|c| c.key.starts_with(dataset::army::PART)).map(|c| (&*c.key, c.paint)).collect();
    assert_eq!(
        parts,
        [("part:group:armour", Some(widget_core::model::Paint::Series(1))), ("part:group:infantry", Some(widget_core::model::Paint::Series(0)))],
        "parts are stored in key order, as the product has always shown them, and each is painted at its recorded content ordinal"
    );
}

fn running_units() -> Vec<(Registration, Instance)> {
    let running = &crate::test_fold::RUNNING;
    all_units()
        .into_iter()
        .filter(|(registration, _)| registration.seed() != dataset::Seed::HourBefore)
        .chain(std::iter::once((Registration::Chain(running), running.descriptor.instance(running.descriptor.defaults()))))
        .collect()
}

const RUNNING_SHARDS: usize = 6;

fn running_shard(of: usize) -> Vec<(Registration, Instance)> {
    running_units().into_iter().enumerate().filter(|(at, _)| at % RUNNING_SHARDS == of).map(|(_, unit)| unit).collect()
}

macro_rules! running_total {
    ($($name:ident: $of:expr),* $(,)?) => {
        proptest! {
            #![proptest_config(ProptestConfig { cases: cases(), failure_persistence: None, ..ProptestConfig::default() })]
            $(
                #[test]
                fn $name(plan in plans(), cuts in proptest::collection::vec(any::<u8>(), 0..4), present in proptest::collection::vec(any::<u8>(), 0..5), kill in (any::<bool>(), any::<u8>(), any::<u8>()), commit in 1u8..12) {
                    let campaign = plan.write();
                    let cuts: Vec<i32> = cuts.into_iter().map(i32::from).collect();
                    crate::carried::check(&campaign, &running_shard($of), &Carrying { cuts: &cuts, present: &present, kill: kill.0.then_some((kill.1, kill.2)), commit }).map_err(TestCaseError::fail)?;
                }
            )*
        }
    };
}

running_total! {
    a_running_total_carried_from_chunk_to_chunk_stores_what_continuous_folding_shows_0: 0,
    a_running_total_carried_from_chunk_to_chunk_stores_what_continuous_folding_shows_1: 1,
    a_running_total_carried_from_chunk_to_chunk_stores_what_continuous_folding_shows_2: 2,
    a_running_total_carried_from_chunk_to_chunk_stores_what_continuous_folding_shows_3: 3,
    a_running_total_carried_from_chunk_to_chunk_stores_what_continuous_folding_shows_4: 4,
    a_running_total_carried_from_chunk_to_chunk_stores_what_continuous_folding_shows_5: 5,
}

#[test]
fn every_running_unit_is_in_exactly_one_shard_of_the_running_total_property() {
    let all = running_units().len();
    let sharded: usize = (0..RUNNING_SHARDS).map(|of| running_shard(of).len()).sum();
    assert_eq!(sharded, all, "the shards of the running-total property cover every running unit once");
    assert!((0..RUNNING_SHARDS).all(|of| !running_shard(of).is_empty()), "no shard is empty: {all} units over {RUNNING_SHARDS} shards");
}

#[test]
fn a_running_total_carried_past_a_present_chunk_folds_each_hour_once() {
    let hours = (0..60u8).map(|n| HourPlan::recorded(vec![Op::Factories { slot: 0, military: Some(n % 7) }])).collect();
    let campaign = Plan::new(vec![RunPlan::new(hours)]).write_with_derived(DERIVED);
    let units = running_units().len() as u64;
    let folded = crate::carried::check(&campaign, &running_units(), &Carrying { cuts: &[20, 40], present: &[0, u8::MAX], kill: None, commit: 5 }).unwrap();
    let hours = u64::try_from(campaign.span.last() - campaign.span.first() + 1).unwrap();
    assert_eq!(folded, units * hours, "each hour is folded once: the present chunk's hours are carried through, not replayed from the stretch's start for the chunk after it");
}
