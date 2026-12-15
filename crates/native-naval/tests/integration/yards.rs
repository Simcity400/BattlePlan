use std::collections::BTreeMap;
use std::sync::Arc;

use dataset_fixtures::{hands_over, keyed_states, states};
use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, StrategicRegion, TokenOf};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Names, Registration, State};
use native_naval::{refit_history, refits, refits_view, repairs, repairs_view, ships};
use replay_data::rows::{
    CampaignRow, CountryAppearanceRow, CountryLinkRow, LexicalTokenRow, NavalBaseRow, NavalRefitProgressRow, NavalRefitShipRow, NavalRepairBaseRow, NavalRepairCountryRow, NavalRepairQueueRow, NavalRepairTaskForceRow, OutputPurpose, ProductionLineOutputRow, ProductionLineRow,
    ProvinceNameRow, ProvinceRow, Recorded, ShipCounterInputs, ShipModelRow, ShipRow, StateRow, TableId, TagNameRow, TaskForceCounterInputRow, VariantDefinitionRow,
};
use timeline::Span;
use views::{OptionValue, Program, View};
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Bound, Fixed, Text, TextValue, Value};
use widget_data::format::{FormatOptions, format_text, format_value};
use widget_models::table::{TableCell, TableModel, TipFigure};

const KRR: u32 = 100;
const MNN: u32 = 101;
const UNLINKED: u32 = 999;
const SLOOP: u64 = 1001;
const LANCER: u64 = 1002;
const GAP: u32 = 7;
const SQUADRON: u64 = 900;
const FRIGATE: i32 = 8;

struct YardDefs;

impl DefinitionSource for YardDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
    fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
    fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
    fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
    fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
        Ok((id == 4).then(|| StrategicRegion { name_key: "ZZ_SEA_HARROW".to_owned(), sea: Ok(true), naval_terrain: None }))
    }
    fn province_strategic_region(&self, province: u32) -> Result<Option<u32>, String> {
        Ok((province == 7007).then_some(4))
    }
    fn equipment_category(&self, token: &str) -> Result<Option<String>, String> {
        Ok((token == "zq_hull").then(|| "interface_category_screen_ships".to_owned()))
    }
    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"naval-yards-test-defs/v2");
    }
}

fn facts() -> Facts {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (index, (tag, name)) in [(0, ("KRR", "Korrland")), (1, ("MNN", "Mennish"))] {
        identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: None });
    }
    let mut names = Names::default();
    names.insert("zq_hull", "Zeqq hull");
    names.insert("ZQ_PORT_A", "Harrowmouth");
    names.insert("KRR_VICTORY_POINTS_7002", "Korr Lowharbour");
    names.insert("VICTORY_POINTS_7002", "Lowharbour");
    names.insert("ZZ_SEA_HARROW", "Harrow Sound");
    names.insert("zq_frigate", "Zeqq frigate");
    names.insert("NAVY_REPAIR_POLICY_1", "Zq mend early");
    names.insert("NAVY_DOCKYARD_REPAIR_POLICY_2", "Zq yard first");
    Facts {
        identities: Arc::new(identities),
        names: Arc::new(names),
        definitions: Arc::new(Definitions::with_source(Arc::new(YardDefs))),
        ..Facts::default()
    }
}

fn ship(id: u64, name: Option<&str>, strength: i64) -> ShipRow {
    ShipRow { id, strength, name: Recorded::Value(name.map(|name| name.as_bytes().to_vec())), ..Default::default() }
}

fn model(ship: u64, variant: u64, maximum: Option<i64>) -> ShipModelRow {
    ShipModelRow { ship, variant, counter: maximum.map(|maximum_strength| ShipCounterInputs { maximum_strength, ..Default::default() }), ..Default::default() }
}

fn line(handle: u64, country: u32, variant: u64, active_factories: i32, cost_raw: i64) -> ProductionLineRow {
    ProductionLineRow { handle, country, variant, active_factories, cost_raw, ..Default::default() }
}

