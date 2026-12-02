use std::collections::BTreeMap;
use std::sync::Arc;

use bake::testing::{assert_pin, check_dataset, states};
use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, StrategicRegion, TokenOf};
use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Facts, Names, Registration, State};
use native_air::superiority::{self, COL_ENEMY, COL_FRIENDLY, COL_NAME, NEGATIVE_SCORE, SHARED_SLOT, SUPERIORITY};
use native_air::superiority_region::{self, REGION};
use replay_data::rows::{CountryLinkRow, RaidAirScoreRow, TableId};
use timeline::Span;
use views::{Beside, OptionValue, Population, Side};
use widget_bars::col;
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::{Fixed, Text, TextValue, Value};

struct RegionDefs;

impl DefinitionSource for RegionDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
    fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
    fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
    fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }

    fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
        Ok((id == 7 || (20..30).contains(&id)).then(|| StrategicRegion { name_key: format!("ZZ_SKY_{id}"), sea: Ok(false), naval_terrain: None }))
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"air-superiority-defs/v1");
    }
}

fn facts() -> Facts {
    let mut names = Names::default();
    names.insert("ZZ_SKY_7", "High Ridge");
    for id in 20..30 {
        names.insert(format!("ZZ_SKY_{id}"), format!("Sky Reach {id}"));
    }
    Facts { names: Arc::new(names), definitions: Arc::new(Definitions::with_source(Arc::new(RegionDefs))), ..Facts::default() }
}

fn score(country: u32, region: u32, friendly: i64, enemy: i64) -> RaidAirScoreRow {
    RaidAirScoreRow { country, region, friendly, enemy, ..Default::default() }
}

fn links(extra: bool) -> Vec<CountryLinkRow> {
    let mut rows = vec![CountryLinkRow { id: 40, canonical_slot: 4 }, CountryLinkRow { id: 50, canonical_slot: 5 }];
    if extra {
        rows.push(CountryLinkRow { id: 41, canonical_slot: 4 });
    }
    rows
}

fn campaign() -> Campaign {
    let rec = recording(6, |s, h| match h {
        0 => {
            snapshot(s, TableId::CountryLinks, &links(false));
            snapshot(s, TableId::RaidAirScores, &[
                score(40, 7, 300_000, 100_000),
                score(50, 7, 100_000, 300_000),
                score(40, 9, 0, 0),
                score(40, 12, -5, 100_000),
                score(99, 7, 1, 1),
            ]);
        }
        1 => {
            snapshot(s, TableId::CountryLinks, &links(true));
            snapshot(s, TableId::RaidAirScores, &[
                score(40, 7, 200_000, 200_000),
                score(40, 9, 0, 0),
                score(40, 12, 10_000, 100_000),
                score(41, 12, 50_000, 0),
            ]);
        }
        2 => {
            snapshot(s, TableId::CountryLinks, &links(true));
        }
        3 | 5 => {
            snapshot(s, TableId::CountryLinks, &links(false));
            snapshot(s, TableId::RaidAirScores, &[score(40, 7, 250_000, 50_000), score(41, 12, 50_000, 0)]);
        }
        _ => {}
    });
    Campaign { facts: facts(), recording: rec, stretches: vec![(0, 0, 3), (0, 5, 5)], span: Span::new(0, 5).unwrap(), witnessed: BTreeMap::new() }
}

fn fixed5(raw: i64) -> Cell {
    Cell::Value(Value::known(Fixed::from_i64(raw, 5).unwrap()))
}

fn not_recorded(cell: &Cell, needle: &str) -> bool {
    matches!(cell, Cell::Value(Value::NotRecorded(why)) if why.as_str().contains(needle))
}

