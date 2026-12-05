use std::collections::BTreeMap;
use std::sync::Arc;

use bake::testing::{assert_pin, check_dataset, states};
use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, StrategicRegion, TokenOf};
use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Arg, Facts, NameSource, Names, Registration, State};
use game_model::air_statistics::{PAIRS, localisation_key};
use native_air::statistic_channels::{self, CHANNELS};
use native_air::statistics::{self, CHANNEL_COLS, COL_NAME, SHARED_SLOT, STATISTICS};
use native_air::statistics_view::{self, DEFAULT};
use native_air::theatres::{self, THEATRE_REGIONS, THEATRES};
use replay_data::rows::{AirStatisticsRow, AirTheatreGroupRow, AirTheatreMemberRow, AirTheatreRow, AirWingRow, CountryLinkRow, TableId};
use timeline::Span;
use views::{Beside, OptionValue, Population, Side};
use widget_bars::col;
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::{Fixed, Text, TextValue, Value};

struct StatDefs;

impl DefinitionSource for StatDefs {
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
            name_key: format!("ZZ_AIR_REGION_{id}"),
            sea: Ok(false),
            naval_terrain: None,
        }))
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"air-statistics-defs/v1");
    }
}

struct StatNames;

impl NameSource for StatNames {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        Ok(match key {
            "ZZ_AIR_REGION_7" => Some("High Ridge".to_owned()),
            "ZZ_AIR_REGION_8" => Some("Low Basin".to_owned()),
            other => other
                .strip_prefix("ZZ_AIR_REGION_")
                .map(|id| format!("Sky Reach {id}")),
        })
    }

    fn format(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        let template = match key {
            "AIRVIEW_DETAILS_CHANNEL_1" => "Our sites hit: $VAL$",
            "AIRVIEW_DETAILS_CHANNEL_13" => "Enemy sites hit: $VAL$",
            "AIRVIEW_DETAILS_CHANNEL_4" => "Our scouts lost: $VAL$",
            "AIRVIEW_DETAILS_CHANNEL_16" => "Enemy scouts lost: $VAL$",
            "AIRVIEW_DETAILS_CHANNEL_8" => "Our raids turned back: $VAL$",
            "AIRVIEW_DETAILS_CHANNEL_20" => "Enemy raids turned back: $VAL$",
            _ => return self.lookup(key),
        };
        let mut out = template.to_owned();
        for &(name, arg) in args {
            let text = match arg {
                Arg::Text(t) => t.to_owned(),
                Arg::Int(v) => v.to_string(),
                Arg::Fixed5(v) => v.to_string(),
            };
            out = out.replace(&format!("${name}$"), &text);
        }
        Ok(Some(out))
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"air-statistics-names/v1");
    }
}

fn facts() -> Facts {
    Facts {
        names: Arc::new(Names::with_source(Arc::new(StatNames))),
        definitions: Arc::new(Definitions::with_source(Arc::new(StatDefs))),
        ..Facts::default()
    }
}