fn campaign() -> Campaign {
    let recorded = recording(10, |s, h| {
        if h == GAP {
            return;
        }
        let hour = i64::from(h);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: MNN, canonical_slot: 1 }]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..Default::default() }, CountryAppearanceRow { country: MNN, ..Default::default() }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 7, literal: b"zq_hull".to_vec() }, LexicalTokenRow { token: FRIGATE as u32, literal: b"zq_frigate".to_vec() }]);
        snapshot(
            s,
            TableId::VariantDefinitions,
            &[
                VariantDefinitionRow { id: SLOOP, equipment_token: 7, creator_link: KRR, display_name: b"Zeqq Sloop".to_vec(), ..Default::default() },
                VariantDefinitionRow { id: LANCER, equipment_token: 7, creator_link: KRR, display_name: b"Zeqq Lancer".to_vec(), ..Default::default() },
            ],
        );
        let harrow = ShipRow { class_id: FRIGATE, task_force: SQUADRON, ..ship(11, Some("Zq Harrow"), 50_000 + hour * 10_000) };
        snapshot(s, TableId::Ships, &[harrow, ship(12, None, 30_000), ship(21, Some("Mq Fen"), 10_000)]);
        snapshot(s, TableId::TaskForceCounterInputs, &[TaskForceCounterInputRow { task_force: SQUADRON, name: Recorded::Value(Some(b"Harrow Squadron".to_vec())), ..Default::default() }]);
        snapshot(s, TableId::NavalRepairTaskForces, &[NavalRepairTaskForceRow { task_force: SQUADRON, repair_mode: 1, ..Default::default() }]);
        snapshot(s, TableId::ShipModels, &[model(11, SLOOP, Some(200_000)), model(12, SLOOP, Some(60_000))]);
        if h != 4 {
            snapshot(s, TableId::ProductionLines, &[line(501, KRR, LANCER, 3, 400_000), line(502, MNN, SLOOP, 2, 0), line(503, UNLINKED, SLOOP, 1, 10)]);
        }
        snapshot(s, TableId::NavalRefitProgress, &[NavalRefitProgressRow { line: 501, progress_raw: 100_000 + hour * 10_000 }, NavalRefitProgressRow { line: 502, progress_raw: 5_000 }, NavalRefitProgressRow { line: 503, progress_raw: 1 }]);
        if h != 5 {
            snapshot(s, TableId::NavalRefitShips, &[NavalRefitShipRow { ship: 11, line: 501 }, NavalRefitShipRow { ship: 12, line: 501 }, NavalRefitShipRow { ship: 21, line: 502 }]);
        }
        if h != 4 {
            snapshot(
                s,
                TableId::NavalBases,
                &[7001, 7002, 7003, 7004, 7005, 7006, 7007, 7008].map(|province| NavalBaseRow {
                    province,
                    country: match province {
                        7001 | 7002 => KRR,
                        7003 | 7006 | 7007 | 7008 => MNN,
                        7004 => UNLINKED,
                        _ => 0,
                    },
                    ..Default::default()
                }),
            );
        }
        snapshot(
            s,
            TableId::NavalRepairBases,
            &[
                NavalRepairBaseRow { province: 7001, priority: 2, allocated_dockyards: 4 },
                NavalRepairBaseRow { province: 7003, priority: 1, allocated_dockyards: 1 },
                NavalRepairBaseRow { province: 7004, priority: 1, allocated_dockyards: 1 },
                NavalRepairBaseRow { province: 7005, priority: 1, allocated_dockyards: 1 },
                NavalRepairBaseRow { province: 7006, priority: 3, allocated_dockyards: 0 },
                NavalRepairBaseRow { province: 7007, priority: 0, allocated_dockyards: 0 },
                NavalRepairBaseRow { province: 7008, priority: 0, allocated_dockyards: 0 },
            ],
        );
        if h != 3 {
            snapshot(
                s,
                TableId::NavalRepairQueue,
                &[NavalRepairQueueRow { province: 7001, ordinal: 0, ship: 11 }, NavalRepairQueueRow { province: 7001, ordinal: 1, ship: 12 }, NavalRepairQueueRow { province: 7002, ordinal: 0, ship: 11 }],
            );
        }
        snapshot(
            s,
            TableId::NavalRepairCountries,
            &[NavalRepairCountryRow { country: KRR, max_allowed_dockyards_to_repair: 9, num_used_dockyards: 4, ..Default::default() }, NavalRepairCountryRow { country: MNN, max_allowed_dockyards_to_repair: 5, num_used_dockyards: 1, ..Default::default() }],
        );
        snapshot(s, TableId::Provinces, &[(7001, 31), (7002, 31), (7003, 32), (7004, 0), (7005, 0), (7006, 32), (7007, 0), (7008, 0)].map(|(id, state)| ProvinceRow { id, state, ..Default::default() }));
        snapshot(s, TableId::ProvinceNames, &[ProvinceNameRow { province: 7001, name: b"ZQ_PORT_A".to_vec() }, ProvinceNameRow { province: 7003, name: b"Fenwick Quay".to_vec() }]);
        snapshot(s, TableId::States, &[StateRow { id: 31, owner: KRR, ..Default::default() }, StateRow { id: 32, owner: MNN, custom_name: b"Upper Fen".to_vec(), ..Default::default() }]);
    });
    Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, 6), (0, 8, 9)], span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() }
}

fn cell<'s>(state: &'s State, key: &str, column: &str) -> &'s Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("row {key} missing"));
    state.table.cell(row, state.table.column(column).unwrap())
}

fn points(hundredths: i128) -> Cell {
    Cell::Value(Value::known(Fixed::new(hundredths, 2).unwrap()))
}

fn whole(n: i128) -> Cell {
    Cell::Value(Value::known(Fixed::integer(n)))
}

fn shown(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(TextValue::Known(text) | TextValue::Partial { text, .. }) => Some(text.as_str()),
        _ => None,
    }
}

fn not_recorded(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Value(Value::NotRecorded(why)) | Cell::Text(TextValue::NotRecorded(why)) => Some(why.as_str()),
        _ => None,
    }
}

fn partial(cell: &Cell) -> bool {
    matches!(cell, Cell::Text(TextValue::Partial { .. }))
}

fn program(view: &View) -> views::PerHour<TableModel> {
    match view.program {
        Program::Table(program) | Program::Stamped(views::Stamped::Table(program)) => program,
        _ => panic!("{} is a table", view.kind),
    }
}

fn tips(model: &TableModel, row: usize) -> Vec<(&str, String)> {
    model.rows().info(row).tips.iter().map(|line| (&*line.label, tip_text(&line.figure))).collect()
}

