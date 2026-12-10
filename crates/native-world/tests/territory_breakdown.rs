use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Idea, LeaderTrait, Operation, StrategicRegion, TokenOf};
use dataset::parts::{NAME, VALUE};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{COMPOSITION, Facts, Identities, Identity, Names, Registration, State};
use native_world::territory_breakdown;
use replay_data::rows::{Recorded, TableId, TagNameRow, TerritoryRegionTotalRow, TerritoryTotalRow};
use timeline::Span;
use views::{Beside, Side, Options, Population, Program};
use widget_models::breakdown::{child_key, col};
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Bound, Fixed, Text, TextValue, Value};

const KAA: u32 = 100;
const KBB: u32 = 101;
const KCC: u32 = 102;
const NO_COUNTRY: u32 = TerritoryRegionTotalRow::NO_COUNTRY;
const NO_REGION: u32 = TerritoryRegionTotalRow::NO_REGION;

struct RegionDefs;

impl DefinitionSource for RegionDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> {
        Ok(None)
    }

    fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn decision(&self, _: &str) -> Result<Option<Decision>, String> {
        Ok(None)
    }

    fn focus(&self, _: &str) -> Result<Option<Focus>, String> {
        Ok(None)
    }

    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> {
        Ok(None)
    }

    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> {
        Ok(None)
    }

    fn operation(&self, _: &str) -> Result<Option<Operation>, String> {
        Ok(None)
    }

    fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
        match id {
            10 => Ok(Some(StrategicRegion { name_key: "zq_region_north".to_owned(), sea: Ok(false), naval_terrain: None })),
            11 => Ok(Some(StrategicRegion { name_key: "zq_region_south".to_owned(), sea: Ok(false), naval_terrain: None })),
            12 => Ok(Some(StrategicRegion { name_key: "zq_region_unlocalised".to_owned(), sea: Ok(false), naval_terrain: None })),
            _ => Ok(None),
        }
    }

    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(b"native-world-territory-breakdown-regions-v1");
    }
}

fn names() -> Names {
    let mut names = Names::default();
    names.insert("zq_region_north", "Zeqq Northern Reach");
    names.insert("zq_region_south", "Zeqq Southern Reach");
    names
}

fn identities() -> Identities {
    let mut ids = Identities::default();
    ids.known(0, 100);
    for (tag, name, index) in [("KAA", "Kandor", 0), ("KBB", "Brelen", 1), ("KCC", "Covet", 2), ("KDD", "Drelor", 3)] {
        ids.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) });
    }
    ids
}

fn reg(holder: u32, region: u32, num: Option<i64>, den: Option<i64>) -> TerritoryRegionTotalRow {
    TerritoryRegionTotalRow {
        holder,
        region,
        controlled_states: num.map_or(Recorded::NotRecorded, Recorded::Value),
        controlled_states_denominator: den.map_or(Recorded::NotRecorded, Recorded::Value),
        ..Default::default()
    }
}

fn tot(slot: u32, states: Option<i64>) -> TerritoryTotalRow {
    TerritoryTotalRow { slot, controlled_states: states.map_or(Recorded::NotRecorded, Recorded::Value), ..Default::default() }
}