fn stat_row(country: u32, region: u32, pairs: &[(usize, i64, i64)]) -> AirStatisticsRow {
    let mut channels = [0_i64; 24];
    for &(pair, ours, enemy) in pairs {
        channels[pair] = ours;
        channels[pair + PAIRS] = enemy;
    }
    AirStatisticsRow { country, region, year_slot: 2, year_window_wrapped: 0, channels }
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
            snapshot(s, TableId::AirStatistics, &[
                stat_row(40, 7, &[(0, 12_500, 3_000), (3, 400_000, 900_000)]),
                stat_row(40, 8, &[(0, 2_000, 4_000), (3, 1_000_000, 500_000)]),
                stat_row(50, 7, &[(3, 200_000, 100_000)]),
                stat_row(99, 7, &[(3, 50_000, 50_000)]),
            ]);
        }
        1 => {
            snapshot(s, TableId::CountryLinks, &links(true));
            snapshot(s, TableId::AirStatistics, &[
                stat_row(40, 7, &[(0, 15_000, 5_000), (3, 300_000, 600_000)]),
                stat_row(40, 12, &[(3, 100_000, 200_000)]),
                stat_row(41, 12, &[(3, 400_000, 50_000)]),
            ]);
        }
        2 => {
            snapshot(s, TableId::CountryLinks, &links(true));
        }
        3 | 5 => {
            snapshot(s, TableId::CountryLinks, &links(false));
            snapshot(s, TableId::AirStatistics, &[stat_row(40, 7, &[(0, 9_500, 1_500), (3, 250_000, 750_000)])]);
        }
        _ => {}
    });
    Campaign { facts: facts(), recording: rec, stretches: vec![(0, 0, 3), (0, 5, 5)], span: Span::new(0, 5).unwrap(), witnessed: BTreeMap::new() }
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
fn statistics_dataset_scales_divisors_names_channels_refuses_shared_and_survives_gaps() {
    let campaign = campaign();
    let reg = Registration::Chain(&statistics::DATASET);
    let instance = STATISTICS.instance(STATISTICS.defaults());
    let by_hour = states(&campaign, reg, &instance);

    let h0 = &by_hour[&0];
    assert_eq!(h0.missing, None);
    let col = |name: &str| h0.table.column(name).unwrap();
    assert_eq!(h0.table.columns()[col(CHANNEL_COLS[0])].label.as_ref(), "Our sites hit");
    assert_eq!(h0.table.columns()[col(CHANNEL_COLS[12])].label.as_ref(), "Enemy sites hit");
    assert_eq!(h0.table.columns()[col(CHANNEL_COLS[3])].label.as_ref(), "Our scouts lost");
    assert_eq!(h0.table.columns()[col(CHANNEL_COLS[15])].label.as_ref(), "Enemy scouts lost");
    assert_eq!(h0.table.columns()[col(CHANNEL_COLS[10])].label.as_ref(), "Our raids turned back");
    assert_eq!(h0.table.columns()[col(CHANNEL_COLS[22])].label.as_ref(), "Enemy raids turned back");

    let r7 = h0.table.position(&RowKey::from("4>7")).expect("4>7");
    assert_eq!(h0.table.cell(r7, col(COL_NAME)), &known("High Ridge"));
    assert_eq!(h0.table.cell(r7, col(CHANNEL_COLS[0])), &Cell::Value(Value::known(Fixed::from_i64(12_500, 3).unwrap())));
    assert_eq!(h0.table.cell(r7, col(CHANNEL_COLS[12])), &Cell::Value(Value::known(Fixed::from_i64(3_000, 3).unwrap())));
    assert_eq!(h0.table.cell(r7, col(CHANNEL_COLS[3])), &Cell::Value(Value::known(Fixed::from_i64(400_000, 5).unwrap())));
    assert_eq!(h0.table.cell(r7, col(CHANNEL_COLS[15])), &Cell::Value(Value::known(Fixed::from_i64(900_000, 5).unwrap())));
    assert_eq!(h0.table.len(), 3, "unlinked id 99 is counted unplaced, not placed");
    assert_eq!(h0.population.unplaced, 1);

    let h1 = &by_hour[&1];
    let r12 = h1.table.position(&RowKey::from("4>12")).expect("4>12");
    assert!(matches!(h1.table.cell(r12, col(CHANNEL_COLS[3])), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains(SHARED_SLOT)));
    assert!(by_hour[&2].missing.as_deref().is_some_and(|why| why.contains("Air statistics are not known")));
    assert!(by_hour[&4].missing.is_some());
    assert_eq!(by_hour[&5].missing, None);

    check_dataset(&campaign, reg, &instance, &[2, 4]).unwrap();
}

