use std::collections::BTreeMap;
use std::sync::Arc;

use dataset_fixtures::{Dark as ReadDark, Held as ReadHeld, series, states};
use dataset::chart_read::{self, Edge, Source};
use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, StrategicRegion, TokenOf};
use dataset::level::{self, LEVELS, bucket_start, level_span};
use dataset::rows::count;
use dataset::sided::{self, Measure};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Names, Registration, State};
use native_air::superiority::{self, COL_ENEMY, COL_FRIENDLY, COL_NAME, COL_SHARE, NEGATIVE_SCORE, SHARED_SLOT, SUPERIORITY, row_id};
use native_air::region_wings::{self, REGION_WINGS};
use native_air::superiority_region::{self, REGION};
use native_air::superiority_sides::{self, SUPERIORITY_SIDES};
use native_air::superiority_timeline::{self, TIMELINE};
use replay_data::rows::{AirRegionWingRow, CountryLinkRow, FactionMemberRow, FactionRow, RaidAirScoreRow, TableId, TagHolderRow, TagNameRow, WarRelationRow};
use timeline::Span;
use views::{Base, Beside, Drilled, Gain, OptionValue, Population, Side, Slice, Window};
use widget_models::bars::col;
use widget_data::model::{Cell, Column, Paint, RowKey, Table};
use widget_data::{Bound, Fixed, Text, TextValue, Value};
use widget_models::heat::Tile;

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
        Ok((id == 7 || id == 8 || (20..30).contains(&id)).then(|| StrategicRegion {
            name_key: format!("ZZ_SKY_{id}"),
            sea: Ok(false),
            naval_terrain: None,
        }))
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"air-superiority-defs/v2");
    }
}

fn facts() -> Facts {
    let mut names = Names::default();
    names.insert("ZZ_SKY_7", "High Ridge");
    names.insert("ZZ_SKY_8", "Low Basin");
    for id in 20..30 {
        names.insert(format!("ZZ_SKY_{id}"), format!("Sky Reach {id}"));
    }
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (tag, name, paint) in [
        ("KQA", "Zedland", Paint::Series(3)),
        ("KQB", "Bexmark", Paint::Series(1)),
        ("KQC", "Crestvale", Paint::Series(2)),
        ("KQD", "Vornia", Paint::Series(4)),
    ] {
        identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint, art: None });
    }
    for i in 0..8 {
        let tag = format!("ZZ{i}");
        identities.push(tag.as_str(), 0, Identity { name: TextValue::Known(Text::new(format!("Realm {i}")).unwrap()), paint: Paint::Series(i as u8), art: None });
    }
    Facts {
        identities: Arc::new(identities),
        names: Arc::new(names),
        definitions: Arc::new(Definitions::with_source(Arc::new(RegionDefs))),
        ..Facts::default()
    }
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
                score(40, 8, 210_000, 190_000),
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

fn fixed2(raw: i64) -> Cell {
    Cell::Value(Value::known(Fixed::from_i64(raw, 2).unwrap()))
}

fn not_recorded(cell: &Cell, needle: &str) -> bool {
    matches!(cell, Cell::Value(Value::NotRecorded(why)) if why.as_str().contains(needle))
}

fn known(s: &str) -> Cell {
    Cell::Text(TextValue::Known(Text::new(s).unwrap()))
}

#[test]
fn superiority_dataset_v3_records_scores_share_series_refusals_and_gaps() {
    let campaign = campaign();
    let reg = Registration::Chain(&superiority::DATASET);
    let instance = SUPERIORITY.instance(SUPERIORITY.defaults());
    let by_hour = states(&campaign, reg, &instance);

    let h0 = &by_hour[&0];
    assert_eq!(h0.missing, None);
    let col = |name: &str| h0.table.column(name).unwrap();
    let row = |state: &State, key: &str| state.table.position(&RowKey::from(key));
    let r = row(h0, "4>7").expect("4>7");
    assert_eq!(h0.table.cell(r, col(COL_NAME)), &known("High Ridge"));
    assert_eq!(h0.table.cell(r, col(COL_FRIENDLY)), &fixed5(300_000));
    assert_eq!(h0.table.cell(r, col(COL_ENEMY)), &fixed5(100_000));
    assert_eq!(h0.table.cell(r, col(COL_SHARE)), &fixed2(7_500));
    let r8 = row(h0, "4>8").expect("4>8");
    assert_eq!(h0.table.cell(r8, col(COL_SHARE)), &fixed2(5_250));
    let r5 = row(h0, "5>7").expect("5>7");
    assert_eq!(h0.table.cell(r5, col(COL_SHARE)), &fixed2(2_500));
    assert!(row(h0, "4>9").is_none(), "an idle region holds no row");
    let r12 = row(h0, "4>12").expect("4>12");
    assert!(matches!(h0.table.cell(r12, col(COL_NAME)), Cell::Text(TextValue::Partial { text, .. }) if text.as_str() == "Region 12"));
    assert!(not_recorded(h0.table.cell(r12, col(COL_FRIENDLY)), NEGATIVE_SCORE));
    assert!(not_recorded(h0.table.cell(r12, col(COL_SHARE)), NEGATIVE_SCORE));
    assert_eq!(h0.table.len(), 4, "the unlinked country id 99 is not placed");

    let h1 = &by_hour[&1];
    assert_eq!(h1.table.cell(row(h1, "4>7").unwrap(), col(COL_SHARE)), &fixed2(5_000));
    let r12 = row(h1, "4>12").expect("4>12 shared");
    assert!(not_recorded(h1.table.cell(r12, col(COL_FRIENDLY)), SHARED_SLOT));
    assert!(not_recorded(h1.table.cell(r12, col(COL_SHARE)), SHARED_SLOT));

    assert!(by_hour[&2].missing.as_deref().is_some_and(|why| why.contains("Air superiority is")));
    assert!(by_hour[&4].missing.is_some());
    assert_eq!(by_hour[&5].missing, None);

    let s = series(&campaign, reg, &instance);
    assert_eq!(s.at(0, row_id(4, 7)), ReadHeld::Value(7_500));
    assert_eq!(s.at(0, row_id(4, 8)), ReadHeld::Value(5_250));
    assert!(matches!(s.at(0, row_id(4, 12)), ReadHeld::Missing(why) if why.contains(NEGATIVE_SCORE)));
    assert_eq!(s.at(1, row_id(4, 7)), ReadHeld::Value(5_000));
    assert!(matches!(s.at(1, row_id(4, 12)), ReadHeld::Missing(why) if why.contains(SHARED_SLOT)));
    assert!(matches!(s.dark(2), Some(ReadDark::Blind(why)) if why.contains("Air superiority is")));
    assert!(matches!(s.dark(4), Some(ReadDark::Gap(_))));
    assert_eq!(s.at(5, row_id(4, 7)), ReadHeld::Value(8_333));

    let scored = |slot: u32, region: u32, measure: Measure| sided::key(slot, region, measure).unwrap();
    assert_eq!(scored(4, 7, Measure::Main), row_id(4, 7), "the share keeps its key");
    assert_eq!(s.at(0, scored(4, 7, Measure::Friendly)), ReadHeld::Value(300_000), "each side's score is held in hundred-thousandths");
    assert_eq!(s.at(0, scored(4, 7, Measure::Enemy)), ReadHeld::Value(100_000));
    assert_eq!(s.at(0, scored(5, 7, Measure::Friendly)), ReadHeld::Value(100_000));
    assert!(matches!(s.at(0, scored(4, 12, Measure::Friendly)), ReadHeld::Missing(why) if why.contains(NEGATIVE_SCORE)), "a negative score is not recorded by name");
    assert_eq!(s.at(0, scored(4, 12, Measure::Enemy)), ReadHeld::Value(100_000), "the other side's score stands");
    assert_eq!(s.at(0, scored(4, 9, Measure::Friendly)), ReadHeld::Absent, "an idle region holds no score");
    assert_eq!(s.at(1, scored(4, 7, Measure::Enemy)), ReadHeld::Value(200_000));
    assert_eq!(s.at(1, scored(4, 8, Measure::Friendly)), ReadHeld::Absent, "a region gone idle drops its scores with its share");
    assert!(matches!(s.at(1, scored(4, 12, Measure::Friendly)), ReadHeld::Missing(why) if why.contains(SHARED_SLOT)));
    assert!(matches!(s.at(1, scored(4, 12, Measure::Enemy)), ReadHeld::Missing(why) if why.contains(SHARED_SLOT)));
    assert_eq!(s.at(5, scored(4, 7, Measure::Friendly)), ReadHeld::Value(250_000));
}