fn campaign() -> Campaign {
    let recording = recording(1, |s, ordinal| {
        let h = ordinal as i32;
        let holders = if h == 3 {
            vec![holder("KAA", 0, 0, KAA), holder("KCC", 2, 2, KCC)]
        } else if h >= 7 {
            vec![holder("KDD", 3, 0, KAA), holder("KBB", 1, 1, KBB), holder("KCC", 2, 2, KCC)]
        } else {
            vec![holder("KAA", 0, 0, KAA), holder("KBB", 1, 1, KBB), holder("KCC", 2, 2, KCC)]
        };
        snapshot(s, TableId::TagHolders, &holders);
        snapshot(
            s,
            TableId::TagNames,
            &[
                TagNameRow { number: 0, tag: b"KAA".to_vec() },
                TagNameRow { number: 1, tag: b"KBB".to_vec() },
                TagNameRow { number: 2, tag: b"KCC".to_vec() },
                TagNameRow { number: 3, tag: b"KDD".to_vec() },
            ],
        );

        match h {
            0 => {
                snapshot(
                    s,
                    TableId::TerritoryRegionTotals,
                    &[
                        reg(0, 10, Some(5), Some(2)),
                        reg(0, 11, Some(1), Some(2)),
                        reg(0, 12, Some(0), Some(1)),
                        reg(0, NO_REGION, Some(1), Some(1)),
                        reg(1, 10, Some(1), Some(3)),
                        reg(1, 12, Some(2), Some(3)),
                        reg(2, 99, Some(2), Some(1)),
                        reg(NO_COUNTRY, 11, Some(3), Some(2)),
                    ],
                );
                snapshot(s, TableId::TerritoryTotals, &[tot(TerritoryTotalRow::WORLD, Some(9)), tot(0, Some(4)), tot(1, Some(1)), tot(2, Some(2))]);
            }
            1 => {
                snapshot(
                    s,
                    TableId::TerritoryRegionTotals,
                    &[reg(0, 10, Some(3), Some(1)), reg(0, 11, None, Some(1)), reg(1, 10, Some(2), Some(1)), reg(1, 11, None, Some(1))],
                );
                snapshot(s, TableId::TerritoryTotals, &[tot(TerritoryTotalRow::WORLD, Some(8)), tot(0, Some(5)), tot(1, None)]);
            }
            2 => {
                snapshot(s, TableId::TerritoryRegionTotals, &[reg(0, 10, Some(3), Some(1)), reg(0, 11, None, Some(1))]);
            }
            3 => {
                snapshot(s, TableId::TerritoryRegionTotals, &[reg(0, 10, Some(2), Some(1)), reg(1, 11, Some(4), Some(1))]);
                snapshot(s, TableId::TerritoryTotals, &[tot(TerritoryTotalRow::WORLD, Some(6)), tot(0, Some(2)), tot(1, Some(4))]);
            }
            4 => {}
            _ => {
                snapshot(s, TableId::TerritoryRegionTotals, &[reg(0, 10, Some(6), Some(1)), reg(NO_COUNTRY, 11, Some(1), Some(1))]);
                snapshot(s, TableId::TerritoryTotals, &[tot(TerritoryTotalRow::WORLD, Some(7)), tot(0, Some(6))]);
            }
        }
    });
    Campaign {
        recording,
        stretches: vec![(0, 0, 4), (0, 6, 8)],
        span: Span::new(0, 8).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(RegionDefs))), ..Facts::default() },
        witnessed: BTreeMap::new(),
    }
}

fn cell<'a>(state: &'a State, key: &str, column: &str) -> &'a Cell {
    let at = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("row {key} missing; have {:?}", state.table.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
    state.table.cell(at, state.table.column(column).unwrap())
}

fn value<'a>(state: &'a State, key: &str) -> &'a Value {
    cell(state, key, VALUE).value().unwrap_or_else(|| panic!("{key} holds no value"))
}

fn name(state: &State, key: &str) -> TextValue {
    match cell(state, key, NAME.key) {
        Cell::Text(text) => text.clone(),
        other => panic!("{key} name is {other:?}"),
    }
}