#[test]
fn superiority_dataset_places_scores_on_slots_skips_idle_refuses_negative_shared_and_unrecorded_hours() {
    let campaign = campaign();
    let reg = Registration::Chain(&superiority::DATASET);
    let instance = SUPERIORITY.instance(SUPERIORITY.defaults());
    let by_hour = states(&campaign, reg, &instance);

    let h0 = &by_hour[&0];
    assert_eq!(h0.missing, None);
    let col = |name: &str| h0.table.column(name).unwrap();
    let row = |state: &State, key: &str| state.table.position(&RowKey::from(key));
    let r = row(h0, "4>7").expect("4>7");
    assert_eq!(h0.table.cell(r, col(COL_NAME)), &Cell::Text(TextValue::Known(Text::new("High Ridge").unwrap())));
    assert_eq!(h0.table.cell(r, col(COL_FRIENDLY)), &fixed5(300_000));
    assert_eq!(h0.table.cell(r, col(COL_ENEMY)), &fixed5(100_000));
    let r = row(h0, "5>7").expect("5>7");
    assert_eq!(h0.table.cell(r, col(COL_FRIENDLY)), &fixed5(100_000));
    assert!(row(h0, "4>9").is_none(), "an idle region holds no row");
    let r = row(h0, "4>12").expect("4>12");
    assert!(matches!(h0.table.cell(r, col(COL_NAME)), Cell::Text(TextValue::Partial { text, .. }) if text.as_str() == "Region 12"));
    assert!(not_recorded(h0.table.cell(r, col(COL_FRIENDLY)), NEGATIVE_SCORE));
    assert_eq!(h0.table.cell(r, col(COL_ENEMY)), &fixed5(100_000));
    assert_eq!(h0.table.len(), 3, "the unlinked country id 99 is not placed");

    let h1 = &by_hour[&1];
    assert_eq!(h1.missing, None);
    assert_eq!(h1.table.cell(row(h1, "4>7").unwrap(), col(COL_FRIENDLY)), &fixed5(200_000));
    assert!(row(h1, "5>7").is_none());
    let r = row(h1, "4>12").expect("4>12 shared");
    assert!(not_recorded(h1.table.cell(r, col(COL_FRIENDLY)), SHARED_SLOT));
    assert!(not_recorded(h1.table.cell(r, col(COL_ENEMY)), SHARED_SLOT));

    assert!(by_hour[&2].missing.as_deref().is_some_and(|why| why.contains("Air superiority is not known")));

    let h3 = &by_hour[&3];
    assert_eq!(h3.missing, None);
    assert_eq!(h3.table.cell(row(h3, "4>7").unwrap(), col(COL_FRIENDLY)), &fixed5(250_000));
    assert!(row(h3, "4>12").is_none(), "link id 41 has no CountryLinks row at hour 3");

    assert!(by_hour[&4].missing.is_some());
    let h5 = &by_hour[&5];
    assert_eq!(h5.missing, None);
    assert_eq!(h5.table.cell(row(h5, "4>7").unwrap(), col(COL_NAME)), &Cell::Text(TextValue::Known(Text::new("High Ridge").unwrap())));

    check_dataset(&campaign, reg, &instance, &[2, 4]).unwrap();
}

fn known(s: &str) -> Cell {
    Cell::Text(TextValue::Known(Text::new(s).unwrap()))
}

fn countries(entries: &[(u32, &str, &str, Paint)]) -> Arc<State> {
    let mut table = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for &(slot, tag, name, paint) in entries {
        table.push(RowKey::new(format!("{tag}#{slot}")), vec![known(name), Cell::Paint(paint), Cell::Art(dataset::art::flag([tag], tag)), known(tag)]).unwrap();
    }
    Arc::new(State::new(table))
}