fn holder_row(number: u32, slot: u32, id: u32, tag: &str) -> TagHolderRow {
    holder(tag, number, slot, id)
}

fn tag_name(number: u32, tag: &str) -> TagNameRow {
    TagNameRow { number, tag: tag.as_bytes().to_vec() }
}

fn sides_campaign() -> Campaign {
    let rec = recording(8, |s, h| {
        let holders = vec![
            holder_row(1, 4, 40, "KQA"),
            holder_row(2, 5, 50, "KQB"),
            holder_row(3, 6, 60, "KQC"),
        ];
        let tag_names = vec![tag_name(1, "KQA"), tag_name(2, "KQB"), tag_name(3, "KQC")];
        let links = vec![
            CountryLinkRow { id: 40, canonical_slot: 4 },
            CountryLinkRow { id: 50, canonical_slot: 5 },
            CountryLinkRow { id: 60, canonical_slot: 6 },
        ];
        let factions = vec![FactionRow { id: 7, name: b"North Pact".to_vec(), ..Default::default() }];
        let members = vec![
            FactionMemberRow { country: 40, faction: 7, ordinal: 0 },
            FactionMemberRow { country: 50, faction: 7, ordinal: 1 },
        ];
        let wars = vec![
            WarRelationRow { first_country: 40, second_country: 60, start_hour: 0, end_hour: 5, ..Default::default() },
            WarRelationRow { first_country: 50, second_country: 60, start_hour: 0, end_hour: 5, ..Default::default() },
        ];
        match h {
            0 | 1 | 5 | 7 => {
                snapshot(s, TableId::TagHolders, &holders);
                snapshot(s, TableId::TagNames, &tag_names);
                snapshot(s, TableId::CountryLinks, &links);
                snapshot(s, TableId::Factions, &factions);
                snapshot(s, TableId::FactionMembers, &members);
                snapshot(s, TableId::WarRelations, &wars);
                snapshot(s, TableId::LexicalTokens, &[] as &[replay_data::rows::LexicalTokenRow]);
                snapshot(s, TableId::RaidAirScores, &[
                    score(40, 7, 850_000, 150_000),
                    score(50, 7, 300_000, 150_000),
                    score(60, 7, 150_000, 850_000),
                    score(40, 8, 310_000, 290_000),
                    score(60, 8, 290_000, 310_000),
                ]);
            }
            2 => {
                snapshot(s, TableId::TagNames, &tag_names);
                snapshot(s, TableId::CountryLinks, &links);
                snapshot(s, TableId::Factions, &factions);
                snapshot(s, TableId::FactionMembers, &members);
                snapshot(s, TableId::RaidAirScores, &[score(40, 7, 850_000, 150_000)]);
            }
            3 => {
                snapshot(s, TableId::TagHolders, &holders);
                snapshot(s, TableId::TagNames, &tag_names);
                snapshot(s, TableId::CountryLinks, &links);
                snapshot(s, TableId::Factions, &factions);
                snapshot(s, TableId::FactionMembers, &members);
                snapshot(s, TableId::RaidAirScores, &[score(40, 7, 850_000, 150_000)]);
            }
            4 => {
                snapshot(s, TableId::TagHolders, &holders);
                snapshot(s, TableId::TagNames, &tag_names);
                snapshot(s, TableId::CountryLinks, &links);
                snapshot(s, TableId::Factions, &factions);
                snapshot(s, TableId::FactionMembers, &members);
                snapshot(s, TableId::WarRelations, &wars);
            }
            _ => {}
        }
    });
    Campaign { facts: facts(), recording: rec, stretches: vec![(0, 0, 5), (0, 7, 7)], span: Span::new(0, 7).unwrap(), witnessed: BTreeMap::new() }
}

fn countries(entries: &[(u32, &str, &str, Paint)]) -> Arc<State> {
    let mut table = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for &(slot, tag, name, paint) in entries {
        table.push(RowKey::new(format!("{tag}#{slot}")), vec![known(name), Cell::Paint(paint), Cell::Art(dataset::art::flag([tag], tag)), known(tag)]).unwrap();
    }
    Arc::new(State::new(table))
}