fn tip_text(figure: &TipFigure) -> String {
    match figure {
        TipFigure::Value(value, format) => format_value(value, format, &FormatOptions::default()).unwrap().drawn,
        TipFigure::Text(text) => format_text(text, &FormatOptions::default()).drawn,
    }
}

fn keys(model: &TableModel) -> Vec<&str> {
    (0..model.len()).map(|row| model.rows().key(row).as_str()).collect()
}

fn project(view: &'static View, state: &State, tag: &str, hour: i32) -> widget_data::model::Valid<TableModel> {
    let options = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from(tag))))]).unwrap();
    program(view)(&options, state, &state.population, &views::Beside::NONE, hour).unwrap()
}

#[test]
fn refits_list_each_line_with_its_design_progress_and_dockyards_and_the_ships_on_it() {
    let campaign = campaign();
    let reg = Registration::Chain(&refits::DATASET);
    let by_hour = states(&campaign, reg, &refits::REFITS.instance(refits::REFITS.defaults()));

    let h0 = &by_hour[&0];
    assert_eq!(h0.missing, None);
    assert!(shown(cell(h0, "KRR#0/l501", "name")).is_some_and(|name| name.contains("Zeqq Lancer")));
    assert_eq!(cell(h0, "KRR#0/l501", "progress"), &points(2_500));
    assert_eq!(cell(h0, "KRR#0/l501", "dockyards"), &whole(3));
    assert_eq!(cell(h0, "KRR#0/l501/s11", "parent"), &Cell::Text(TextValue::Known(Text::new("KRR#0/l501").unwrap())));
    assert_eq!(shown(cell(h0, "KRR#0/l501/s11", "name")), Some("Zq Harrow"));
    assert_eq!(cell(h0, "KRR#0/l501/s11", "strength"), &points(2_500));
    let unnamed = cell(h0, "KRR#0/l501/s12", "name");
    assert!(partial(unnamed) && shown(unnamed).is_some_and(|name| name.contains("Zeqq Sloop")), "a ship with no recorded name shows its design, partial: {unnamed:?}");
    assert_eq!(cell(h0, "KRR#0/l501/s12", "strength"), &points(5_000));
    assert_eq!(cell(h0, "KRR#0/l501", "done"), &Cell::Value(Value::known(Fixed::new(100_000, 5).unwrap())));
    assert_eq!(cell(h0, "KRR#0/l501", "cost"), &Cell::Value(Value::known(Fixed::new(400_000, 5).unwrap())));
    assert_eq!(cell(h0, "KRR#0/l501", "remaining"), &Cell::Value(Value::known(Fixed::new(300_000, 5).unwrap())), "the remaining cost is the cost less the work done");
    assert_eq!(cell(h0, "KRR#0/l501", "ships"), &whole(2));
    assert_eq!(not_recorded(cell(h0, "MNN#1/l502", "cost")), Some(refits::NO_COST));
    assert_eq!(not_recorded(cell(h0, "MNN#1/l502", "remaining")), Some(refits::NO_COST));
    assert_eq!(shown(cell(h0, "KRR#0/l501/s11", "name_source")), Some(ships::OWN_NAME));
    assert_eq!(shown(cell(h0, "KRR#0/l501/s12", "name_source")), Some(ships::DESIGN_NAME));
    assert_eq!(cell(h0, "KRR#0/l501/s11", "hull"), &Cell::Value(Value::known(Fixed::new(50_000, 5).unwrap())));
    assert_eq!(cell(h0, "KRR#0/l501/s11", "maximum"), &Cell::Value(Value::known(Fixed::new(200_000, 5).unwrap())));
    assert!(shown(cell(h0, "KRR#0/l501/s11", "design")).is_some_and(|name| name.contains("Zeqq Sloop")));
    assert_eq!(shown(cell(h0, "KRR#0/l501/s11", "class")), Some("Zeqq frigate"), "the class is named from the recording's localisation");
    assert_eq!(shown(cell(h0, "KRR#0/l501/s11", "task_force")), Some("Harrow Squadron"));
    assert_eq!(shown(cell(h0, "KRR#0/l501/s11", "policy")), Some("Zq mend early"));
    assert_eq!(not_recorded(cell(h0, "KRR#0/l501/s12", "class")), Some(ships::NO_CLASS));
    assert_eq!(not_recorded(cell(h0, "KRR#0/l501/s12", "task_force")), Some(ships::NO_TASK_FORCE));
    assert_eq!(not_recorded(cell(h0, "KRR#0/l501/s12", "policy")), Some(ships::NO_POLICY));
    assert_eq!(not_recorded(cell(h0, "MNN#1/l502/s21", "maximum")), Some(ships::NO_MAXIMUM));
    assert_eq!(not_recorded(cell(h0, "MNN#1/l502", "progress")), Some(refits::NO_COST));
    assert_eq!(not_recorded(cell(h0, "MNN#1/l502/s21", "strength")), Some(ships::NO_MAXIMUM));
    assert_eq!(h0.population.unplaced, 1);
    assert_eq!(h0.population.refused.as_ref().map(|r| r.as_str()), Some(refits::UNPLACED));

    let h1 = &by_hour[&1];
    assert_eq!(cell(h1, "KRR#0/l501", "progress"), &points(2_750));
    assert_eq!(cell(h1, "KRR#0/l501/s11", "strength"), &points(3_000));

    assert!(by_hour[&4].missing.as_deref().is_some_and(|why| why.starts_with("Refits are")));
    let h5 = &by_hour[&5];
    assert_eq!(h5.missing, None);
    assert!(h5.table.position(&RowKey::from("KRR#0/l501")).is_some());
    assert!(h5.table.position(&RowKey::from("KRR#0/l501/s11")).is_none());
    assert!(h5.population.refused.as_ref().is_some_and(|why| why.as_str().contains("ships on each refit line are not listed")));
    assert!(not_recorded(cell(h5, "KRR#0/l501", "ships")).is_some(), "with the ships on each line unread, its ship count is not recorded");
    assert!(by_hour[&8].missing.is_none() && by_hour[&8].table.position(&RowKey::from("KRR#0/l501/s12")).is_some());

    let view = &refits_view::TABLE;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("refits", "default", "Refits", "Table", "Navy"));
    let model = project(view, h0, "KRR", 0);
    assert_eq!(keys(&model), ["KRR#0/l501", "KRR#0/l501/s11", "KRR#0/l501/s12"], "each line with its ships beneath");
    assert_eq!(model.rows().info(1).parent.as_ref().map(RowKey::as_str), Some("KRR#0/l501"));
    assert_eq!(model.spec().title.as_deref(), Some("3 dockyards"));
    let progress = model.column("progress").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(progress).unwrap(), widget_data::Direction::Descending)));
    assert!(matches!(model.rows().cell(1, progress), TableCell::Figure(f) if matches!(f.value, Value::NotApplicable(_))));
    assert!(model.spec().warnings.iter().any(|w| w.contains(refits::UNPLACED)));
    assert_eq!(tips(&model, 0), [("Work done", "1 IC".to_owned()), ("Cost", "4 IC".to_owned()), ("Remaining cost", "3 IC".to_owned()), ("Ships", "2".to_owned())]);
    assert_eq!(
        tips(&model, 1),
        [
            ("Name", ships::OWN_NAME.to_owned()),
            ("Hull strength", "0.5".to_owned()),
            ("Maximum hull strength", "2".to_owned()),
            ("Design", "Zeqq Sloop".to_owned()),
            ("Class", "Zeqq frigate".to_owned()),
            ("Task force", "Harrow Squadron".to_owned()),
            ("Repair policy", "Zq mend early".to_owned()),
        ]
    );
}

