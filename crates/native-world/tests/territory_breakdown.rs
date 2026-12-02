use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Idea, LeaderTrait, Operation, StrategicRegion, TokenOf};
use dataset::parts::{NAME, VALUE};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{COMPOSITION, Facts, Identities, Identity, Names, Registration, State};
use native_world::territory_breakdown;
use replay_data::rows::{Recorded, TableId, TagNameRow, TerritoryRegionTotalRow, TerritoryTotalRow};
use timeline::Span;
use views::{Beside, Options, Population, Program};
use widget_breakdown::{Form, child_key, col};
use widget_core::model::{Cell, Paint, RowKey};
use widget_core::{Bound, Fixed, Text, TextValue, Value};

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
    let by_hour = bake::testing::states(&campaign, reg_ds, &inst);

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
    assert!(matches!(name(h0, "world/KBB#1/12"), TextValue::Partial { text, .. } if text.as_str() == "Region 12"), "unlocalised region is partial with its reason");
    assert!(matches!(name(h0, "world/KCC#2/99"), TextValue::Partial { text, reason, .. } if text.as_str() == "Region 99" && reason.as_str().contains("absent")), "unknown region is partial with its reason");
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

    assert!(by_hour[&4].missing.as_deref().is_some_and(|w| w.contains("Territory by strategic region is not known")), "incomplete TerritoryRegionTotals refuses hour by name: {:?}", by_hour[&4].missing);
    assert!(by_hour[&5].missing.is_some(), "gap hour is refused");
    assert_eq!(value(&by_hour[&7], "world/KDD#0/10"), &Value::known(Fixed::integer(6)), "tag change re-keys slot 0 and its region children");

    let mut bare = self::campaign();
    bare.facts.definitions = Arc::new(Definitions::default());
    let bare_h0 = &bake::testing::states(&bare, reg_ds, &inst)[&0];
    assert!(matches!(name(bare_h0, "world/KAA#0/10"), TextValue::Partial { text, reason, .. } if text.as_str() == "Region 10" && reason.as_str().contains("definitions")));
}

#[test]
fn territory_breakdown_view_projects_world_countries_and_regions_through_shared_mapping() {
    let view = &territory_breakdown::DEFAULT;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("territory-breakdown", "default", "Territory breakdown", "Diplomacy", "Ring"));
    assert!(native_world::VIEWS.iter().any(|v| v.id() == view.id()), "territory-breakdown/default is registered");
    assert_eq!(view.hosted(), Ok(()));

    let campaign = campaign();
    let reg_ds = Registration::Chain(&territory_breakdown::DATASET);
    let inst = territory_breakdown::TERRITORY_REGIONS.instance(territory_breakdown::TERRITORY_REGIONS.defaults());
    let by_hour = bake::testing::states(&campaign, reg_ds, &inst);

    let Program::Breakdown(program) = view.program else { panic!("territory-breakdown is a breakdown") };
    let model = program(&Options::defaults(view.options), &by_hour[&0], &Population::default(), &Beside::NONE, 0).unwrap();
    assert_eq!(model.spec.0.form, Form::Ring);
    assert_eq!(model.spec.0.label.as_ref(), "Controlled");
    assert_eq!(model.spec.0.unit.as_deref(), Some("states"));
    assert_eq!(model.spec.0.whole, Value::known(Fixed::from_i64(85, 1).unwrap()));
    let val_col = model.rows.column(col::VALUE).unwrap();
    let at = |key: &str| {
        let row = model.rows.position(&RowKey::from(key)).unwrap_or_else(|| panic!("row {key:?} missing"));
        model.rows.cell(row, val_col).value().unwrap().clone()
    };
    assert_eq!(at("KAA#0"), Value::known(Fixed::integer(4)));
    assert_eq!(at(&child_key("KAA#0", "10")), Value::known(Fixed::from_i64(25, 1).unwrap()));
    assert_eq!(at(&child_key("KAA#0", "~region")), Value::known(Fixed::integer(1)));
    assert_eq!(at("~unheld"), Value::known(Fixed::from_i64(15, 1).unwrap()));
    assert_eq!(at(&child_key("~unheld", "11")), Value::known(Fixed::from_i64(15, 1).unwrap()));
}

#[test]
fn territory_regions_stored_bytes_and_version_pin() {
    let campaign = campaign();
    let reg_ds = Registration::Chain(&territory_breakdown::DATASET);
    let inst = territory_breakdown::TERRITORY_REGIONS.instance(territory_breakdown::TERRITORY_REGIONS.defaults());
    bake::testing::check_dataset(&campaign, reg_ds, &inst, &[2, 6]).unwrap();
    bake::testing::assert_pin(&campaign, reg_ds, &inst, &[2, 6], 1, "4982 bytes 5dd6eb7172a37ca583d2f3df381956c88c7660f847d2633da1abc3df076033ca");
}