#[test]
fn superiority_region_view_defaults_to_per_side_most_contested_with_state_labels_and_supports_viewpoint() {
    assert!(REGION.hosted().is_ok());
    let side_camp = sides_campaign();
    let side_reg = Registration::Chain(&superiority_sides::DATASET);
    let side_inst = SUPERIORITY_SIDES.instance(SUPERIORITY_SIDES.defaults());
    let side_hours = states(&side_camp, side_reg, &side_inst);
    let side_series = series(&side_camp, side_reg, &side_inst);
    let side_key = |region: u32, kind: u8, id: u64| superiority_sides::series_key(region, kind, id).unwrap();
    assert_eq!(side_series.at(0, side_key(7, superiority_sides::KIND_FACTION, 7)), ReadHeld::Value(850_000), "the series holds each side's own score per region");
    assert_eq!(side_series.at(0, side_key(7, superiority_sides::KIND_COUNTRY, 6)), ReadHeld::Value(150_000));
    assert_eq!(side_series.at(0, side_key(8, superiority_sides::KIND_COUNTRY, 6)), ReadHeld::Value(290_000));
    assert!(matches!(side_series.dark(2), Some(ReadDark::Blind(why)) if why.ends_with("at this hour")));
    assert!(matches!(side_series.dark(6), Some(ReadDark::Gap(_))));
    assert_eq!(superiority_sides::split_series_key(side_key(8, superiority_sides::KIND_COUNTRY, 6)), (8, superiority_sides::KIND_COUNTRY, 6));
    let handle = (1 << 32) | 88;
    assert_eq!(superiority_sides::series_key(8, superiority_sides::KIND_FACTION, handle).map(superiority_sides::split_series_key), Some((8, superiority_sides::KIND_FACTION, handle)), "a faction's id is the game's handle, generation above index, and has its own key, so a faction side never darkens the series");
    assert_eq!(superiority_sides::series_key(8, superiority_sides::KIND_FACTION, 1 << 40), None, "an id wider than the key's room has no key");
    let narrow = side_key(8, superiority_sides::KIND_COUNTRY, 6);
    assert_eq!((narrow, superiority_sides::side_part(narrow)), ((8 << 32) | (2 << 30) | 6, (2 << 30) | 6), "an id that fits keeps the layout a version-1 form was written in, so such a form reads as it did");
    let wide = side_key(8, superiority_sides::KIND_FACTION, handle);
    assert_eq!(superiority_sides::split_series_key(superiority_sides::side_part(wide)), (0, superiority_sides::KIND_FACTION, handle), "a wide side's part keeps its kind and id");

    assert!(side_hours[&2].missing.as_deref().is_some_and(|why| why.ends_with("at this hour")));
    assert!(side_hours[&3].missing.as_deref().is_some_and(|why| why.contains("Per-side air superiority is")));
    assert!(side_hours[&4].missing.as_deref().is_some_and(|why| why.contains("Per-side air superiority is")));

    let view_camp = campaign();
    let view_hours = states(&view_camp, Registration::Chain(&superiority::DATASET), &SUPERIORITY.instance(SUPERIORITY.defaults()));
    let country_table = countries(&[
        (4, "KQA", "Zedland", Paint::Series(3)),
        (5, "KQB", "Bexmark", Paint::Series(1)),
        (6, "KQD", "Dupone", Paint::Series(2)),
        (7, "KQD", "Duptwo", Paint::Series(4)),
    ]);

    let sides_beside_arr = [Side::Read(Arc::clone(&country_table)), Side::Read(Arc::new(side_hours[&0].clone()))];
    let beside = Beside::new(REGION.beside(), &sides_beside_arr);

    let default_opts = REGION.options([]).unwrap();
    let per_side = superiority_region::project(&default_opts, &view_hours[&0], &Population::default(), &beside, 0).unwrap();
    let keys: Vec<&str> = per_side.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["8", "7"], "default mode is Per side and default order is Most contested first (region 8 310/290 before region 7 850/150)");
    let readout = per_side.rows.column(col::READOUT).unwrap();
    assert_eq!(per_side.spec.0.readout_header.as_deref(), Some("Superiority"));
    assert_eq!(widget_data::frame::said(&per_side.spec.0.foot), format!("{} Regions \u{b7} Every Theatre", per_side.rows.len()), "the foot says how many regions it lists and over which theatres");
    assert_eq!(per_side.rows.cell(0, readout), &known("Contested"));
    assert_eq!(per_side.rows.cell(1, readout), &known("North Pact"), "a region held reads as the side that holds it");
    let f7_col = per_side.rows.column("part:f:7").expect("North Pact faction side part");
    let c_kqc_col = per_side.rows.column("part:c:KQC").expect("KQC lone side part");
    assert_eq!(per_side.rows.cell(1, f7_col), &fixed5(850_000), "leader KQA's score represents North Pact; member KQB adds no second part");
    assert_eq!(per_side.rows.cell(1, c_kqc_col), &fixed5(150_000));
    assert_eq!(per_side.rows.columns()[f7_col].paint, Some(widget_data::series::faction_paint(7)), "a faction side draws in its faction's one colour, the one the race and the timeline give it, not its leader's");

    let active_opts = REGION.options([("order".to_owned(), OptionValue::Choice(Arc::from("active")))]).unwrap();
    let by_activity = superiority_region::project(&active_opts, &view_hours[&0], &Population::default(), &beside, 0).unwrap();
    let active_keys: Vec<&str> = by_activity.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(active_keys, ["7", "8"], "Most active puts total 1000 above total 600");

    let named_opts = REGION.options([("order".to_owned(), OptionValue::Choice(Arc::from("name")))]).unwrap();
    let by_name = superiority_region::project(&named_opts, &view_hours[&0], &Population::default(), &beside, 0).unwrap();
    let name_keys: Vec<&str> = by_name.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(name_keys, ["7", "8"], "High Ridge sorts before Low Basin");

    let vp_opts = |tag: &str, order: &str| {
        REGION
            .options([
                ("mode".to_owned(), OptionValue::Choice(Arc::from("viewpoint"))),
                ("order".to_owned(), OptionValue::Choice(Arc::from(order))),
                ("country".to_owned(), OptionValue::Country(Some(Arc::from(tag)))),
            ])
            .unwrap()
    };
    let vp_contested = superiority_region::project(&vp_opts("KQA", "contested"), &view_hours[&0], &Population::default(), &beside, 0).unwrap();
    let vp_keys: Vec<&str> = vp_contested.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(vp_keys, ["8", "7", "12"], "Most contested first: 8 (52.5%) before 7 (75%), unrecorded 12 last");
    let vp_readout = vp_contested.rows.column(col::READOUT).unwrap();
    assert_eq!(vp_contested.rows.cell(0, vp_readout), &known("Contested"));
    assert_eq!(vp_contested.rows.cell(1, vp_readout), &known("Zedland"));
    assert!(matches!(vp_contested.rows.cell(2, vp_readout), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains(NEGATIVE_SCORE)));

    let vp_enemy = superiority_region::project(&vp_opts("KQB", "contested"), &view_hours[&0], &Population::default(), &beside, 0).unwrap();
    assert_eq!(vp_enemy.rows.cell(0, vp_enemy.rows.column(col::READOUT).unwrap()), &known("Enemies"));

    let mut named = Table::new(vec![Column::new("name", "Region")]);
    named.push(RowKey::from("30"), vec![known("Far Coast")]).unwrap();
    let pinned_beside_arr = [Side::Read(Arc::clone(&country_table)), Side::Read(Arc::new(side_hours[&0].clone())), Side::Read(Arc::new(State::new(named)))];
    let pinned_beside = Beside::new(REGION.beside(), &pinned_beside_arr);
    let pinned_opts = REGION.options([("regions".to_owned(), OptionValue::Rows(vec![Arc::from("30"), Arc::from("7")]))]).unwrap();
    let pinned = superiority_region::project(&pinned_opts, &view_hours[&0], &Population::default(), &pinned_beside, 0).unwrap();
    let pinned_keys: Vec<&str> = pinned.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(pinned_keys, ["30", "7", "8"], "the chosen regions come first, in the order chosen, beside every active region");
    assert!(matches!(pinned.rows.cell(0, pinned.rows.column(col::NAME).unwrap()), Cell::Text(text) if text.text().map(|t| t.as_str()) == Some("Far Coast")));
    assert!(matches!(pinned.rows.cell(0, pinned.rows.column(col::READOUT).unwrap()), Cell::Text(TextValue::NotApplicable(_))), "a chosen region without air activity holds no state");
    let vp_pinned_opts = REGION
        .options([
            ("mode".to_owned(), OptionValue::Choice(Arc::from("viewpoint"))),
            ("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))),
            ("regions".to_owned(), OptionValue::Rows(vec![Arc::from("12")])),
        ])
        .unwrap();
    let vp_pinned = superiority_region::project(&vp_pinned_opts, &view_hours[&0], &Population::default(), &pinned_beside, 0).unwrap();
    let vp_pinned_keys: Vec<&str> = vp_pinned.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(vp_pinned_keys, ["12", "8", "7"], "the viewpoint pins its chosen regions first too");

    let vp_no_country = REGION.options([("mode".to_owned(), OptionValue::Choice(Arc::from("viewpoint")))]).unwrap();
    assert_eq!(superiority_region::project(&vp_no_country, &view_hours[&0], &Population::default(), &beside, 0).unwrap_err(), views::common::choose_country());
    assert!(superiority_region::project(&vp_opts("KZZ", "contested"), &view_hours[&0], &Population::default(), &beside, 0).unwrap_err() == views::common::country_absent(), "a country no slot holds is not here, with the chooser");
    assert!(superiority_region::project(&vp_opts("KQD", "contested"), &view_hours[&0], &Population::default(), &beside, 0).unwrap_err() == views::common::shared_tag());
    assert!(superiority_region::project(&vp_opts("KQA", "contested"), &view_hours[&2], &Population::default(), &beside, 2).unwrap_err().to_string().contains("Air superiority is"));

    let wing = |region: u32, wings: i64| AirRegionWingRow { region, wings };
    let wings_rec = recording(3, |s, h| match h {
        0 => snapshot(s, TableId::AirRegionWings, &[wing(7, 3), wing(8, 1)]),
        1 => snapshot(s, TableId::AirRegionWings, &[wing(7, 1_200)]),
        _ => {}
    });
    let wings_camp = Campaign { facts: facts(), recording: wings_rec, stretches: vec![(0, 0, 2)], span: Span::new(0, 2).unwrap(), witnessed: BTreeMap::new() };
    let wings_reg = Registration::Chain(&region_wings::DATASET);
    let wings_inst = REGION_WINGS.instance(REGION_WINGS.defaults());
    let wings_hours = states(&wings_camp, wings_reg, &wings_inst);
    assert!(wings_hours[&1].table.position(&RowKey::from("8")).is_none(), "a region whose wings all left holds no row");
    assert!(wings_hours[&2].missing.as_deref().is_some_and(|why| why.contains("Air wings by region are")));
    let notes = |hour: i32, opts: &views::Options| {
        let sides = [Side::Read(Arc::clone(&country_table)), Side::Read(Arc::new(side_hours[&0].clone())), Side::Read(Arc::new(State::new(Table::new(vec![Column::new("name", "Region")])))), Side::Read(Arc::new(wings_hours[&hour].clone()))];
        let model = superiority_region::project(opts, &view_hours[&0], &Population::default(), &Beside::new(REGION.beside(), &sides), 0).unwrap();
        let note = model.rows.column(col::READOUT_NOTE).unwrap();
        model.rows.rows().iter().enumerate().map(|(i, r)| (r.key.as_str().to_owned(), model.rows.cell(i, note).clone())).collect::<Vec<(String, Cell)>>()
    };
    let pinned_30 = REGION.options([("regions".to_owned(), OptionValue::Rows(vec![Arc::from("30")]))]).unwrap();
    assert_eq!(notes(0, &pinned_30), [("30".to_owned(), known("0 air wings")), ("8".to_owned(), known("1 air wing")), ("7".to_owned(), known("3 air wings"))], "each region reads its recorded air wings beside its state; a region without a row holds none");
    assert_eq!(notes(1, &vp_opts("KQA", "contested"))[1], ("7".to_owned(), known("1,200 air wings")), "the viewpoint reads them too");
    assert!(notes(2, &default_opts).iter().all(|(_, cell)| matches!(cell, Cell::Text(TextValue::NotRecorded(_)))), "an hour whose wing counts are not known says so in every row, never zero");

    let mut listed: Vec<String> = views::choices::listed(&superiority_sides::SIDE_CHOICES, &side_hours[&0]).into_iter().map(|l| l.key).collect();
    listed.sort();
    assert_eq!(listed, ["c:KQC", "f:7"], "the sides compared are chosen from the hour's recorded war sides");
    let sides_opts = |keys: &[&str]| REGION.options([("sides".to_owned(), OptionValue::Rows(keys.iter().map(|k| Arc::from(*k)).collect()))]).unwrap();
    let pact = superiority_region::project(&sides_opts(&["f:7"]), &view_hours[&0], &Population::default(), &beside, 0).unwrap();
    assert!(pact.rows.column("part:c:KQC").is_none(), "a side not compared draws no part");
    let pact_keys: Vec<&str> = pact.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(pact_keys, ["7", "8"], "both regions stay listed; shares are of the compared sides only (region 7: North Pact alone)");
    let pact_readout = pact.rows.column(col::READOUT).unwrap();
    assert_eq!(pact.rows.cell(0, pact_readout), &known("North Pact"));
    assert_eq!(pact.rows.cell(0, pact.rows.column(col::WHOLE).unwrap()), &fixed5(850_000), "the whole is the compared sides' total");
    let lone = superiority_region::project(&sides_opts(&["c:KQC", "f:99"]), &view_hours[&0], &Population::default(), &beside, 0).unwrap();
    assert!(lone.spec.0.warnings.iter().any(|w| w.contains("f:99")), "a chosen side the hour does not hold is named");
    assert!(superiority_region::project(&sides_opts(&["f:99"]), &view_hours[&0], &Population::default(), &beside, 0).unwrap_err() == views::choices::chosen_gone(&native_air::superiority_sides::SIDES_OPTION, true), "a saved side the recording lacks is gone, with the chooser");

    let excluded_col = side_hours[&0].table.column(superiority_sides::COL_EXCLUDED).unwrap();
    let excluded: Vec<&Cell> = (0..side_hours[&0].table.len()).map(|row| side_hours[&0].table.cell(row, excluded_col)).collect();
    assert!(excluded.windows(2).all(|pair| pair[0] == pair[1]), "the excluded count is one figure for the hour");
    let excluded_n = excluded[0].value().and_then(Value::measured).map(|n| n.trunc()).unwrap();
    assert_eq!(per_side.spec.0.caption, (excluded_n > 0).then(|| TextValue::Known(Text::new(format!("Excluded sides: {excluded_n}")).unwrap())), "the only caption is the count of sides left out, never a sentence repeating the title");
    assert_eq!(per_side.spec.0.caption_right, None);

    let theatre_regions = |missing: Option<&str>| {
        let mut table = Table::new(vec![Column::new("theatre", "Air Theatre")]);
        table.push(RowKey::from("1/7"), vec![count(Some(1), None, None)]).unwrap();
        table.push(RowKey::from("2/8"), vec![count(Some(2), None, None)]).unwrap();
        let mut state = State::new(table);
        state.missing = missing.map(widget_data::missing::Missing::from);
        Arc::new(state)
    };
    let theatre_beside = |missing: Option<&str>| {
        [
            Side::Read(Arc::clone(&country_table)),
            Side::Read(Arc::new(side_hours[&0].clone())),
            Side::Read(Arc::new(State::new(Table::new(vec![Column::new("name", "Region")])))),
            Side::Read(Arc::new(wings_hours[&0].clone())),
            Side::Read(Arc::new(State::new(Table::new(vec![Column::new("name", "Air Theatre")])))),
            Side::Read(theatre_regions(missing)),
        ]
    };
    let in_first = theatre_beside(None);
    let in_first = Beside::new(REGION.beside(), &in_first);
    let theatre_opts = |extra: Vec<(String, OptionValue)>| REGION.options([("theatres".to_owned(), OptionValue::Rows(vec![Arc::from("1")]))].into_iter().chain(extra)).unwrap();
    let only_first = superiority_region::project(&theatre_opts(vec![]), &view_hours[&0], &Population::default(), &in_first, 0).unwrap();
    assert_eq!(only_first.rows.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["7"], "only regions of the chosen air theatres");
    let vp_first = superiority_region::project(&theatre_opts(vec![("mode".to_owned(), OptionValue::Choice(Arc::from("viewpoint"))), ("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]), &view_hours[&0], &Population::default(), &in_first, 0).unwrap();
    assert_eq!(vp_first.rows.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["7"], "the viewpoint filters by theatre too");
    let pinned_outside = superiority_region::project(&theatre_opts(vec![("regions".to_owned(), OptionValue::Rows(vec![Arc::from("8")]))]), &view_hours[&0], &Population::default(), &in_first, 0).unwrap();
    assert_eq!(pinned_outside.rows.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["8", "7"]);
    assert!(matches!(pinned_outside.rows.cell(0, pinned_outside.rows.column(col::READOUT).unwrap()), Cell::Text(TextValue::NotApplicable(why)) if why.as_str() == superiority_region::OUTSIDE_THEATRES), "a chosen region outside the theatres says so");
    let unknown = theatre_beside(Some("The regions of the air theatres are not known at this hour"));
    assert_eq!(superiority_region::project(&theatre_opts(vec![]), &view_hours[&0], &Population::default(), &Beside::new(REGION.beside(), &unknown), 0).unwrap_err(), views::not_recorded("The regions of the air theatres are not known at this hour"));
}

struct Hours {
    chunks: Vec<Span>,
    hours: Vec<(i32, Vec<u8>)>,
    levels: [Vec<(i32, Vec<u8>)>; LEVELS.len()],
}

impl Source for Hours {
    fn chunks(&self) -> &[Span] {
        &self.chunks
    }

    fn hours(&mut self, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        let shows = through.min(self.chunks[0].last());
        self.hours.iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
        Ok(shows)
    }

    fn level(&mut self, level: usize, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        let span = level_span(self.chunks[0], LEVELS[level]);
        let shows = through.min(span.last());
        self.levels[level].iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
        Ok(shows)
    }
}

fn series_hours(first: i32, last: i32, mut each: impl FnMut(i32, &mut SeriesOut)) -> Hours {
    let mut out = SeriesOut::new("absent");
    let hours: Vec<(i32, Vec<u8>)> = (first..=last)
        .map(|hour| {
            out.begin(hour);
            each(hour, &mut out);
            let mut bytes = Vec::new();
            if hour == first {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect();
    let chunk = Span::new(first, last).unwrap();
    let levels = level::build(chunk, &hours).unwrap();
    Hours { chunks: vec![chunk], hours, levels }
}

fn tagged(gains: Vec<chart_read::Gain>, shift: u32) -> Vec<(i32, Gain)> {
    gains
        .into_iter()
        .map(|g| {
            let hour = match &g {
                chart_read::Gain::Hour { hour, .. } => *hour,
                chart_read::Gain::Closed { bucket } => i32::try_from((bucket + 1) << shift).unwrap(),
            };
            (hour, Gain::Series(g))
        })
        .collect()
}

struct Played {
    window: Arc<Window>,
    edge: Edge,
    shift: u32,
}

impl Played {
    fn open(source: &mut Hours, first: i32, last: i32, shift: u32) -> Self {
        let mut read = chart_read::read(source, None, first, last, shift).unwrap();
        let gains = tagged(std::mem::take(&mut read.gains), shift);
        let edge = read.edge.clone();
        let from = i32::try_from(bucket_start(read.first, shift)).unwrap().max(source.chunks[0].first());
        Self { window: Window::new(Base::Series(Box::new(read)), from, last, gains), edge, shift }
    }

    fn slice(&self, through: i32) -> Slice {
        Slice { window: Arc::clone(&self.window), through }
    }

    fn extend(&mut self, source: &mut Hours, through: i32) -> Vec<(i32, Gain)> {
        let appended = self.edge.append(source, through);
        assert_eq!(appended.failed, None);
        let gains = tagged(appended.gains, self.shift);
        assert!(self.window.extend(through, gains.clone()));
        gains
    }
}

fn holders_table(entries: &[(&str, &str, u32, i32, Option<i32>, Paint)]) -> Arc<State> {
    let mut table = Table::new(dataset::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for &(tag, name, slot, first, last, paint) in entries {
        let last_cell = last.map_or(Cell::Empty, |h| count(Some(i64::from(h)), None, None));
        table
            .push(
                RowKey::new(format!("{tag}#{slot}@{first}")),
                vec![
                    known(name),
                    Cell::Paint(paint),
                    Cell::Art(dataset::art::flag([tag], tag)),
                    known(tag),
                    count(Some(i64::from(slot)), None, None),
                    count(Some(i64::from(first)), None, None),
                    last_cell,
                ],
            )
            .unwrap();
    }
    Arc::new(State::new(table))
}

fn region_names_table(entries: &[(u32, &str)]) -> Arc<State> {
    let mut table = Table::new(superiority::table_columns());
    let zero = Cell::Value(Value::known(Fixed::ZERO));
    for &(region, name) in entries {
        table
            .push(
                RowKey::new(format!("3>{region}")),
                vec![count(Some(3), None, None), count(Some(i64::from(region)), None, None), known(name), zero.clone(), zero.clone(), zero.clone()],
            )
            .unwrap();
    }
    Arc::new(State::new(table))
}

#[test]
fn superiority_timeline_follows_a_country_changing_slot_with_gaps_missing_and_stepping() {
    assert!(TIMELINE.hosted().is_ok());
    let k_slot7_r7 = row_id(7, 7);
    let k_slot3_r7 = row_id(3, 7);
    let k_slot3_r8 = row_id(3, 8);
    let k_slot5_r9 = row_id(5, 9);

    let mut source = series_hours(0, 80, |h, out| {
        if (48..=63).contains(&h) {
            out.dark(Dark::Gap(Arc::from("Recording paused")));
            return;
        }
        out.lit();
        let sk = |slot: u32, measure: Measure| sided::key(slot, 7, measure).unwrap();
        let scores = |out: &mut SeriesOut, slot: u32, friendly: i64, enemy: i64| {
            out.set(sk(slot, Measure::Friendly), Reading::Value(friendly));
            out.set(sk(slot, Measure::Enemy), Reading::Value(enemy));
        };
        if h < 32 {
            out.set(k_slot7_r7, Reading::Value(7_500));
            out.set(k_slot3_r7, Reading::Value(2_000));
            scores(out, 7, 300_000, 100_000);
            scores(out, 3, 200_000, 800_000);
        } else if h < 70 {
            out.set(k_slot7_r7, Reading::Value(1_000));
            out.set(k_slot3_r7, Reading::Value(6_250));
            scores(out, 7, 100_000, 900_000);
            scores(out, 3, 625_000, 375_000);
        } else {
            out.set(k_slot7_r7, Reading::Value(1_000));
            out.set(k_slot3_r7, Reading::Value(8_100));
            scores(out, 7, 100_000, 900_000);
            scores(out, 3, 810_000, 190_000);
        }
        out.set(k_slot5_r9, Reading::Value(9_000));
        if h >= 72 {
            out.set(k_slot3_r8, Reading::AtLeast(5_000, Arc::from("Partial air reading")));
        }
    });

    let holders = holders_table(&[
        ("KQA", "Zedland", 7, 0, Some(31), Paint::Series(3)),
        ("KQB", "Bexmark", 3, 0, Some(31), Paint::Series(1)),
        ("KQA", "Zedland", 3, 32, None, Paint::Series(3)),
        ("KQC", "Crestvale", 7, 32, None, Paint::Series(2)),
        ("KQD", "Vornia", 5, 0, None, Paint::Series(4)),
    ]);
    let places = region_names_table(&[(7, "High Ridge")]);
    let sides = [Side::Read(holders), Side::Read(places)];
    let beside = Beside::new(TIMELINE.beside(), &sides);
    let opts = TIMELINE.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();

    let mut played = Played::open(&mut source, 0, 68, 4);
    let model_68 = superiority_timeline::project(&opts, &played.slice(68), &beside, 68).unwrap();
    let lane_keys: Vec<&str> = model_68.lanes.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(lane_keys, ["7"], "KQA sees only its own region 7, never KQD's region 9");
    let name_col = model_68.lanes.column("name").unwrap();
    assert_eq!(model_68.lanes.cell(0, name_col), &known("High Ridge"));
    assert_eq!(model_68.spec.0.gaps.len(), 1);
    assert_eq!((model_68.spec.0.gaps[0].first, model_68.spec.0.gaps[0].last), (48, 63));

    let tile_at = |model: &widget_models::heat::LanesModel, hour: i32| {
        model
            .runs
            .rows()
            .filter_map(|r| r.cells.first())
            .find(|run| run.lane == RowKey::from("7") && run.start <= hour && run.end.is_none_or(|e| e >= hour))
            .map(|run| run.tile.clone())
    };
    assert_eq!(
        tile_at(&model_68, 10),
        Some(Tile::Level(Value::known(Fixed::from_i64(7_500, 2).unwrap()))),
        "before the slot change at hour 32, KQA reads slot 7's 75.00%, not KQB's slot 3 20.00%"
    );
    assert_eq!(
        tile_at(&model_68, 40),
        Some(Tile::Level(Value::known(Fixed::from_i64(6_250, 2).unwrap()))),
        "after moving to slot 3 at hour 32, KQA reads slot 3's 62.50%, not KQC's slot 7 10.00%"
    );

    let score_at = |model: &widget_models::heat::LanesModel, hour: i32| {
        model.scores.rows().filter_map(|r| r.cells.first()).find(|s| s.lane == RowKey::from("7") && s.start <= hour && s.end.is_none_or(|e| e >= hour)).map(|s| (s.friendly.clone(), s.enemy.clone()))
    };
    let score = |raw: i64| Value::known(Fixed::from_i64(raw, 5).unwrap());
    assert_eq!(score_at(&model_68, 10), Some((score(300_000), score(100_000))), "each lane holds both sides' scores of the slot the country held then");
    assert_eq!(score_at(&model_68, 40), Some((score(625_000), score(375_000))));
    assert_eq!(model_68.spec.0.scores.as_deref(), Some(superiority_timeline::AIR_SCORE));
    let part = model_68.spec.0.drill.as_ref().and_then(|d| d.part("7")).expect("a region lane drills");
    assert_eq!((&*part.title, &*part.name, part.ids.as_slice()), ("High Ridge Air Superiority", "High Ridge", &[Arc::from("7")][..]));
    let into = |path: &[&str], root: usize, label: Option<&str>| opts.drilled(Some(Drilled { path: path.iter().map(|p| Arc::from(*p)).collect(), root, label: label.map(Arc::from) }));
    let drilled = into(&["7"], 0, None);
    let mut drilled_68 = superiority_timeline::project(&drilled, &played.slice(68), &beside, 68).unwrap();
    assert_eq!(drilled_68.lanes.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["7"], "a drilled region shows only itself");
    assert!(drilled_68.spec.0.drilled() && drilled_68.spec.0.drill.as_ref().is_some_and(|d| d.trail[0].title.as_ref() == "High Ridge Air Superiority"), "its header names the region");
    assert_eq!(drilled_68.lanes.cell(0, name_col), &known(superiority_timeline::FRIENDLY_SHARE), "so its lane names what it shows");
    assert_eq!(drilled_68.scores, model_68.scores, "with the region's own scores");
    let rooted = superiority_timeline::project(&into(&["99"], 1, Some("Nowhere Sound")), &played.slice(68), &beside, 68);
    assert_eq!(rooted.err(), Some(views::common::drill_gone("Nowhere Sound")), "a widget rooted at a region the recording lacks says so by name and offers the way out");

    let mut stepped = model_68;
    let step_gains = played.extend(&mut source, 71);
    superiority_timeline::step(&drilled, &played.slice(71), &beside, &mut drilled_68, &step_gains, 71).unwrap();
    assert_eq!(*drilled_68, *superiority_timeline::project(&drilled, &played.slice(71), &beside, 71).unwrap(), "a drilled region steps like a fresh projection");
    superiority_timeline::step(&opts, &played.slice(71), &beside, &mut stepped, &step_gains, 71).unwrap();
    let fresh_71 = superiority_timeline::project(&opts, &played.slice(71), &beside, 71).unwrap();
    assert_eq!(*stepped, *fresh_71, "fast-path step equals fresh projection");
    assert_eq!(score_at(&stepped, 71), Some((score(810_000), score(190_000))), "a step appends the scores that changed");
    assert_eq!(tile_at(&fresh_71, 71), Some(Tile::Level(Value::known(Fixed::from_i64(8_100, 2).unwrap()))));

    let enter_gains = played.extend(&mut source, 73);
    superiority_timeline::step(&opts, &played.slice(73), &beside, &mut stepped, &enter_gains, 73).unwrap();
    let fresh_73 = superiority_timeline::project(&opts, &played.slice(73), &beside, 73).unwrap();
    assert_eq!(stepped.lanes.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["8", "7"], "while playing, a region active for the first time enters at the top and the others keep their places");
    assert_eq!(stepped.runs, fresh_73.runs, "and its readings are a fresh projection's");
    let lane_keys_73: Vec<&str> = fresh_73.lanes.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(lane_keys_73, ["7", "8"]);
    let r8_tile = fresh_73
        .runs
        .rows()
        .filter_map(|r| r.cells.first())
        .find(|run| run.lane == RowKey::from("8") && run.start <= 73 && run.end.is_none_or(|e| e >= 73))
        .map(|run| &run.tile);
    assert!(
        matches!(r8_tile, Some(Tile::Level(Value::Partial { value, reason, bound: Bound::AtLeast })) if *value == Fixed::from_i64(5_000, 2).unwrap() && reason.as_str().contains("Partial air reading")),
        "AtLeast reading renders as a partial lower-bound level with its reason: {r8_tile:?}"
    );

    let mut far = Table::new(vec![Column::new("name", "Region")]);
    far.push(RowKey::from("30"), vec![known("Far Coast")]).unwrap();
    let pinned_sides = [sides[0].clone(), sides[1].clone(), Side::Read(Arc::new(State::new(far)))];
    let pinned_beside = Beside::new(TIMELINE.beside(), &pinned_sides);
    let pinned_opts = TIMELINE
        .options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))), ("regions".to_owned(), OptionValue::Rows(vec![Arc::from("30"), Arc::from("8")]))])
        .unwrap();
    let pinned = superiority_timeline::project(&pinned_opts, &played.slice(73), &pinned_beside, 73).unwrap();
    let pinned_keys: Vec<&str> = pinned.lanes.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(pinned_keys, ["30", "8"], "once picked, the widget shows exactly the chosen regions, in the order chosen");
    let by_hand = TIMELINE
        .options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))), ("laneOrder".to_owned(), OptionValue::Rows(vec![Arc::from("8")]))])
        .unwrap();
    let dragged = superiority_timeline::project(&by_hand, &played.slice(73), &beside, 73).unwrap();
    assert_eq!(dragged.lanes.rows().first().map(|r| r.key.as_str()), Some("8"), "a lane dragged to the top stays there; the rest of the default set follows");
    assert_eq!(pinned.lanes.cell(0, name_col), &known("Far Coast"), "a chosen region without activity is named from the recording's strategic regions");
    assert!(pinned.runs.rows().filter_map(|r| r.cells.first()).all(|run| run.lane != RowKey::from("30")), "and holds no run: no activity, never zero");
    let mut pinned_stepped = superiority_timeline::project(&pinned_opts, &played.slice(73), &pinned_beside, 73).unwrap();
    let late_gains = played.extend(&mut source, 76);
    superiority_timeline::step(&pinned_opts, &played.slice(76), &pinned_beside, &mut pinned_stepped, &late_gains, 76).unwrap();
    assert_eq!(*pinned_stepped, *superiority_timeline::project(&pinned_opts, &played.slice(76), &pinned_beside, 76).unwrap(), "a pinned timeline steps like a fresh projection");

    let mut members = Table::new(vec![Column::new("theatre", "Air Theatre")]);
    members.push(RowKey::from("1/8"), vec![count(Some(1), None, None)]).unwrap();
    let theatre_sides = [sides[0].clone(), sides[1].clone(), Side::Read(Arc::new(State::new(Table::new(vec![Column::new("name", "Region")])))), Side::Read(Arc::new(State::new(Table::new(vec![Column::new("name", "Air Theatre")])))), Side::Read(Arc::new(State::new(members)))];
    let theatre_beside = Beside::new(TIMELINE.beside(), &theatre_sides);
    let theatre_opts = TIMELINE.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))), ("theatres".to_owned(), OptionValue::Rows(vec![Arc::from("1")]))]).unwrap();
    let mut in_theatre = superiority_timeline::project(&theatre_opts, &played.slice(73), &theatre_beside, 73).unwrap();
    assert_eq!(in_theatre.lanes.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["8"], "only regions of the chosen air theatres");
    let theatre_gains = played.extend(&mut source, 77);
    superiority_timeline::step(&theatre_opts, &played.slice(77), &theatre_beside, &mut in_theatre, &theatre_gains, 77).unwrap();
    assert_eq!(*in_theatre, *superiority_timeline::project(&theatre_opts, &played.slice(77), &theatre_beside, 77).unwrap(), "a change in a region outside the theatres steps nothing");

    let no_country = TIMELINE.options([]).unwrap();
    assert!(superiority_timeline::project(&no_country, &played.slice(68), &beside, 68).unwrap_err() == views::common::choose_country());
    assert!(superiority_timeline::project(&opts, &played.slice(68), &Beside::NONE, 68).unwrap_err().to_string().contains("world.holders"));
}