#[test]
fn statistics_view_draws_butterfly_bars_with_localised_headers_ratios_and_refusals() {
    assert!(DEFAULT.hosted().is_ok());
    let campaign = campaign();
    let by_hour = states(&campaign, Registration::Chain(&statistics::DATASET), &STATISTICS.instance(STATISTICS.defaults()));
    let channel_reg = Registration::Chain(&statistic_channels::DATASET);
    let channel_inst = CHANNELS.instance(CHANNELS.defaults());
    let channel_hours = states(&campaign, channel_reg, &channel_inst);
    check_dataset(&campaign, channel_reg, &channel_inst, &[1]).unwrap();
    let channels = Arc::new(channel_hours[&0].clone());
    let listed: Vec<(String, String)> = views::choices::listed(&statistic_channels::CHANNEL_CHOICES, &channels).into_iter().map(|l| (l.key, l.label)).collect();
    assert_eq!(listed.len(), PAIRS, "every recorded statistic is offered");
    assert!(listed.contains(&("3".to_owned(), "Our scouts lost / Enemy scouts lost".to_owned())), "a choice is named from the recording's localisation, ours / enemy: {listed:?}");
    let raw = format!("{} / {}", localisation_key(1, false).unwrap(), localisation_key(1, true).unwrap());
    assert!(listed.contains(&("1".to_owned(), raw)), "a statistic the localisation does not name shows its key");
    assert!(channel_hours[&2].missing.as_deref().is_some_and(|why| why.contains("Air statistics are not known")));
    let with_channels = |mut sides: Vec<Side>| {
        while sides.len() < 4 {
            sides.push(Side::Read(Arc::new(State::new(Table::new(vec![Column::new("name", "Region")])))));
        }
        sides.push(Side::Read(Arc::clone(&channels)));
        sides
    };
    let sides = with_channels(vec![Side::Read(countries(&[(4, "KQA", "Zedland", Paint::Series(3)), (5, "KQB", "Bexmark", Paint::Series(1))]))]);
    let beside = Beside::new(DEFAULT.beside(), &sides);

    let opts = DEFAULT.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();
    let model = statistics_view::project(&opts, &by_hour[&0], &Population::default(), &beside, 0).unwrap();
    assert_eq!(model.spec.0.left_header.as_deref(), Some("Our scouts lost"), "unset, the statistic is the old default, fighters lost (pair 3)");
    assert_eq!(model.spec.0.right_header.as_deref(), Some("Enemy scouts lost"));
    let unknown = DEFAULT.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))), ("channel".to_owned(), OptionValue::Row(Some(Arc::from("12"))))]).unwrap();
    assert!(statistics_view::project(&unknown, &by_hour[&0], &Population::default(), &beside, 0).unwrap_err().contains("not in this recording"), "a statistic the recording does not hold is named, never guessed");
    assert_eq!(model.spec.0.readout_header.as_deref(), Some("Ratio"));
    let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["8", "7"], "region 8 total 15.00 > region 7 total 13.00");
    let readout_col = model.rows.column(col::READOUT).unwrap();
    assert_eq!(model.rows.cell(0, readout_col), &known("0.50"));
    assert_eq!(model.rows.cell(1, readout_col), &known("2.25"));

    let buildings = DEFAULT
        .options([
            ("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))),
            ("channel".to_owned(), OptionValue::Row(Some(Arc::from("0")))),
            ("ratio".to_owned(), OptionValue::Toggle(false)),
        ])
        .unwrap();
    let b_model = statistics_view::project(&buildings, &by_hour[&0], &Population::default(), &beside, 0).unwrap();
    assert_eq!(b_model.spec.0.left_header.as_deref(), Some("Our sites hit"));
    assert_eq!(b_model.spec.0.right_header.as_deref(), Some("Enemy sites hit"));
    assert_eq!(b_model.spec.0.readout_header, None);
    let b_keys: Vec<&str> = b_model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(b_keys, ["7", "8"], "for buildings bombed, region 7 (15.5) leads region 8 (6.0)");

    let chosen = DEFAULT
        .options([
            ("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))),
            ("regions".to_owned(), OptionValue::Rows(vec![Arc::from("99"), Arc::from("7")])),
            ("top".to_owned(), OptionValue::Count(Some(1))),
        ])
        .unwrap();
    let c_model = statistics_view::project(&chosen, &by_hour[&0], &Population::default(), &beside, 0).unwrap();
    let c_keys: Vec<&str> = c_model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(c_keys, ["7", "99"], "the chosen regions replace the most active ones, whatever the count, and one without a reading is still drawn");
    let name = c_model.rows.column(col::NAME).unwrap();
    assert!(matches!(c_model.rows.cell(1, name), Cell::Text(text) if text.text().map(|t| t.as_str()) == Some("Region 99")));

    let no_country = DEFAULT.options([]).unwrap();
    assert_eq!(statistics_view::project(&no_country, &by_hour[&0], &Population::default(), &beside, 0).unwrap_err(), statistics_view::CHOOSE_PROMPT);
    assert!(statistics_view::project(&opts, &by_hour[&2], &Population::default(), &beside, 2).unwrap_err().contains("Air statistics are not known"));

    let theatre_rec = recording(3, |s, h| {
        if h == 2 {
            return;
        }
        snapshot(s, TableId::AirTheatres, &[AirTheatreRow { id: 1, owner: 40, ordinal: 0, name: b"North Air".to_vec() }, AirTheatreRow { id: 2, owner: 40, ordinal: 1, name: Vec::new() }]);
        snapshot(s, TableId::AirTheatreGroups, &[AirTheatreGroupRow { id: 10, theatre: 1, ..Default::default() }, AirTheatreGroupRow { id: 20, theatre: 2, ..Default::default() }]);
        snapshot(s, TableId::AirTheatreMembers, &[AirTheatreMemberRow { group: 10, wing: 100, ordinal: 0 }, AirTheatreMemberRow { group: 20, wing: 200, ordinal: 0 }]);
        snapshot(s, TableId::AirWings, &[AirWingRow { id: 100, mission_region: Some(if h == 0 { 8 } else { 7 }), ..Default::default() }, AirWingRow { id: 200, mission_region: Some(7), ..Default::default() }]);
    });
    let theatre_camp = Campaign { facts: facts(), recording: theatre_rec, stretches: vec![(0, 0, 2)], span: Span::new(0, 2).unwrap(), witnessed: BTreeMap::new() };
    let named = states(&theatre_camp, Registration::Chain(&theatres::THEATRES_DATASET), &THEATRES.instance(THEATRES.defaults()));
    let placed = states(&theatre_camp, Registration::Chain(&theatres::REGIONS_DATASET), &THEATRE_REGIONS.instance(THEATRE_REGIONS.defaults()));
    check_dataset(&theatre_camp, Registration::Chain(&theatres::THEATRES_DATASET), &THEATRES.instance(THEATRES.defaults()), &[1]).unwrap();
    check_dataset(&theatre_camp, Registration::Chain(&theatres::REGIONS_DATASET), &THEATRE_REGIONS.instance(THEATRE_REGIONS.defaults()), &[1]).unwrap();
    let theatre_name = |key: &str| named[&0].table.position(&RowKey::from(key)).map(|row| named[&0].table.cell(row, 0).clone());
    assert_eq!(theatre_name("1"), Some(known("North Air")));
    assert!(matches!(theatre_name("2"), Some(Cell::Text(TextValue::NotRecorded(_)))), "a theatre without a name is not named, never given one");
    let pairs = |hour: i32| placed[&hour].table.rows().iter().map(|r| r.key.as_str().to_owned()).collect::<Vec<String>>();
    assert_eq!(pairs(0), ["1/8", "2/7"], "a theatre holds the regions its wings fly their missions in");
    assert_eq!(pairs(1), ["1/7", "2/7"], "and follows a wing that moves");
    assert!(placed[&2].missing.as_deref().is_some_and(|why| why.contains("not known")));
    let in_theatre = |hour: i32, theatre: &str| {
        let sides = with_channels(vec![Side::Read(countries(&[(4, "KQA", "Zedland", Paint::Series(3)), (5, "KQB", "Bexmark", Paint::Series(1))])), Side::Read(Arc::new(State::new(Table::new(vec![Column::new("name", "Region")])))), Side::Read(Arc::new(named[&0].clone())), Side::Read(Arc::new(placed[&hour].clone()))]);
        let opts = DEFAULT.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))), ("theatres".to_owned(), OptionValue::Rows(vec![Arc::from(theatre)]))]).unwrap();
        statistics_view::project(&opts, &by_hour[&0], &Population::default(), &Beside::new(DEFAULT.beside(), &sides), 0).map(|model| model.rows.rows().iter().map(|r| r.key.as_str().to_owned()).collect::<Vec<String>>())
    };
    assert_eq!(in_theatre(0, "1").unwrap(), ["8"], "only the regions of the chosen theatres are drawn");
    assert_eq!(in_theatre(1, "1").unwrap(), ["7"]);
    assert!(in_theatre(2, "1").unwrap_err().contains("not known"), "a theatre filter the recording cannot answer refuses the view, naming why");
    assert_eq!(statistics_view::project(&opts, &by_hour[&0], &Population::default(), &beside, 0).unwrap().rows.len(), 2, "with no theatre chosen every region is drawn");
}

