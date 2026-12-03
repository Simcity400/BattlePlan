use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::testing::Campaign;
use dataset::{Facts, Instance, Registration, State};
use replay_data::rows::TableId;
use timeline::Span;

use crate::live::{Answer, Ask, Generation, Live, Recorded, Recording, Refusal, Standing};

struct Held(Campaign, Option<Generation>);

impl Recorded for Held {
    fn recording(&self) -> &Recording {
        &self.0.recording
    }

    fn branch(&self) -> u64 {
        1
    }

    fn stretches(&self) -> &[(u32, i32, i32)] {
        &self.0.stretches
    }

    fn span(&self) -> Span {
        self.0.span
    }

    fn facts(&self) -> &Facts {
        &self.0.facts
    }

    fn scoped(&self, work: &mut dyn FnMut()) {
        work();
        if let Some(moving) = &self.1 {
            moving.move_to(moving.load() + 1);
        }
    }
}

const WRITTEN: [TableId; 6] = [TableId::TagHolders, TableId::TagNames, TableId::LexicalTokens, TableId::CountryFactories, TableId::ArmyTotals, TableId::ArmyMix];

fn ask(live: &Live, instance: &Instance, hour: i32) -> Ask {
    Ask { instance: instance.clone(), at: live.at(hour), sort: None, rows: None }
}

fn read(live: &Live, instances: &[Instance], hour: i32) -> Vec<Arc<State>> {
    let asks: Vec<Ask> = instances.iter().map(|instance| ask(live, instance, hour)).collect();
    live.answer(&asks, &Generation::new(7))
        .into_iter()
        .zip(instances)
        .map(|(answer, instance)| match answer {
            Ok(Answer { at, generation: 7, state, frontier: None, .. }) if at == live.at(hour) => state,
            other => panic!("{instance} at hour {hour} reads live as {other:?}"),
        })
        .collect()
}

#[test]
fn a_live_table_read_equals_the_baked_read_at_every_hour() {
    let campaign = bake::testing::countries_campaign(12, 1_600);
    let units: Vec<(Registration, Instance)> = catalogue::datasets()
        .filter(|registration| dataset::live::serves(*registration).is_some() && registration.inputs().iter().all(|input| WRITTEN.contains(&input.table)))
        .flat_map(|registration| bake::instances_of(registration.descriptor()).into_iter().map(move |instance| (registration, instance)))
        .collect();
    assert!(units.len() >= 2, "the fixture's tables feed several live datasets: {:?}", units.iter().map(|(_, instance)| instance.to_string()).collect::<Vec<_>>());
    let baked: Vec<BTreeMap<i32, State>> = units.iter().map(|(registration, instance)| bake::testing::states(&campaign, *registration, instance)).collect();
    let instances: Vec<Instance> = units.into_iter().map(|(_, instance)| instance).collect();
    let span = campaign.span;
    let live = Live::new(Arc::new(Held(campaign, None)), catalogue::dataset, catalogue::recorded_series);
    for hour in span.first()..=span.last() {
        for ((state, instance), baked) in read(&live, &instances, hour).iter().zip(&instances).zip(&baked) {
            assert!(**state == baked[&hour], "{instance} at hour {hour}: the live read differs from the baked read");
        }
    }
    for hour in [1_500, 3, 800, 799, 1_599, 720, 0, 1_440, 30, 31, 1_000] {
        for (instance, baked) in instances.iter().zip(&baked) {
            let alone = read(&Live::new(Arc::clone(live.recorded().expect("the old format's path")), catalogue::dataset, catalogue::recorded_series), std::slice::from_ref(instance), hour).remove(0);
            assert!(*alone == baked[&hour], "{instance} at hour {hour}: read alone after a far seek, live differs from the baked read");
        }
    }
}

#[test]
fn every_answer_is_stamped_with_what_was_asked_and_says_why_when_there_is_nothing() {
    let campaign = bake::testing::countries_campaign(4, 48);
    let factories = dataset::factories::DATASET.descriptor.instance(dataset::factories::DATASET.descriptor.defaults());
    let army = dataset::army::DATASET.descriptor.instance(dataset::army::DATASET.descriptor.defaults());
    let live = Live::new(Arc::new(Held(campaign, None)), catalogue::dataset, catalogue::recorded_series);
    let elsewhere = Ask { at: crate::live::At { line: crate::live::LineId(live.at(0).line.0 ^ 1), ..live.at(30) }, ..ask(&live, &factories, 30) };
    let asks = [ask(&live, &factories, 30), ask(&live, &army, 5), ask(&live, &factories, 48), elsewhere, ask(&live, &army, 30)];
    let answers = live.answer(&asks, &Generation::new(3));
    assert!(matches!(&answers[0], Ok(Answer { at, generation: 3, standing: Standing::Complete, .. }) if *at == live.at(30)), "{:?}", answers[0]);
    assert!(matches!(&answers[1], Ok(Answer { at, .. }) if *at == live.at(5)), "{:?}", answers[1]);
    assert_eq!(answers[2].as_ref().err(), Some(&Refusal::Outside { first: 0, last: 47 }));
    assert!(matches!(&answers[3], Err(Refusal::Refused { name: crate::live::ANOTHER_LINE, .. })), "{:?}", answers[3]);
    let moved = Generation::new(4);
    let early = live.answer(&[ask(&live, &army, 3)], &moved);
    assert!(matches!(&early[..], [Ok(Answer { generation: 4, .. })]), "{early:?}");
    moved.move_to(5);
    assert!(matches!(&live.answer(&[ask(&live, &army, 3)], &moved)[..], [Ok(Answer { generation: 5, .. })]), "an answer carries the generation loaded when its work started");
}

#[test]
fn an_hour_between_stretches_is_a_named_gap_never_an_empty_table() {
    let mut campaign = bake::testing::countries_campaign(4, 48);
    campaign.stretches = vec![(0, 0, 19), (0, 30, 47)];
    let factories = dataset::factories::DATASET.descriptor.instance(dataset::factories::DATASET.descriptor.defaults());
    let live = Live::new(Arc::new(Held(campaign, None)), catalogue::dataset, catalogue::recorded_series);
    match live.answer(&[ask(&live, &factories, 25)], &Generation::default()).remove(0) {
        Err(Refusal::Gap(gap)) => assert_eq!((gap.first, gap.last, &*gap.reason), (20, 29, dataset::live::GAP)),
        other => panic!("hour 25 lies between stretches: {other:?}"),
    }
    assert!(live.answer(&[ask(&live, &factories, 31)], &Generation::default()).remove(0).is_ok(), "the second stretch reads");
}

#[test]
fn work_is_cancelled_once_the_askers_generation_moves() {
    let moving = Generation::new(1);
    let live = Live::new(Arc::new(Held(bake::testing::countries_campaign(4, 48), Some(moving.clone()))), catalogue::dataset, catalogue::recorded_series);
    let army = dataset::army::DATASET.descriptor.instance(dataset::army::DATASET.descriptor.defaults());
    let answers = live.answer(&[ask(&live, &army, 9), ask(&live, &army, 4)], &moving);
    assert!(matches!(&answers[1], Ok(Answer { generation: 1, .. })), "the first hour's work ran at the generation it started with: {answers:?}");
    assert_eq!(answers[0].as_ref().err(), Some(&Refusal::Cancelled), "the generation moved before the second hour's work, so it is never answered");
}