#[test]
fn repairs_list_each_ports_priority_and_dockyards_with_the_ships_waiting_and_name_ports_as_the_game_does() {
    let campaign = campaign();
    let reg = Registration::Chain(&repairs::DATASET);
    let by_hour = states(&campaign, reg, &repairs::REPAIRS.instance(repairs::REPAIRS.defaults()));

    let h0 = &by_hour[&0];
    assert_eq!(h0.missing, None);
    assert_eq!(shown(cell(h0, "KRR#0/p7001", "name")), Some("Harrowmouth"), "a renamed port is named by its localised name");
    assert_eq!(shown(cell(h0, "KRR#0/p7002", "name")), Some("Korr Lowharbour"), "a victory point takes its owner's own name first");
    let quay = cell(h0, "MNN#1/p7003", "name");
    assert!(!partial(quay) && shown(quay) == Some("Fenwick Quay"), "a recorded rename the localisation does not hold is the text the game shows: {quay:?}");
    assert_eq!(shown(cell(h0, "MNN#1/p7006", "name")), Some("Upper Fen"), "with no rename and no victory point, the state's name");
    assert_eq!(cell(h0, "MNN#1/p7007", "name"), &Cell::Text(TextValue::Known(Text::new("Harrow Sound").unwrap())), "a stateless port falls back to its strategic region name");
    let unmapped_port = cell(h0, "MNN#1/p7008", "name");
    assert!(partial(unmapped_port) && shown(unmapped_port) == Some("Province 7008"), "a stateless port absent from strategic regions keeps its province id, partial with reason: {unmapped_port:?}");
    assert_eq!(cell(h0, "KRR#0/p7001", "priority"), &whole(2));
    assert_eq!(cell(h0, "KRR#0/p7001", "dockyards"), &whole(4));
    assert_eq!(cell(h0, "KRR#0/p7001", "waiting"), &whole(2));
    assert_eq!(not_recorded(cell(h0, "KRR#0/p7002", "priority")), Some(repairs::NO_ORDER));
    assert_eq!(cell(h0, "MNN#1/p7006", "dockyards"), &Cell::Value(Value::Zero));
    assert_eq!(cell(h0, "KRR#0/p7001/q0", "strength"), &points(2_500));
    assert_eq!(shown(cell(h0, "KRR#0/p7001", "policy")), Some("Zq yard first"), "a port's repair policy is named from its priority through the recording's localisation");
    assert_eq!(shown(cell(h0, "MNN#1/p7003", "policy")), Some("NAVY_DOCKYARD_REPAIR_POLICY_1"));
    assert_eq!(not_recorded(cell(h0, "KRR#0/p7002", "policy")), Some(repairs::NO_ORDER));
    assert_eq!(shown(cell(h0, "KRR#0/p7001/q0", "task_force")), Some("Harrow Squadron"));
    assert_eq!(cell(h0, "KRR#0/p7001/q1", "hull"), &Cell::Value(Value::known(Fixed::new(30_000, 5).unwrap())));
    assert_eq!(cell(h0, "KRR#0/p7002/q0", "strength"), &points(2_500));
    assert_eq!(cell(h0, "KRR#0", "dockyards"), &whole(4));
    assert_eq!(cell(h0, "KRR#0", "limit"), &whole(9));
    assert_eq!(cell(h0, "KRR#0", "waiting"), &whole(2), "a ship queued at two ports is one ship waiting");
    assert!(h0.table.position(&RowKey::from("MNN#1/p7005")).is_none(), "an unowned port is not listed");
    assert_eq!(h0.population.unplaced, 1);

    let h3 = &by_hour[&3];
    assert!(h3.table.position(&RowKey::from("KRR#0/p7001/q0")).is_none());
    assert!(h3.table.position(&RowKey::from("KRR#0/p7002")).is_none(), "with the queue unread, a port with no repair order is not listed");
    assert!(not_recorded(cell(h3, "KRR#0/p7001", "waiting")).is_some());
    assert!(h3.population.refused.as_ref().is_some_and(|why| why.as_str().contains("ships waiting are not listed")));
    assert!(by_hour[&4].missing.as_deref().is_some_and(|why| why.starts_with("Repair ports are")));
    assert!(by_hour[&(GAP as i32)].missing.is_some());
    assert_eq!(cell(&by_hour[&8], "KRR#0/p7001/q0", "strength"), &points(6_500));

    let view = &repairs_view::TABLE;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("dockyards-and-repairs", "default", "Dockyards & Repairs", "Table", "Navy"));
    let model = project(view, h0, "KRR", 0);
    assert_eq!(keys(&model), ["KRR#0/p7001", "KRR#0/p7001/q0", "KRR#0/p7001/q1", "KRR#0/p7002", "KRR#0/p7002/q0"], "each port with its queue beneath, the country's own row left out");
    assert_eq!(model.spec().title.as_deref(), Some("2 ships waiting · 4 / 9 repair dockyards in use"));
    let waiting = model.column("waiting").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(waiting).unwrap(), widget_data::Direction::Descending)), "ports with ships waiting first, the queue in its own column");
    let priority = model.column("priority").unwrap();
    assert_eq!(widget_models::table::exact_text(&model, 0, priority), "Zq yard first", "the port's priority in the game's words, as its hover names it");
    assert_eq!(widget_models::table::exact_text(&model, 0, waiting), "2");
    let dockyards = model.column("dockyards").unwrap();
    assert_eq!(&*model.columns()[dockyards].label, "Repair Dockyards", "the head names the dockyards repairing at the port, never the state's dockyard buildings, so 0 at an idle port reads as nothing being repaired");
    assert_eq!(tips(&model, 0), [("Repair policy", "Zq yard first".to_owned()), ("Ships waiting", "2".to_owned())]);
    assert_eq!(tips(&model, 2)[0], ("Name", ships::DESIGN_NAME.to_owned()));
    assert_eq!(tips(&model, 2)[4], ("Class", "—".to_owned()), "a class the recording does not hold is a dash");
    let fen = project(view, h0, "MNN", 0);
    assert_eq!(keys(&fen), ["MNN#1/p7003", "MNN#1/p7006", "MNN#1/p7007", "MNN#1/p7008"]);
}