#[test]
fn superiority_region_view_draws_the_chosen_countrys_regions_by_activity_and_refuses_by_name() {
    let campaign = campaign();
    let by_hour = states(&campaign, Registration::Chain(&superiority::DATASET), &SUPERIORITY.instance(SUPERIORITY.defaults()));
    let sides = [Side::Read(countries(&[(4, "KQA", "Zedland", Paint::Series(3)), (5, "KQB", "Bexmark", Paint::Series(1)), (6, "KQD", "Dupone", Paint::Series(2)), (7, "KQD", "Duptwo", Paint::Series(4))]))];
    let beside = Beside::new(REGION.beside(), &sides);
    let chosen = |tag: &str| REGION.options([("country".to_owned(), OptionValue::Country(Some(Arc::from(tag))))]).unwrap();

    let model = superiority_region::project(&chosen("KQA"), &by_hour[&0], &Population::default(), &beside, 0).unwrap();
    let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["7", "12"], "known regions by activity, an unrecorded total last");
    assert!(model.spec.0.unranked.is_some());
    let whole = model.rows.column(col::WHOLE).unwrap();
    let friendly = model.rows.column("part:friendly").unwrap();
    let enemy = model.rows.column("part:enemy").unwrap();
    assert_eq!(model.rows.cell(0, whole), &fixed5(400_000));
    assert_eq!(model.rows.cell(0, friendly), &fixed5(300_000));
    assert_eq!(model.rows.cell(0, enemy), &fixed5(100_000));
    assert!(not_recorded(model.rows.cell(1, whole), NEGATIVE_SCORE));
    assert!(not_recorded(model.rows.cell(1, enemy), NEGATIVE_SCORE));

    let other = superiority_region::project(&chosen("KQB"), &by_hour[&0], &Population::default(), &beside, 0).unwrap();
    assert_eq!(other.rows.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["7"]);
    assert_eq!(other.rows.cell(0, friendly), &fixed5(100_000));

    let no_country = REGION.options([]).unwrap();
    assert_eq!(superiority_region::project(&no_country, &by_hour[&0], &Population::default(), &beside, 0).unwrap_err(), superiority_region::CHOOSE_PROMPT);
    assert!(superiority_region::project(&chosen("KZZ"), &by_hour[&0], &Population::default(), &beside, 0).unwrap_err().contains("KZZ"));
    assert!(superiority_region::project(&chosen("KQD"), &by_hour[&0], &Population::default(), &beside, 0).unwrap_err().contains("More than one"));
    assert!(superiority_region::project(&chosen("KQA"), &by_hour[&2], &Population::default(), &beside, 2).unwrap_err().contains("Air superiority is not known"));
    assert!(superiority_region::project(&chosen("KQA"), &by_hour[&0], &Population::default(), &Beside::NONE, 0).unwrap_err().contains("world.countries"));
}

fn pin_campaign(countries: u32, regions: u32, hours: u32) -> Campaign {
    let rec = recording(hours, |s, h| {
        let links: Vec<CountryLinkRow> = (0..countries).map(|i| CountryLinkRow { id: 1000 + i, canonical_slot: i }).collect();
        let day = i64::from(h / 24);
        let mut scores = Vec::new();
        for country in 0..countries {
            for r in 0..regions {
                if (country + r) % 2 != 0 {
                    continue;
                }
                let drift = if country == h % countries { day * 10_000 } else { 0 };
                scores.push(score(1000 + country, 20 + r, 200_000 + i64::from(country) * 25_000 + drift, 100_000 + i64::from(r) * 15_000));
            }
        }
        snapshot(s, TableId::CountryLinks, &links);
        snapshot(s, TableId::RaidAirScores, &scores);
    });
    Campaign { facts: facts(), recording: rec, stretches: vec![(0, 0, hours as i32 - 1)], span: Span::new(0, hours as i32 - 1).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn air_superiority_stored_bytes_and_version_pin() {
    let campaign = pin_campaign(8, 6, 72);
    let registration = Registration::Chain(&superiority::DATASET);
    let instance = SUPERIORITY.instance(SUPERIORITY.defaults());
    check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    assert_pin(&campaign, registration, &instance, &[24, 48], 1, "5584 bytes da3b8736c1f9692c0cfdfc465752ecdff05f1622462d771fdcbd7d31f14e49cf");
}