fn pin_campaign(countries: u32, regions: u32, hours: u32) -> Campaign {
    let rec = recording(hours, |s, h| {
        let links: Vec<CountryLinkRow> = (0..countries).map(|i| CountryLinkRow { id: 1000 + i, canonical_slot: i }).collect();
        let day = i64::from(h / 24);
        let mut rows = Vec::new();
        for country in 0..countries {
            for r in 0..regions {
                if (country + r) % 2 != 0 {
                    continue;
                }
                let drift = if country == h % countries { day * 10_000 } else { 0 };
                rows.push(stat_row(
                    1000 + country,
                    20 + r,
                    &[(0, 4_000 + i64::from(country) * 500, 2_000 + i64::from(r) * 300), (3, 150_000 + drift, 90_000 + i64::from(r) * 20_000)],
                ));
            }
        }
        snapshot(s, TableId::CountryLinks, &links);
        snapshot(s, TableId::AirStatistics, &rows);
    });
    Campaign { facts: facts(), recording: rec, stretches: vec![(0, 0, hours as i32 - 1)], span: Span::new(0, hours as i32 - 1).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn air_statistic_channels_stored_bytes_and_version_pin() {
    assert_pin(&campaign(), Registration::Chain(&statistic_channels::DATASET), &CHANNELS.instance(CHANNELS.defaults()), &[1], 1, "5051 bytes 5416ea69161e1a13c013184440e377f7d479ab78870cdd3a4aa4762b7ec177e0");
}

#[test]
fn air_statistics_stored_bytes_and_version_pin() {
    let campaign = pin_campaign(8, 6, 72);
    let registration = Registration::Chain(&statistics::DATASET);
    let instance = STATISTICS.instance(STATISTICS.defaults());
    check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    assert_pin(&campaign, registration, &instance, &[24, 48], 1, "11546 bytes fb73cefa597fb478d9db50a712d27b407fa5d5091fd8e2a7d657e41ff15c844e");
}