#[test]
fn territory_regions_splits_world_by_country_and_strategic_region_reconciles_unread_and_refuses_incomplete() {
    let campaign = campaign();
    let reg_ds = Registration::Chain(&territory_breakdown::DATASET);
    let inst = territory_breakdown::TERRITORY_REGIONS.instance(territory_breakdown::TERRITORY_REGIONS.defaults());
    let by_hour = dataset_fixtures::states(&campaign, reg_ds, &inst);

    let h0 = &by_hour[&0];
    assert_eq!(h0.missing, None);
    assert_eq!(value(h0, "world"), &Value::known(Fixed::from_i64(85, 1).unwrap()), "4 + 1 + 2 + 1.5 = 8.5 exact states");
    assert_eq!(value(h0, "world/KAA#0"), &Value::known(Fixed::integer(4)), "5/2 + 1/2 + 1 = 4 exact states");
    assert_eq!(value(h0, "world/KAA#0/10"), &Value::known(Fixed::from_i64(25, 1).unwrap()));
    assert_eq!(value(h0, "world/KAA#0/11"), &Value::known(Fixed::from_i64(5, 1).unwrap()));
    assert_eq!(value(h0, "world/KAA#0/~region"), &Value::known(Fixed::integer(1)));
    assert!(h0.table.position(&RowKey::from("world/KAA#0/12")).is_none(), "zero-state region row is omitted");
    assert_eq!(name(h0, "world/KAA#0/10"), TextValue::Known(Text::new("Zeqq Northern Reach").unwrap()));
    assert_eq!(value(h0, "world/KBB#1"), &Value::known(Fixed::integer(1)), "1/3 + 2/3 = 1 exact state");
    assert!(matches!(value(h0, "world/KBB#1/10"), Value::Partial { value, bound: Bound::Partial, .. } if *value == Fixed::from_i64(333_333, 6).unwrap()), "1/3 state is rounded to 6 decimals as partial");
    assert_eq!(name(h0, "world/KBB#1/12"), TextValue::Known(Text::new("zq_region_unlocalised").unwrap()), "unlocalised region shows its raw key, as the game shows it");
    assert!(matches!(name(h0, "world/KCC#2/99"), TextValue::Partial { text, reason, .. } if text.as_str() == "Region 99" && reason.as_str().contains("not in the recording's game content")), "unknown region is partial with its reason");
    assert_eq!(value(h0, "world/~unheld"), &Value::known(Fixed::from_i64(15, 1).unwrap()));
    assert_eq!(value(h0, "world/~unheld/11"), &Value::known(Fixed::from_i64(15, 1).unwrap()));

    let h1 = &by_hour[&1];
    assert_eq!(value(h1, "world"), &Value::known(Fixed::integer(8)), "whole falls back to TerritoryTotals world when some region is unread");
    assert_eq!(value(h1, "world/KAA#0"), &Value::known(Fixed::integer(5)), "KAA reconciles from TerritoryTotals");
    assert_eq!(value(h1, "world/KAA#0/~unread"), &Value::known(Fixed::integer(2)), "reconciled remainder 5 - 3 = 2");
    assert!(matches!(cell(h1, "world/KAA#0/~unread", COMPOSITION.key), Cell::Text(_)));
    assert!(matches!(value(h1, "world/KBB#1"), Value::Partial { value, bound: Bound::AtLeast, .. } if *value == Fixed::integer(2)), "unreconciled country total is a lower bound");
    assert!(matches!(value(h1, "world/KBB#1/11"), Value::NotRecorded(_)), "unread region row stays not recorded when country total is missing");

    let h2 = &by_hour[&2];
    assert!(matches!(value(h2, "world"), Value::Partial { value, bound: Bound::AtLeast, .. } if *value == Fixed::integer(3)), "without TerritoryTotals, world with unread region is a lower bound");
    assert!(matches!(value(h2, "world/KAA#0/11"), Value::NotRecorded(_)));

    let h3 = &by_hour[&3];
    assert_eq!(value(h3, "world/#1"), &Value::known(Fixed::integer(4)), "unnamed slot keeps its territory");
    assert!(matches!(name(h3, "world/#1"), TextValue::NotRecorded(why) if why.as_str() == territory_breakdown::NO_TAG));
    assert_eq!(value(h3, "world/#1/11"), &Value::known(Fixed::integer(4)));

    assert!(by_hour[&4].missing.as_deref().is_some_and(|w| w.contains("Territory by strategic region is")), "incomplete TerritoryRegionTotals refuses hour by name: {:?}", by_hour[&4].missing);
    assert!(by_hour[&5].missing.is_some(), "gap hour is refused");
    assert_eq!(value(&by_hour[&7], "world/KDD#0/10"), &Value::known(Fixed::integer(6)), "tag change re-keys slot 0 and its region children");

    let mut bare = self::campaign();
    bare.facts.definitions = Arc::new(Definitions::default());
    let bare_h0 = &dataset_fixtures::states(&bare, reg_ds, &inst)[&0];
    assert!(matches!(name(bare_h0, "world/KAA#0/10"), TextValue::Partial { text, reason, .. } if text.as_str() == "Region 10" && reason.as_str().contains("game content")));
}