#[test]
fn refits_and_repairs_are_a_function_of_the_recording_and_pinned() {
    let campaign = campaign();
    let repairs_reg = Registration::Chain(&repairs::DATASET);
    let repairs_instance = repairs::REPAIRS.instance(repairs::REPAIRS.defaults());
    dataset_fixtures::shapes::property(&campaign, repairs_reg, &repairs_instance, 16).unwrap();
}

const CUTTER: u64 = 1005;

fn refit_campaign() -> Campaign {
    refit_campaign_read(None)
}

fn refit_campaign_read(campaign_row: Option<fn(u32) -> Option<Option<i32>>>) -> Campaign {
    let recorded = recording(6, |s, h| {
        match campaign_row.map(|row| row(h)) {
            Some(Some(start)) => snapshot(s, TableId::Campaign, &[CampaignRow { id: b"campaign".to_vec(), start: start.into() }]),
            Some(None) => snapshot::<CampaignRow>(s, TableId::Campaign, &[]),
            None => {}
        }
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: MNN, canonical_slot: 1 }]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..Default::default() }, CountryAppearanceRow { country: MNN, ..Default::default() }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 7, literal: b"zq_hull".to_vec() }]);
        let design = |id, name: &str| VariantDefinitionRow { id, equipment_token: 7, archetype_token: 7, creator_link: KRR, display_name: name.as_bytes().to_vec(), ..Default::default() };
        snapshot(s, TableId::VariantDefinitions, &[design(SLOOP, "Zeqq Sloop"), design(LANCER, "Zeqq Lancer"), design(CUTTER, "Zeqq Cutter")]);
        let running = h < 3;
        let refitted = if running { [SLOOP, CUTTER] } else { [LANCER, LANCER] };
        snapshot(s, TableId::ShipModels, &[model(11, refitted[0], None), model(12, refitted[1], None), model(21, CUTTER, None)]);
        let mut lines = vec![line(502, MNN, SLOOP, 1, 10)];
        let mut progress = vec![NavalRefitProgressRow { line: 502, progress_raw: 1 }];
        let mut on = vec![NavalRefitShipRow { ship: 21, line: 502 }];
        if running {
            lines.push(line(501, KRR, LANCER, 3, 400_000));
            progress.push(NavalRefitProgressRow { line: 501, progress_raw: 1 });
            on.extend([NavalRefitShipRow { ship: 11, line: 501 }, NavalRefitShipRow { ship: 12, line: 501 }]);
        }
        snapshot(s, TableId::ProductionLines, &lines);
        snapshot(s, TableId::NavalRefitProgress, &progress);
        snapshot(s, TableId::NavalRefitShips, &on);
        let output = |line, country, variant, units, spent, ended| ProductionLineOutputRow {
            line,
            ordinal: 0,
            country,
            variant,
            units,
            exact: true,
            observed_since_creation: campaign_row.is_none(),
            ended,
            spent_raw: Recorded::Value(Some(spent)),
            purpose: Recorded::Value(OutputPurpose::Refit.raw()),
            ..Default::default()
        };
        let hour = i64::from(h);
        let mut outputs = vec![output(502, MNN, SLOOP, 0, 7_000, false)];
        if h <= 3 {
            outputs.push(output(501, KRR, LANCER, hour, 100_000 * (hour + 1), h == 3));
        }
        snapshot(s, TableId::ProductionLineOutput, &outputs);
    });
    Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, 5)], span: Span::new(0, 5).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn refit_history_keeps_each_line_and_the_designs_it_refitted_from_after_it_ends() {
    let instance = refit_history::REFIT_HISTORY.instance(refit_history::REFIT_HISTORY.defaults());
    let by_hour = states(&refit_campaign(), Registration::Chain(&refit_history::DATASET), &instance);
    let line = "KRR#0/t7/v1002/r501";
    let h1 = &by_hour[&1];
    assert_eq!(h1.missing, None);
    assert_eq!(cell(h1, line, "dockyards"), &whole(3));
    assert_eq!(cell(h1, line, "ships"), &whole(2));

    let h5 = &by_hour[&5];
    assert_eq!(h5.missing, None);
    assert_eq!(cell(h5, line, "ic"), &Cell::Value(Value::known(Fixed::new(400_000, 5).unwrap())), "the line keeps its IC after its row leaves the table");
    assert_eq!(cell(h5, line, "refitted"), &whole(3));
    assert_eq!(not_recorded(cell(h5, line, "from")), None);
    assert!(matches!(cell(h5, line, "from"), Cell::Text(TextValue::NotApplicable(why)) if why.as_str() == refit_history::SEVERAL));
    assert!(matches!(cell(h5, line, "dockyards"), Cell::Value(Value::NotApplicable(why)) if why.as_str() == refit_history::ENDED));
    for (source, name) in [(SLOOP, "Zeqq Sloop"), (CUTTER, "Zeqq Cutter")] {
        let key = format!("{line}/v{source}");
        assert!(shown(cell(h5, &key, "from")).is_some_and(|from| from.contains(name)));
        assert!(shown(cell(h5, &key, "to")).is_some_and(|to| to.contains("Zeqq Lancer")));
        assert_eq!(cell(h5, &key, "parent"), &Cell::Text(TextValue::Known(Text::new(line).unwrap())));
        assert_eq!(cell(h5, &key, "ships"), &whole(1));
        assert!(matches!(cell(h5, &key, "ic"), Cell::Value(Value::NotApplicable(why)) if why.as_str() == refit_history::NOT_SPLIT), "the line's IC is not split by source");
    }
    assert_eq!(shown(cell(h5, line, "category-key")), Some("interface_category_screen_ships"));
    assert_eq!(shown(cell(h5, line, "factory")), Some("Dockyards"), "a ship category is built by dockyards");
    let single = "MNN#1/t7/v1001/r502";
    assert!(shown(cell(h5, single, "from")).is_some_and(|from| from.contains("Zeqq Cutter")), "a line with one source names it on the line");
    assert_eq!(cell(h5, single, "ic"), &Cell::Value(Value::known(Fixed::new(7_000, 5).unwrap())));
}

