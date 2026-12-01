use std::collections::BTreeMap;

use dataset::Facts;
use dataset::testing::{Campaign, holder, recording, snapshot};
use replay_data::rows::{CountryLinkRow, RelationOpinionRow, SliceReadRow, TableId, TagNameRow};
use timeline::Span;

#[test]
fn diplomacy_subjects_stored_bytes_and_version_pin() {
    let planned = bake::testing::fixed_campaign();
    let wide = bake::testing::countries_campaign(40, 100);
    let registration = dataset::Registration::Stream(&native_diplomacy::subjects::DATASET);
    let instance = native_diplomacy::subjects::SUBJECTS.instance(native_diplomacy::subjects::SUBJECTS.defaults());
    bake::testing::check_dataset(&planned, registration, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&planned, registration, &instance, &[50, 120], 6, "4457 bytes d1d86fde9c5da2f4e54032ae007403e2e99856c45e0ce1d14912b9ff9611ff8a");
    bake::testing::assert_pin(&wide, registration, &instance, &[45], 6, "846 bytes fe4b83466c58948feb2d75a5ada569a85dafed2ac2c9fdfbb5dbd36efb52d239");
}

fn synthetic_relations_campaign(countries: u32, hours: u32) -> Campaign {
    let opinions_table = TableId::RelationOpinions.index() as u32;
    let tags: Vec<String> = (0..countries).map(|i| format!("Z{:02}", i)).collect();
    let rec = recording(hours, |s, h| {
        let names: Vec<TagNameRow> = tags.iter().enumerate().map(|(i, t)| TagNameRow { number: i as u32 + 1, tag: t.as_bytes().to_vec() }).collect();
        let holders: Vec<_> = tags.iter().enumerate().map(|(i, t)| holder(t, i as u32 + 1, i as u32, 1000 + i as u32)).collect();
        let links: Vec<CountryLinkRow> = (0..countries).map(|i| CountryLinkRow { id: 1000 + i, canonical_slot: i }).collect();
        snapshot(s, TableId::TagNames, &names);
        snapshot(s, TableId::TagHolders, &holders);
        snapshot(s, TableId::CountryLinks, &links);
        let day = (h / 24) as i32;
        let mut opinions = Vec::new();
        for owner in 0..countries {
            let neighbors = 3.min(countries.saturating_sub(1));
            for step in 1..=neighbors {
                let target = (owner + step) % countries;
                let base = if (owner + target) % 2 == 0 { 25 } else { -20 };
                let drift = if owner == (h % countries) { day * 5 } else { 0 };
                opinions.push(RelationOpinionRow { owner_country: 1000 + owner, target_country: 1000 + target, opinion: base + drift });
            }
        }
        snapshot(s, TableId::RelationOpinions, &opinions);
        let reads: Vec<SliceReadRow> = (0..countries).filter(|i| i % 4 != 3).map(|i| SliceReadRow { table: opinions_table, owner: 1000 + i, sample_hour: h as i32 }).collect();
        snapshot(s, TableId::SliceReads, &reads);
    });
    Campaign {
        facts: Facts::default(),
        recording: rec,
        stretches: vec![(0, 0, hours as i32 - 1)],
        span: Span::new(0, hours as i32 - 1).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn diplomacy_relations_stored_bytes_and_version_pin() {
    let campaign = synthetic_relations_campaign(12, 72);
    let registration = dataset::Registration::Chain(&native_diplomacy::relations::DATASET);
    let instance = native_diplomacy::relations::RELATIONS.instance(native_diplomacy::relations::RELATIONS.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[24, 48], 1, "4340 bytes 3ccf7e64db51e973feefc40b32bce77b86e0215595c282dcb61e6d159bba40fc");
}