fn parts_state(rows: &[(Option<&str>, Option<&str>, &str, i64)]) -> State {
    let columns = dataset::parts::columns(dataset::ColumnSpec::new(dataset::parts::VALUE, dataset::CellKind::Value, "test")).iter().map(|c| widget_data::model::Column::new(c.key, c.label)).collect();
    let mut table = widget_data::model::Table::new(columns);
    for &(parent, part, name, value) in rows {
        let row = dataset::parts::Row { owner: "world", parent, part, name: TextValue::Known(widget_data::Text::new(name).unwrap()), paint: None, art: None, value: Value::known(Fixed::integer(i128::from(value))), composition: None };
        table.push(row.key(), row.cells()).unwrap();
    }
    State { table, missing: None, population: Population::default() }
}

#[test]
fn territory_share_drills_from_a_country_into_its_strategic_regions_except_under_occupied() {
    assert!(!native_world::VIEWS.iter().any(|v| v.kind == "territory-breakdown"), "Territory Breakdown is gone: its saved widgets become Territory's Share view");
    let view = &native_world::territory_share::SHARE;
    let share = parts_state(&[(None, None, "World", 10), (None, Some("KAA#0"), "Kaaland", 6), (None, Some("KBB#1"), "Kbbland", 4)]);
    let regions = parts_state(&[(None, None, "World", 10), (None, Some("KAA#0"), "Kaaland", 6), (Some("KAA#0"), Some("10"), "North Sea", 4), (Some("KAA#0"), Some("11"), "Baltic", 2), (None, Some("KBB#1"), "Kbbland", 4)]);
    let Program::Stamped(views::Stamped::Breakdown(program)) = view.program else { panic!("territory/share is a breakdown") };
    let sides = [Side::Read(Arc::new(regions))];
    let model = program(&Options::defaults(view.options), &share, &Population::default(), &Beside::new(view.beside(), &sides), 0).unwrap();
    assert!(model.rows.position(&RowKey::from(child_key("KAA#0", "10").as_str())).is_some(), "a country holds its regions");
    let title = model.rows.position(&RowKey::from("KAA#0")).and_then(|i| model.rows.cell(i, model.rows.column(col::TITLE).unwrap()).text()).and_then(|t| t.text()).map(|t| t.as_str().to_owned());
    assert_eq!(title.as_deref(), Some("Kaaland Territory"));
    let occupied = Options::of(view.options, [("rule".to_owned(), views::OptionValue::Choice(Arc::from("occupied")))]).unwrap();
    let model = program(&occupied, &share, &Population::default(), &Beside::new(view.beside(), &sides), 0).unwrap();
    assert!(model.rows.position(&RowKey::from(child_key("KAA#0", "10").as_str())).is_none(), "the regions dataset has no Occupied rule, so countries do not drill");
}