fn sides_table(entries: &[(u32, &str, &str, u64, Paint)]) -> Arc<State> {
    let mut table = Table::new(superiority_sides::table_columns());
    for &(region, key, name, series_side, paint) in entries {
        table
            .push(
                RowKey::new(format!("{region}>{key}")),
                vec![
                    count(Some(i64::from(region)), None, None),
                    known("High Ridge"),
                    known(key),
                    known(name),
                    Cell::Paint(paint),
                    fixed5(100_000),
                    Cell::Empty,
                    count(Some(0), None, None),
                    count(Some(i64::try_from(series_side).unwrap()), None, None),
                ],
            )
            .unwrap();
    }
    Arc::new(State::new(table))
}

#[test]
fn superiority_sides_timeline_shares_every_side_per_region_filters_sides_and_theatres_and_steps() {
    use native_air::superiority_sides::{KIND_COUNTRY, KIND_FACTION, KIND_REASON, series_key};
    use native_air::superiority_sides_timeline::{self, SIDES_TIMELINE};
    assert!(SIDES_TIMELINE.hosted().is_ok());
    let pact = |region: u32| series_key(region, KIND_FACTION, 7).unwrap();
    let lone = |region: u32| series_key(region, KIND_COUNTRY, 6).unwrap();
    let mut source = series_hours(0, 80, |h, out| {
        if (48..=63).contains(&h) {
            out.dark(Dark::Gap(Arc::from("Recording paused")));
            return;
        }
        out.lit();
        out.set(pact(7), Reading::Value(if h < 32 { 750_000 } else { 100_000 }));
        out.set(lone(7), Reading::Value(if h < 32 { 250_000 } else { 200_000 }));
        out.set(lone(8), Reading::Value(if h < 70 { 300_000 } else { 400_000 }));
        if h >= 72 {
            out.set(series_key(9, KIND_REASON, 0).unwrap(), Reading::Missing(Arc::from("One or more sides had unrecorded scores")));
        }
    });
    let pact_side = superiority_sides::side_part(pact(0));
    let lone_side = superiority_sides::side_part(lone(0));
    let table = sides_table(&[(7, "f:7", "North Pact", pact_side, Paint::Series(3)), (7, "c:KQC", "Crestvale", lone_side, Paint::Series(2))]);
    let beside_of = |theatres: Option<Arc<State>>| {
        let mut sides = vec![Side::Read(holders_table(&[])), Side::Read(Arc::clone(&table)), Side::Read(Arc::new(State::new(Table::new(vec![Column::new("name", "Region")]))))];
        if let Some(regions) = theatres {
            sides.push(Side::Read(Arc::new(State::new(Table::new(vec![Column::new("name", "Air Theatre")])))));
            sides.push(Side::Read(regions));
        }
        sides
    };
    let plain = beside_of(None);
    let beside = Beside::new(SIDES_TIMELINE.beside(), &plain);
    let opts = SIDES_TIMELINE.options([]).unwrap();

    let mut played = Played::open(&mut source, 0, 68, 4);
    let model = superiority_sides_timeline::project(&opts, &played.slice(68), &beside, 68).unwrap();
    assert_eq!(model.lanes.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["7", "8"], "no viewpoint asked: every active region");
    let categories: Vec<(&str, &str)> = model.spec.0.categories.iter().map(|c| (&*c.key, &*c.label)).collect();
    assert!(categories.contains(&(&*pact_side.to_string(), "North Pact")) && categories.contains(&(&*lone_side.to_string(), "Crestvale")), "each side is named from the recording: {categories:?}");
    let tile_at = |model: &widget_models::heat::LanesModel, lane: &str, hour: i32| {
        model.runs.rows().filter_map(|r| r.cells.first()).find(|run| run.lane == RowKey::from(lane) && run.start <= hour && run.end.is_none_or(|e| e >= hour)).map(|run| run.tile.clone())
    };
    let share = |units: i64| Value::known(Fixed::from_i64(units, 4).unwrap());
    let parts = |list: &[(u64, i64)]| Tile::Parts(list.iter().map(|&(side, units)| (Arc::from(side.to_string()), share(units))).collect::<Vec<_>>().into());
    assert_eq!(tile_at(&model, "7", 10), Some(parts(&[(pact_side, 7_500), (lone_side, 2_500)])), "every side's share of the region, as the old sides mode hovered");
    assert_eq!(tile_at(&model, "7", 40), Some(parts(&[(pact_side, 3_333), (lone_side, 6_667)])), "shares add up to the whole, the largest remainder rounding up");
    assert_eq!(model.spec.0.gaps.len(), 1);

    let mut stepped = model;
    let gains = played.extend(&mut source, 71);
    superiority_sides_timeline::step(&opts, &played.slice(71), &beside, &mut stepped, &gains, 71).unwrap();
    assert_eq!(*stepped, *superiority_sides_timeline::project(&opts, &played.slice(71), &beside, 71).unwrap(), "a step equals a fresh projection");
    let enter = played.extend(&mut source, 73);
    superiority_sides_timeline::step(&opts, &played.slice(73), &beside, &mut stepped, &enter, 73).unwrap();
    let fresh = superiority_sides_timeline::project(&opts, &played.slice(73), &beside, 73).unwrap();
    assert_eq!(stepped.lanes.rows().first().map(|r| r.key.as_str()), Some("9"), "an entering lane slides in at the top while playing");
    assert!(matches!(tile_at(&fresh, "9", 73), Some(Tile::Level(Value::NotRecorded(why))) if why.as_str().contains("unrecorded scores")), "a region whose sides are not all known is not recorded, never a guess");

    let only_lone = SIDES_TIMELINE.options([("sides".to_owned(), OptionValue::Rows(vec![Arc::from("c:KQC")]))]).unwrap();
    let filtered = superiority_sides_timeline::project(&only_lone, &played.slice(68), &beside, 68).unwrap();
    assert_eq!(tile_at(&filtered, "7", 10), Some(parts(&[(lone_side, 10_000)])), "shares are of the compared sides only");
    assert!(filtered.spec.0.categories.iter().all(|c| *c.key == *lone_side.to_string()), "a side not compared is not drawn");

    let mut members = Table::new(vec![Column::new("theatre", "Air Theatre")]);
    members.push(RowKey::from("1/8"), vec![count(Some(1), None, None)]).unwrap();
    let in_theatre = beside_of(Some(Arc::new(State::new(members))));
    let theatre_beside = Beside::new(SIDES_TIMELINE.beside(), &in_theatre);
    let theatre_opts = SIDES_TIMELINE.options([("theatres".to_owned(), OptionValue::Rows(vec![Arc::from("1")]))]).unwrap();
    let theatre = superiority_sides_timeline::project(&theatre_opts, &played.slice(68), &theatre_beside, 68).unwrap();
    assert_eq!(theatre.lanes.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["8"], "only regions of the chosen air theatres");

    let gone = |region: u32| series_key(region, KIND_FACTION, (1 << 32) | 88).unwrap();
    let mut source = series_hours(0, 20, |_, out| {
        out.lit();
        out.set(gone(7), Reading::Value(500_000));
        out.set(lone(7), Reading::Value(500_000));
    });
    let mut names = Table::new(vec![Column::new("name", "Name")]);
    names.push(RowKey::from(format!("faction#{}", (1u64 << 32) | 88).as_str()), vec![Cell::Text(TextValue::Known(widget_data::Text::new("Old Entente").unwrap()))]).unwrap();
    let empty = || Side::Read(Arc::new(State::new(Table::new(vec![Column::new("name", "Air Theatre")]))));
    let named = vec![Side::Read(holders_table(&[])), Side::Read(Arc::clone(&table)), Side::Read(Arc::new(State::new(Table::new(vec![Column::new("name", "Region")])))), empty(), empty(), Side::Read(Arc::new(State::new(names)))];
    let played = Played::open(&mut source, 0, 20, 4);
    let dissolved = superiority_sides_timeline::project(&opts, &played.slice(20), &Beside::new(SIDES_TIMELINE.beside(), &named), 20).unwrap();
    let gone_side = superiority_sides::side_part(gone(0)).to_string();
    assert!(dissolved.spec.0.categories.iter().any(|c| *c.key == *gone_side && &*c.label == "Old Entente"), "a faction no longer at the hour is named from its recorded name, never its handle: {:?}", dissolved.spec.0.categories);

    let war = |region: u32| series_key(region, superiority_sides::KIND_WAR, 6).unwrap();
    let mut source = series_hours(0, 20, |_, out| {
        out.lit();
        out.set(war(7), Reading::Value(400_000));
        out.set(lone(7), Reading::Value(600_000));
    });
    let both = vec![Side::Read(holders_table(&[("KQC", "Crestvale", 6, 0, None, Paint::Series(2))])), Side::Read(Arc::clone(&table)), Side::Read(Arc::new(State::new(Table::new(vec![Column::new("name", "Region")]))))];
    let played = Played::open(&mut source, 0, 20, 4);
    let led = superiority_sides_timeline::project(&opts, &played.slice(20), &Beside::new(SIDES_TIMELINE.beside(), &both), 20).unwrap();
    let mut labels: Vec<&str> = led.spec.0.categories.iter().map(|c| &*c.label).collect();
    labels.sort_unstable();
    assert_eq!(labels, ["Crestvale", "Crestvale and allies"], "a war side its leader names is told apart from the leader alone");

    let other = |region: u32| series_key(region, KIND_COUNTRY, 9).unwrap();
    let mut source = series_hours(0, 20, |_, out| {
        out.lit();
        out.set(other(7), Reading::Value(400_000));
        out.set(lone(7), Reading::Value(600_000));
    });
    let twins = vec![Side::Read(holders_table(&[("KQC", "Crestvale", 6, 0, None, Paint::Series(2)), ("KQD", "Crestvale", 9, 0, None, Paint::Series(4))])), Side::Read(Arc::clone(&table)), Side::Read(Arc::new(State::new(Table::new(vec![Column::new("name", "Region")]))))];
    let played = Played::open(&mut source, 0, 20, 4);
    let two = superiority_sides_timeline::project(&opts, &played.slice(20), &Beside::new(SIDES_TIMELINE.beside(), &twins), 20).unwrap();
    let mut labels: Vec<&str> = two.spec.0.categories.iter().map(|c| &*c.label).collect();
    labels.sort_unstable();
    assert_eq!(labels, ["Crestvale (KQC)", "Crestvale (KQD)"], "two countries of one name are each told by their tag");
}