fn refit_instance() -> dataset::Instance {
    refit_history::REFIT_HISTORY.instance(refit_history::REFIT_HISTORY.defaults())
}

#[test]
fn refit_history_hands_over_at_any_hour_and_reads_back_from_its_stored_form() {
    hands_over(&refit_campaign(), Registration::Chain(&refit_history::DATASET), &refit_instance()).unwrap();
    let row: fn(u32) -> Option<Option<i32>> = |h| match h {
        0..=1 => Some(Some(0)),
        2..=4 => None,
        _ => Some(None),
    };
    let started = refit_campaign_read(Some(row));
    let by_hour = states(&started, Registration::Chain(&refit_history::DATASET), &refit_instance());
    let single = "MNN#1/t7/v1001/r502";
    assert_eq!(cell(&by_hour[&4], single, "ic"), &Cell::Value(Value::known(Fixed::new(7_000, 5).unwrap())), "a line counted from the campaign's start, read before the Campaign row was gone, is counted its whole life");
    assert!(
        matches!(cell(&by_hour[&5], single, "ic"), Cell::Value(Value::Partial { bound: Bound::AtLeast, .. })),
        "a start the game no longer gives makes a line still read counted only since it was first seen, at that hour, though nothing else changed: {:?}",
        cell(&by_hour[&5], single, "ic")
    );
    assert_eq!(cell(&by_hour[&5], "KRR#0/t7/v1002/r501", "ic"), &Cell::Value(Value::known(Fixed::new(400_000, 5).unwrap())), "a line no longer read keeps what it was counted as");
    hands_over(&started, Registration::Chain(&refit_history::DATASET), &refit_instance()).unwrap();
    dataset_fixtures::shapes::property(&refit_campaign(), Registration::Chain(&refit_history::DATASET), &refit_instance(), 16).unwrap();
}

