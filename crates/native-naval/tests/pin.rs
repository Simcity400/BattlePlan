use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, StrategicRegion, Terrain, TokenOf};
use dataset::{Facts, Names};
use dataset::testing::{Campaign, recording, snapshot};
use replay_data::rows::{
    AirCountryRelationRow, CountryLinkRow, CountryRow, NavalMissionLedgerRow, NavalRegionControlRow, Recorded, ShipRow, TableId,
};
use timeline::Span;

struct PinDefs;

impl DefinitionSource for PinDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
    fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
    fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
    fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }

    fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
        let naval_terrain = (id % 2 == 0).then(|| "zz_shoals".to_owned());
        Ok((10..=16).contains(&id).then(|| StrategicRegion {
            name_key: format!("ZZ_SEA_{id}"),
            sea: Ok(true),
            naval_terrain,
        }))
    }

    fn terrain(&self, name: &str) -> Result<Option<Terrain>, String> {
        Ok(match name {
            "zz_shoals" => Some(Terrain { minimum_seazone_dominance: 61_000 }),
            "ocean" => Some(Terrain { minimum_seazone_dominance: 137_000 }),
            _ => None,
        })
    }

    fn define_fixed5(&self, section: &str, name: &str) -> Result<i64, String> {
        if section == "NNavy" && name == "DOMINANCE_CONTROLLED_THRESHOLD_RATIO" {
            Ok(73_000)
        } else {
            Err(format!("NDefines.{section}.{name} is absent"))
        }
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"naval-pin-defs/v1");
    }
}

fn pin_facts() -> Facts {
    let mut names = Names::default();
    for id in 10..=16 {
        names.insert(format!("ZZ_SEA_{id}"), format!("Sea Reach {id}"));
    }
    Facts {
        names: Arc::new(names),
        definitions: Arc::new(Definitions::with_source(Arc::new(PinDefs))),
        ..Facts::default()
    }
}

fn synthetic_supremacy_campaign(viewers: u32, regions: u32, hours: u32) -> Campaign {
    let every = NavalRegionControlRow::EVERY_VIEWER;
    let rec = recording(hours, |s, h| {
        let countries: Vec<CountryRow> = (0..viewers)
            .map(|i| CountryRow { id: 1000 + i, canonical_slot: i, tag: format!("Z{:02}", i).into_bytes(), ..Default::default() })
            .collect();
        let links: Vec<CountryLinkRow> = (0..viewers).map(|i| CountryLinkRow { id: 1000 + i, canonical_slot: i }).collect();
        let relations: Vec<AirCountryRelationRow> = (0..viewers)
            .map(|i| AirCountryRelationRow {
                country: i,
                kind: AirCountryRelationRow::ENEMY,
                ordinal: 0,
                other: 1000 + ((i + 1) % viewers),
            })
            .collect();
        let ships: Vec<ShipRow> = (0..viewers)
            .flat_map(|i| {
                let tf = u64::from(i + 1) * 100;
                let extra: u32 = if h % 24 == 0 && i == (h / 24) % viewers { 1 } else { 0 };
                (0_u32..(2 + extra)).map(move |k| ShipRow { id: u64::from(i) * 10 + u64::from(k) + 1, task_force: tf, ..Default::default() })
            })
            .collect();
        let ledgers: Vec<NavalMissionLedgerRow> = (0..viewers)
            .map(|i| NavalMissionLedgerRow {
                owner: 1000 + i,
                region: 10 + (i % regions),
                task_forces: vec![u64::from(i + 1) * 100],
                ..Default::default()
            })
            .collect();
        let day = i64::from(h / 24);
        let mut control = Vec::new();
        for viewer in 0..viewers {
            for r in 0..regions {
                let region = 10 + r;
                if (viewer + r) % 2 != 0 {
                    continue;
                }
                let drift = if viewer == (h % viewers) { day * 10_000 } else { 0 };
                let friendly = 200_000 + i64::from(viewer) * 25_000 + drift;
                let enemy = 100_000 + i64::from(r) * 15_000;
                control.push(NavalRegionControlRow {
                    viewer,
                    region,
                    friendly: Recorded::Value(friendly),
                    enemy: Recorded::Value(enemy),
                    ratio_friendly: Recorded::Value(friendly),
                    ratio_enemy: Recorded::Value(enemy),
                    own: Recorded::Value(friendly / 2),
                    control_refusal: Vec::new(),
                    share_refusal: Vec::new(),
                });
            }
        }
        control.push(NavalRegionControlRow {
            viewer: every,
            region: 10 + regions,
            friendly: Recorded::Value(0),
            enemy: Recorded::Value(150_000 + day * 5_000),
            ratio_friendly: Recorded::Value(0),
            ratio_enemy: Recorded::Value(150_000 + day * 5_000),
            own: Recorded::Value(0),
            control_refusal: Vec::new(),
            share_refusal: Vec::new(),
        });
        snapshot(s, TableId::Countries, &countries);
        snapshot(s, TableId::CountryLinks, &links);
        snapshot(s, TableId::AirCountryRelations, &relations);
        snapshot(s, TableId::Ships, &ships);
        snapshot(s, TableId::NavalMissionLedgers, &ledgers);
        snapshot(s, TableId::NavalRegionControl, &control);
    });
    Campaign {
        facts: pin_facts(),
        recording: rec,
        stretches: vec![(0, 0, hours as i32 - 1)],
        span: Span::new(0, hours as i32 - 1).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn naval_supremacy_stored_bytes_and_version_pin() {
    let campaign = synthetic_supremacy_campaign(8, 6, 72);
    let registration = dataset::Registration::Chain(&native_naval::supremacy::DATASET);
    let instance = native_naval::supremacy::SUPREMACY.instance(native_naval::supremacy::SUPREMACY.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::testing::assert_pin(
        &campaign,
        registration,
        &instance,
        &[24, 48],
        2,
        "17981 bytes 21911053c50db476e453f096a34654ea084c0271ebdb511a7e457fcabe24aa5b",
    );
}