fn measure_breakdown_campaign() -> Campaign {
    let recording = recording(1, |s, _ordinal| {
        snapshot(s, TableId::TagHolders, &[holder("KAA", 0, 0, KAA), holder("KBB", 1, 1, KBB)]);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KAA".to_vec() }, TagNameRow { number: 1, tag: b"KBB".to_vec() }]);
        snapshot(
            s,
            TableId::TerritoryRegionTotals,
            &[
                TerritoryRegionTotalRow {
                    holder: 0,
                    region: 10,
                    controlled_states: Recorded::Value(2),
                    controlled_states_denominator: Recorded::Value(1),
                    owned_states: Recorded::Value(3),
                    owned_states_denominator: Recorded::Value(2),
                    controlled_provinces: Recorded::Value(15),
                    owned_provinces: Recorded::Value(20),
                    controlled_victory_points: Recorded::Value(40),
                    owned_victory_points: Recorded::Value(55),
                    controlled_area: Recorded::Value(500),
                    owned_area: Recorded::Value(650),
                },
                TerritoryRegionTotalRow {
                    holder: 0,
                    region: 11,
                    controlled_states: Recorded::Value(1),
                    controlled_states_denominator: Recorded::Value(1),
                    owned_states: Recorded::Value(1),
                    owned_states_denominator: Recorded::Value(2),
                    controlled_provinces: Recorded::Value(5),
                    owned_provinces: Recorded::Value(8),
                    controlled_victory_points: Recorded::Value(10),
                    owned_victory_points: Recorded::Value(15),
                    controlled_area: Recorded::Value(200),
                    owned_area: Recorded::Value(250),
                },
                TerritoryRegionTotalRow {
                    holder: 1,
                    region: 10,
                    controlled_states: Recorded::Value(3),
                    controlled_states_denominator: Recorded::Value(1),
                    owned_states: Recorded::Value(4),
                    owned_states_denominator: Recorded::Value(1),
                    controlled_provinces: Recorded::Value(30),
                    owned_provinces: Recorded::Value(35),
                    controlled_victory_points: Recorded::Value(90),
                    owned_victory_points: Recorded::Value(110),
                    controlled_area: Recorded::Value(1200),
                    owned_area: Recorded::Value(1400),
                },
            ],
        );
        snapshot(
            s,
            TableId::TerritoryTotals,
            &[
                TerritoryTotalRow {
                    slot: TerritoryTotalRow::WORLD,
                    controlled_states: Recorded::Value(6),
                    owned_states: Recorded::Value(6),
                    controlled_provinces: Recorded::Value(50),
                    owned_provinces: Recorded::Value(63),
                    controlled_victory_points: Recorded::Value(140),
                    owned_victory_points: Recorded::Value(180),
                    controlled_area: Recorded::Value(1900),
                    owned_area: Recorded::Value(2300),
                    ..Default::default()
                },
                TerritoryTotalRow {
                    slot: 0,
                    controlled_states: Recorded::Value(3),
                    owned_states: Recorded::Value(2),
                    controlled_provinces: Recorded::Value(20),
                    owned_provinces: Recorded::Value(28),
                    controlled_victory_points: Recorded::Value(50),
                    owned_victory_points: Recorded::Value(70),
                    controlled_area: Recorded::Value(700),
                    owned_area: Recorded::Value(900),
                    ..Default::default()
                },
                TerritoryTotalRow {
                    slot: 1,
                    controlled_states: Recorded::Value(3),
                    owned_states: Recorded::Value(4),
                    controlled_provinces: Recorded::Value(30),
                    owned_provinces: Recorded::Value(35),
                    controlled_victory_points: Recorded::Value(90),
                    owned_victory_points: Recorded::Value(110),
                    controlled_area: Recorded::Value(1200),
                    owned_area: Recorded::Value(1400),
                    ..Default::default()
                },
            ],
        );
    });
    Campaign {
        recording,
        stretches: vec![(0, 0, 5)],
        span: Span::new(0, 5).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(RegionDefs))), ..Facts::default() },
        witnessed: BTreeMap::new(),
    }
}


#[test]
fn territory_regions_read_every_measure_and_the_owned_rule() {
    let camp = measure_breakdown_campaign();
    let reg_ds = Registration::Chain(&territory_breakdown::DATASET);
    for (measure, rule, whole, kaa) in [("provinces", "owned", 63i64, 28i64), ("victoryPoints", "controlled", 140, 50), ("area", "owned", 2300, 900), ("states", "owned", 6, 2)] {
        let params = territory_breakdown::TERRITORY_REGIONS.params([("measure", measure), ("rule", rule)]).unwrap();
        let states = dataset_fixtures::states(&camp, reg_ds, &territory_breakdown::TERRITORY_REGIONS.instance(params));
        assert_eq!(value(&states[&0], "world"), &Value::known(Fixed::integer(i128::from(whole))), "{measure}/{rule}");
        assert_eq!(value(&states[&0], "world/KAA#0"), &Value::known(Fixed::integer(i128::from(kaa))), "{measure}/{rule}");
    }
}