#[test]
fn the_reader_names_each_refit_as_the_fold_does_from_name_keys_that_hold_no_name() {
    let named = refit_campaign();
    let plain = Campaign { facts: Facts { names: Arc::new(Names::default()), ..named.facts.clone() }, ..refit_campaign() };
    let localised = keyed_states(&named, Registration::Chain(&refit_history::DATASET), &refit_instance());
    let unnamed = keyed_states(&plain, Registration::Chain(&refit_history::DATASET), &refit_instance());
    for ((hour, state, keys), (_, _, plain_keys)) in localised.iter().zip(&unnamed) {
        assert_eq!(keys, plain_keys, "hour {hour}: a row's name key does not depend on the recording's localisation");
        assert_eq!(keys.len(), state.table.rows().len(), "hour {hour}: every row has a name key");
        for row in state.table.rows() {
            let Some(dataset::keyed::Named::Cells(cells)) = refit_history::named(&named.facts, "", keys.get(row.key.as_str()), *hour) else { panic!("hour {hour}: row {} is not named", row.key.as_str()) };
            let held: Vec<&Cell> = refit_history::NAMED_COLUMNS.iter().map(|column| &row.cells[state.table.column(column).unwrap()]).collect();
            assert_eq!(cells.iter().collect::<Vec<_>>(), held, "hour {hour}: row {} is named on read as the fold names it", row.key.as_str());
        }
    }
}

fn loaded_refit(missed: bool) -> Campaign {
    let recorded = dataset::testing::recording_runs(&[(0, 5), (5, 3)], |s, run, ordinal| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..Default::default() }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 7, literal: b"zq_hull".to_vec() }]);
        let design = |id, name: &str| VariantDefinitionRow { id, equipment_token: 7, archetype_token: 7, creator_link: KRR, display_name: name.as_bytes().to_vec(), ..Default::default() };
        snapshot(s, TableId::VariantDefinitions, &[design(SLOOP, "Zeqq Sloop"), design(LANCER, "Zeqq Lancer")]);
        snapshot(s, TableId::ShipModels, &[model(11, SLOOP, None)]);
        snapshot(s, TableId::ProductionLines, &[line(501, KRR, LANCER, 3, 400_000)]);
        snapshot(s, TableId::NavalRefitProgress, &[NavalRefitProgressRow { line: 501, progress_raw: 1 }]);
        snapshot(s, TableId::NavalRefitShips, &[NavalRefitShipRow { ship: 11, line: 501 }]);
        let units = i64::from(ordinal) + 1;
        snapshot(
            s,
            TableId::ProductionLineOutput,
            &[ProductionLineOutputRow {
                line: 501,
                country: KRR,
                variant: LANCER,
                units,
                exact: true,
                observed_since_creation: run == 0,
                since_hour: if run == 0 { 0 } else { 5 },
                spent_raw: Recorded::Value(Some(100_000 * units)),
                purpose: Recorded::Value(OutputPurpose::Refit.raw()),
                ..Default::default()
            }],
        );
    });
    let last = if missed { 3 } else { 4 };
    Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, last), (1, 5, 7)], span: Span::new(0, 7).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn a_refit_line_across_a_load_counts_on_and_is_at_least_what_was_recorded_when_the_load_missed_hours() {
    let line = "KRR#0/t7/v1002/r501";
    let whole_run = states(&loaded_refit(false), Registration::Chain(&refit_history::DATASET), &refit_instance());
    let mut first_lost = dataset::uncounted::Uncounted::new();
    first_lost.joined(dataset::fold::Seam { last: 4, first: 5, handed: 4 });
    first_lost.missed(5);
    let first_why = first_lost.since(0).expect("the run's first hour");
    let first_at_least = |raw: i128, scale: u8| Cell::Value(Value::partial(Fixed::new(raw, scale).unwrap(), dataset::rows::reason(&first_why), Bound::AtLeast));
    assert_eq!(cell(&whole_run[&7], line, "refitted"), &first_at_least(8, 0), "the ships refitted before the load are kept and the new run's are added, and the run's first hour, the hour after its parent's last, makes them a lower bound that names it");
    assert_eq!(cell(&whole_run[&7], line, "ic"), &first_at_least(800_000, 5));
    let missed = states(&loaded_refit(true), Registration::Chain(&refit_history::DATASET), &refit_instance());
    let mut unread = dataset::uncounted::Uncounted::new();
    unread.joined(dataset::fold::Seam { last: 3, first: 5, handed: 3 });
    unread.gap(4);
    unread.missed(5);
    let why = unread.since(0).expect("the hour no session read");
    let at_least = |raw: i128, scale: u8| Cell::Value(Value::partial(Fixed::new(raw, scale).unwrap(), dataset::rows::reason(&why), Bound::AtLeast));
    assert_eq!(cell(&missed[&3], line, "refitted"), &whole(4), "before the load nothing was missed");
    assert_eq!(cell(&missed[&7], line, "refitted"), &at_least(7, 0), "the hour the recording missed at the load makes the refits a lower bound");
    assert_eq!(cell(&missed[&7], line, "ic"), &at_least(700_000, 5));
    hands_over(&loaded_refit(true), Registration::Chain(&refit_history::DATASET), &refit_instance()).unwrap();
}

fn refit_load_at_the_parents_last_hour(handed: i32) -> State {
    refit_resumed_after_the_parents_last_hour(4, handed)
}

fn refit_resumed_after_the_parents_last_hour(first: i32, handed: i32) -> State {
    let recorded = dataset::testing::recording_runs(&[(0, 5), (first, (7 - first).unsigned_abs())], |s, run, ordinal| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..Default::default() }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 7, literal: b"zq_hull".to_vec() }]);
        let design = |id, name: &str| VariantDefinitionRow { id, equipment_token: 7, archetype_token: 7, creator_link: KRR, display_name: name.as_bytes().to_vec(), ..Default::default() };
        snapshot(s, TableId::VariantDefinitions, &[design(SLOOP, "Zeqq Sloop"), design(LANCER, "Zeqq Lancer")]);
        snapshot(s, TableId::ShipModels, &[model(11, SLOOP, None)]);
        snapshot(s, TableId::ProductionLines, &[line(501, KRR, LANCER, 3, 400_000)]);
        snapshot(s, TableId::NavalRefitProgress, &[NavalRefitProgressRow { line: 501, progress_raw: 1 }]);
        snapshot(s, TableId::NavalRefitShips, &[NavalRefitShipRow { ship: 11, line: 501 }]);
        let (since, units) = if run == 0 { (0, i64::from(ordinal) + 1) } else { (first, i64::from(ordinal)) };
        snapshot(
            s,
            TableId::ProductionLineOutput,
            &[ProductionLineOutputRow {
                line: 501,
                country: KRR,
                variant: LANCER,
                units,
                exact: true,
                observed_since_creation: run == 0,
                since_hour: since,
                spent_raw: Recorded::Value(Some(100_000 * units)),
                purpose: Recorded::Value(OutputPurpose::Refit.raw()),
                ..Default::default()
            }],
        );
    });
    let campaign = Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, 4), (1, first, 6)], span: Span::new(0, 6).unwrap(), witnessed: BTreeMap::new() };
    let instance = refit_instance();
    let reg = &refit_history::DATASET;
    let mut fold = (reg.open)(&instance, &campaign.facts);
    let mut cursor = campaign.recording.cursor(0, reg.inputs);
    for hour in 0..=handed {
        fold.hour(&cursor.at(hour, hour == 0));
        fold.take(&mut Vec::new());
    }
    let mut records = Vec::new();
    assert!(fold.export(&mut |k, b| records.push((k, b.to_vec()))));
    let mut next = (reg.open)(&instance, &campaign.facts);
    next.import(&records).expect("the new run's fold takes the hand-over");
    next.joined(dataset::fold::Seam { last: 4, first, handed });
    let mut cursor = campaign.recording.cursor(1, reg.inputs);
    for hour in first..=6 {
        next.hour(&cursor.at(hour, hour == first));
        next.take(&mut Vec::new());
    }
    next.shown().clone()
}

#[test]
fn a_refit_line_loaded_at_the_parents_last_hour_counts_that_hour_only_when_the_run_is_handed_the_parents_reading_of_it() {
    let line = "KRR#0/t7/v1002/r501";
    assert_eq!(cell(&refit_load_at_the_parents_last_hour(4), line, "refitted"), &whole(7), "handed the parent's reading of the hour of the load, the run counts it, and nothing is refitted while the game sits paused");
    let mut lost = dataset::uncounted::Uncounted::new();
    lost.joined(dataset::fold::Seam { last: 4, first: 4, handed: 3 });
    lost.missed(4);
    let why = lost.since(0).expect("the hour of the load");
    assert_eq!(
        cell(&refit_load_at_the_parents_last_hour(3), line, "refitted"),
        &Cell::Value(Value::partial(Fixed::integer(6), dataset::rows::reason(&why), Bound::AtLeast)),
        "handed the hour before, the run loses the hour of the load, and the bound names it"
    );
    let mut first_lost = dataset::uncounted::Uncounted::new();
    first_lost.joined(dataset::fold::Seam { last: 4, first: 5, handed: 4 });
    first_lost.missed(5);
    let why = first_lost.since(0).expect("the run's first hour");
    assert_eq!(
        cell(&refit_resumed_after_the_parents_last_hour(5, 4), line, "refitted"),
        &Cell::Value(Value::partial(Fixed::integer(6), dataset::rows::reason(&why), Bound::AtLeast)),
        "a run that starts the hour after its parent's last loses its own first hour, and the bound names it"
    );
}
