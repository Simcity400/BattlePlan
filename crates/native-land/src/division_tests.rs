use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{self, DefinitionSource, Definitions};
use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Facts, Instance, Names, Registration, State};
use replay_data::rows::{
    DeploymentEquipmentRow, DivisionEquipmentCountRow, DivisionEquipmentTemplateRow, DivisionTemplateIconRow, DivisionTemplateRow, LexicalTokenRow, Recorded, TableId, TemplateGrids, TemplateSettings, TemplateSubunit, VariantDefinitionRow,
};
use timeline::Span;
use views::{OptionValue, Program, View};
use widget_data::model::{Cell, RowKey};
use widget_data::{Fixed, TextValue, Value};
use widget_models::table::TableModel;

pub(crate) const KRR: u32 = 100;
pub(crate) const MNN: u32 = 101;
pub(crate) const SECOND_LINK: u32 = 150;

pub(crate) fn instance(descriptor: &'static dataset::Descriptor) -> Instance {
    descriptor.instance(descriptor.defaults())
}

pub(crate) fn states(campaign: &Campaign, dataset: &'static dataset::Dataset) -> BTreeMap<i32, State> {
    dataset_fixtures::states(campaign, Registration::Chain(dataset), &instance(dataset.descriptor))
}

pub(crate) fn row(state: &State, key: &str) -> Option<usize> {
    state.table.position(&RowKey::from(key))
}

pub(crate) fn cell<'a>(state: &'a State, key: &str, column: &str) -> &'a Cell {
    let at = state.table.column(column).unwrap_or_else(|| panic!("no column {column}"));
    state.table.cell(row(state, key).unwrap_or_else(|| panic!("no row {key}; have {:?}", state.table.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>())), at)
}

pub(crate) fn text(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Text(TextValue::Known(text)) => Some(text.as_str().to_owned()),
        _ => None,
    }
}

pub(crate) fn why(cell: &Cell) -> String {
    match cell {
        Cell::Text(TextValue::NotRecorded(why) | TextValue::Partial { reason: why, .. }) => why.as_str().to_owned(),
        Cell::Value(value) => value.reason().map(|r| r.as_str().to_owned()).unwrap_or_else(|| panic!("{value:?} gives no reason")),
        other => panic!("{other:?} gives no reason"),
    }
}

pub(crate) fn value(cell: &Cell) -> &Value {
    cell.value().unwrap_or_else(|| panic!("{cell:?} holds no value"))
}

pub(crate) fn whole(n: i128) -> Value {
    Value::known(Fixed::integer(n))
}

pub(crate) fn program(view: &View) -> views::PerHour<TableModel> {
    match view.program {
        Program::Table(program) | Program::Stamped(views::Stamped::Table(program)) => program,
        _ => panic!("{} is a table", view.kind),
    }
}

pub(crate) fn chosen(view: &'static View, tag: &str) -> views::Options {
    view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from(tag))))]).unwrap()
}

macro_rules! holders {
    ($s:expr) => {{
        dataset::testing::snapshot($s, replay_data::rows::TableId::TagHolders, &[dataset::testing::holder("KRR", 0, 0, $crate::division_tests::KRR), dataset::testing::holder("MNN", 1, 1, $crate::division_tests::MNN)]);
        dataset::testing::snapshot($s, replay_data::rows::TableId::TagNames, &[replay_data::rows::TagNameRow { number: 0, tag: b"KRR".to_vec() }, replay_data::rows::TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        dataset::testing::snapshot(
            $s,
            replay_data::rows::TableId::CountryLinks,
            &[
                replay_data::rows::CountryLinkRow { id: $crate::division_tests::KRR, canonical_slot: 0 },
                replay_data::rows::CountryLinkRow { id: $crate::division_tests::MNN, canonical_slot: 1 },
                replay_data::rows::CountryLinkRow { id: $crate::division_tests::SECOND_LINK, canonical_slot: 0 },
            ],
        );
    }};
}

pub(crate) fn literal(token: u32, text: &str) -> LexicalTokenRow {
    LexicalTokenRow { token, literal: text.as_bytes().to_vec() }
}

fn unit(token: u32, count: i32) -> TemplateSubunit {
    TemplateSubunit { token, local: 0, count }
}

fn icon(template: u64, grids: TemplateGrids, settings: Option<TemplateSettings>) -> DivisionTemplateIconRow {
    DivisionTemplateIconRow {
        template,
        priority_unit: 3,
        priority_unit_name: b"zinfantry".to_vec(),
        custom_icon: -1,
        base_width: Recorded::Value(Some(1_850_000)),
        grids: Recorded::Value(grids),
        settings: settings.map_or(Recorded::NotRecorded, |s| Recorded::Value(Some(Arc::new(s)))),
        ..Default::default()
    }
}

fn settings(roster_ordinal: u32, priority: i32, obsolete: u8) -> TemplateSettings {
    TemplateSettings { roster_ordinal, priority, obsolete, ..Default::default() }
}

pub(crate) fn names() -> Names {
    let mut names = Names::default();
    for (key, text) in [("ZZ_TPL_LINE", "Plain Line"), ("KRR_ZZ_TPL_LINE", "Korr Line"), ("zq_inf", "Zinf"), ("zq_eng", "Zeng"), ("zq_rec", "Zrec"), ("TEMPLATE_PRIO_1", "Zmedium")] {
        names.insert(key, text);
    }
    names
}

const H1936: i32 = 60_759_360;
const UNDATED_MARK: i32 = game_model::calendar::HOUR_EPOCH + game_model::calendar::DAYS_PER_YEAR * game_model::calendar::HOURS_PER_DAY;
const REFUSED: u32 = 5;
const UNREAD: u32 = 10;

fn templates_campaign() -> Campaign {
    let recording = recording(1, |s, h| {
        holders!(s);
        if h < 9 {
            s.unavailable_unwritten(&[TableId::SubunitDesigns], format!("SubunitDesigns {}", replay_data::scope::NOT_IN_SESSION).as_bytes()).unwrap();
        } else {
            use replay_data::rows::{AvailableEquipmentVariantRow, SimulationFeatureRow, SubunitDesignRow, VariantModuleRow, VariantStatsRow, VariantUpgradeRow};
            snapshot::<SubunitDesignRow>(s, TableId::SubunitDesigns, &[]);
            snapshot::<VariantDefinitionRow>(s, TableId::VariantDefinitions, &[]);
            snapshot::<VariantStatsRow>(s, TableId::VariantStats, &[]);
            snapshot::<VariantUpgradeRow>(s, TableId::VariantUpgrades, &[]);
            snapshot::<VariantModuleRow>(s, TableId::VariantModules, &[]);
            snapshot::<AvailableEquipmentVariantRow>(s, TableId::AvailableEquipmentVariants, &[]);
            snapshot(s, TableId::SimulationFeatures, &[SimulationFeatureRow::default()]);
        }
        snapshot(s, TableId::LexicalTokens, &[literal(7, "zq_inf"), literal(8, "zq_eng"), literal(9, "zq_rec"), literal(11, "zq_odd")]);
        if h != REFUSED {
            let named = |template: u64, owner: u32, name: &str, key: Option<&str>| DivisionTemplateRow { template, owner, name: name.as_bytes().to_vec(), name_key: key.map_or(Recorded::NotRecorded, |k| Recorded::Value(k.as_bytes().to_vec())), ..Default::default() };
            let roster = [
                named(500, KRR, "Zed Rifles", None),
                named(501, SECOND_LINK, "", Some("ZZ_TPL_LINE")),
                named(502, MNN, "", Some("ZZ_TPL_LINE")),
                named(503, 999, "Lost Line", None),
                named(504, 0, "Nobody", None),
                named(505, KRR, "Old Guard", None),
                named(506, MNN, "Setup Guard", None),
            ];
            snapshot(s, TableId::DivisionTemplates, &roster);
        }
        if h != UNREAD {
            let full = TemplateGrids { regiments: vec![unit(7, 9)], regimental_support: vec![], support: vec![unit(8, 1), unit(9, 2), unit(0, 1)] };
            let odd = TemplateGrids { regiments: vec![unit(11, 1), unit(7, 3)], ..Default::default() };
            let unreadable = DivisionTemplateIconRow { model_unreadable: 1, ..icon(502, TemplateGrids::default(), None) };
            let rifles = TemplateSettings { locked: 1, allow_new_equipment: 1, total_manpower: 10_000, ..settings(1, 1, 0) };
            let guard = TemplateSettings { obsolete_change_date: H1936, ..settings(2, 0, 1) };
            let undated = TemplateSettings { obsolete_change_date: UNDATED_MARK, ..settings(3, 0, 1) };
            let rifles = if h == 9 {
                DivisionTemplateIconRow { model_unreadable: 1, ..icon(500, TemplateGrids::default(), Some(rifles)) }
            } else {
                icon(500, full, Some(rifles))
            };
            snapshot(s, TableId::DivisionTemplateIcons, &[rifles, icon(501, odd, Some(settings(0, 5, 0))), unreadable, icon(505, TemplateGrids::default(), Some(guard)), icon(506, TemplateGrids::default(), Some(undated))]);
        }
        let count = |slot: u32, unresolved: i64| DivisionEquipmentCountRow { slot, side: DivisionEquipmentCountRow::OWNER, unresolved, ..Default::default() };
        snapshot(s, TableId::DivisionEquipmentCounts, &[count(0, 0), count(1, i64::from(h >= 3))]);
        let by = |side: u8, template: u64, divisions: i64| DivisionEquipmentTemplateRow { slot: 0, side, template, divisions: Recorded::Value(divisions), ..Default::default() };
        snapshot(s, TableId::DivisionEquipmentByTemplate, &[by(DivisionEquipmentCountRow::OWNER, 500, if h >= 2 { 6 } else { 4 }), by(DivisionEquipmentCountRow::HOST, 501, 9)]);
    });
    let facts = Facts { names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(LandDefs))), ..Facts::default() };
    Campaign { facts, recording, stretches: vec![(0, 0, 6), (0, 9, 12)], span: Span::new(0, 12).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn templates_list_each_countrys_templates_with_their_fielded_divisions_composition_and_settings() {
    let by_hour = states(&templates_campaign(), &crate::templates::DATASET);
    let h1 = &by_hour[&1];
    assert_eq!(text(cell(h1, "500", "name")).as_deref(), Some("Zed Rifles"));
    assert_eq!(text(cell(h1, "501", "name")).as_deref(), Some("Korr Line"), "a key is named by its owner's own localisation first");
    assert_eq!(text(cell(h1, "502", "name")).as_deref(), Some("Plain Line"), "and by the plain key when the owner has none");
    assert_eq!(text(cell(h1, "501", "country")).as_deref(), Some("KRR"), "a template's owner is found through its country link");
    assert!(matches!(cell(h1, "500", "counter"), Cell::Art(art) if &*art.handle == "unit/1/zinfantry"));
    assert_eq!(value(cell(h1, "500", "fielded")), &whole(4));
    assert_eq!(value(cell(&by_hour[&2], "500", "fielded")), &whole(6), "fielded divisions follow the recorded count");
    assert_eq!(value(cell(h1, "501", "fielded")), &Value::Zero, "divisions counted for a host are not the owner's");
    let hosted = dataset_fixtures::states(&templates_campaign(), Registration::Chain(&crate::templates::DATASET), &host_templates());
    assert_eq!(value(cell(&hosted[&1], "501", "fielded")), &whole(9), "counted for the host, the divisions it hosts are its own");
    assert_eq!(value(cell(&hosted[&1], "500", "fielded")), &Value::Zero, "and those counted for their owner are not");
    assert_eq!(value(cell(h1, "502", "fielded")), &Value::Zero);
    assert_eq!(why(cell(&by_hour[&3], "502", "fielded")), crate::templates::UNLINKED_DIVISION, "a division without a country link makes the count unknown, never a lower number");
    assert_eq!(text(cell(h1, "500", "battalions")).as_deref(), Some("Zinf \u{d7}9 \u{b7} Zeng, Zrec \u{d7}2"));
    assert_eq!(text(cell(h1, "501", "battalions")).as_deref(), Some("zq_odd \u{d7}1, Zinf \u{d7}3"), "a sub-unit the localisation has no entry for is named by its key, as the game shows it");    assert_eq!(why(cell(h1, "502", "battalions")), crate::templates::MODEL_UNREADABLE);
    assert_eq!(value(cell(h1, "500", "width")), &Value::known(Fixed::from_i64(1_850_000, 5).unwrap()));
    assert_eq!(text(cell(h1, "500", "priority")).as_deref(), Some("Zmedium"));
    assert!(why(cell(h1, "501", "priority")).contains("priority 5 has no proved name"));
    assert!(why(cell(h1, "502", "priority")).contains("settings were not recorded"));
    assert!(why(cell(h1, "502", "ordinal")).contains("settings were not recorded"), "an unrecorded roster place is missing, never zero");
    assert_eq!(value(cell(h1, "505", "obsolete")), &whole(1));
    assert_eq!(value(cell(h1, "500", "obsolete")), &Value::Zero);
    assert_eq!((text(cell(h1, "500", "line")).as_deref(), text(cell(h1, "500", "support")).as_deref()), (Some("Zinf \u{d7}9"), Some("Zeng, Zrec \u{d7}2")), "the line battalions and the support companies apart");
    assert!(matches!(cell(h1, "505", "line"), Cell::Text(TextValue::NotApplicable(_))), "a template with no battalions lists none");
    let flags = ["locked", "recruits", "new-equipment", "foreign-equipment"].map(|key| value(cell(h1, "500", key)).clone());
    assert_eq!(flags, [whole(1), Value::Zero, whole(1), Value::Zero], "the template's recorded settings");
    assert_eq!(value(cell(h1, "500", "manpower")), &whole(10_000), "the manpower a division of the template needs");
    assert!(matches!(value(cell(h1, "500", "obsolete-since")), Value::NotApplicable(_)), "a current template has no obsolete date");
    assert_eq!(value(cell(h1, "505", "obsolete-since")), &whole(i128::from(H1936)), "an obsolete template keeps the recorded date it was marked");
    assert!(
        matches!(value(cell(h1, "506", "obsolete-since")), Value::NotApplicable(why) if why.as_str() == crate::templates::UNDATED_OBSOLETE),
        "a template the game holds obsolete with no date has no date to show, never a missing one: {:?}",
        value(cell(h1, "506", "obsolete-since"))
    );
    for absent in ["503", "504"] {
        assert!(row(h1, absent).is_none(), "template {absent} is not listed");
    }
    assert_eq!(h1.population.unplaced, 1, "a template whose owner has no country link is counted as not placed");
    assert!(by_hour[&(REFUSED as i32)].missing.as_deref().is_some_and(|why| why.contains("Division templates")), "an hour without the roster is refused, naming it");
    assert!(by_hour[&7].missing.is_some(), "an hour without a session is refused");
    let h9 = &by_hour[&9];
    assert_eq!(text(cell(h9, "500", "name")).as_deref(), Some("Zed Rifles"), "a new stretch lists the templates again");
    assert_eq!(value(cell(h9, "500", "manpower")), &whole(10_000), "settings are still available when composition failed");
    assert_eq!(value(cell(h9, "505", "production-cost")), &Value::Zero, "a recorded empty template has no cost");
    for stat in ["speed", "production-cost"] {
        let reading = value(cell(h9, "500", stat));
        assert!(matches!(reading, Value::NotRecorded(why) if why.as_str() == crate::templates::MODEL_UNREADABLE), "unreadable composition gave {stat} {reading:?}");
    }
    assert_eq!(value(cell(&by_hour[&11], "500", "speed")), &Value::Zero, "a later readable composition restores designer stats");
    assert!(why(cell(&by_hour[&(UNREAD as i32)], "500", "battalions")).contains("not read"), "composition not read is missing, with the reason");
}

#[test]
fn the_template_table_lists_the_chosen_countrys_templates_in_roster_order_with_obsolete_ones_apart() {
    let by_hour = states(&templates_campaign(), &crate::templates::DATASET);
    let h1 = &by_hour[&1];
    let view = &crate::template_view::TABLE;
    assert!(program(view)(&view.options(Vec::new()).unwrap(), h1, &h1.population, &views::Beside::NONE, 1).is_err(), "the table asks for a country");
    let model = program(view)(&chosen(view, "KRR"), h1, &h1.population, &views::Beside::NONE, 1).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    let designer: Vec<&str> = crate::template_view::DESIGNER_STATS.iter().map(|(key, _)| *key).collect();
    assert_eq!(keys[1..3], ["template", "priority"]);
    assert_eq!(keys[3..3 + designer.len()], designer[..], "the designer's stats follow the name, led by production cost, soft and hard attack, breakthrough and organisation");
    assert_eq!(keys[3 + designer.len()..], ["fielded", "width", "manpower", "training-time"], "the composition is not a column");
    let stat = model.columns().iter().position(|c| &*c.key == "soft-attack").unwrap();
    assert!(matches!(model.rows().cell(0, stat).value(), Some(Value::NotRecorded(why)) if why.as_str() == "This recording was made before the recorder kept division designer stats"), "a recording without the designer's inputs says it was made before they were recorded");
    assert!(model.look(model.columns().iter().position(|c| &*c.key == "defense").unwrap()).optional, "every other stat is in the columns menu");
    let look = |key: &str| model.look(model.columns().iter().position(|c| &*c.key == key).unwrap());
    assert!(look("soft-attack").optional, "designer stats the recording does not hold wait in the columns menu, never shown as columns not recorded");
    assert!(["width", "manpower", "training-time"].iter().all(|key| !look(key).optional), "the stats it does hold take the room instead");
    assert_eq!(look("priority").tone, widget_models::table::Tone::Secondary, "a priority most templates leave at its default reads quietly");
    let detail = model.rows().info(0).detail.as_ref().expect("a template row opens the division designer");
    let shown = crate::template_view::TemplateShown::of(&detail.subject).expect("the row names its template");
    assert_eq!((&*detail.detail, shown.template, shown.hour, shown.stats.len()), (crate::template_view::DETAIL, 501, 1, designer.len()));
    let rows: Vec<&str> = (0..model.len()).map(|row| model.rows().key(row).as_str()).collect();
    assert_eq!(rows, ["501", "500", "obsolete", "505"], "current templates in roster order, then the obsolete ones under their own row");
    let fielded = model.column("fielded").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(fielded).unwrap(), widget_data::Direction::Descending)), "the templates in use lead, the roster order breaking ties");
    let priority = model.column("priority").unwrap();
    assert!(matches!(model.rows().cell(1, priority), widget_models::table::TableCell::Text(TextValue::Known(t), _) if t.as_str() == "Zmedium"), "a priority reads as the game names it, not a glyph");
    assert!(matches!(model.rows().cell(0, priority), widget_models::table::TableCell::Text(TextValue::NotRecorded(_), _)), "a priority the game holds no name for is not recorded");
    assert_eq!(model.rows().info(3).parent.as_ref().map(RowKey::as_str), Some("obsolete"));
    assert!(model.spec().warnings.iter().any(|w| w.contains("1 template")), "{:?}", model.spec().warnings);
    let labels = |row: usize| model.rows().info(row).tips.iter().map(|t| t.label.to_string()).collect::<Vec<_>>();
    assert_eq!(labels(1), ["Line Battalions", "Support Companies", "Locked", "Recruits Regardless Of Manpower", "Accepts New Equipment", "Accepts Foreign Equipment", "Manpower"], "a template's hover lists its units and settings");
    assert_eq!(labels(3).last().map(String::as_str), Some("Obsolete Since"), "an obsolete template's hover names when it was marked");
    let owner = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR")))), ("countFor".to_owned(), OptionValue::Choice(Arc::from("owner")))]).unwrap();
    assert_eq!(view.sources(&owner).unwrap()[0], instance(&crate::templates::TEMPLATES), "expeditionary forces count for the sending country when the option says so");
    assert_eq!(view.sources(&chosen(view, "KRR")).unwrap()[0], host_templates(), "and for the commanding country by default");
    let other = program(view)(&chosen(view, "MNN"), h1, &h1.population, &views::Beside::NONE, 1).unwrap();
    let rows: Vec<&str> = (0..other.len()).map(|row| other.rows().key(row).as_str()).collect();
    assert_eq!(rows, ["status-unknown", "502", "obsolete", "506"], "a template whose settings were not read sits under a row that says so, apart from the obsolete ones");
}

fn host_templates() -> Instance {
    crate::templates::TEMPLATES.instance(crate::templates::TEMPLATES.params([("count", "host")]).unwrap())
}

fn design_handle(id: u32) -> u64 {
    (u64::from(id) << 32) | u64::from(replay_data::rows::COMBAT_LOG_VARIANT_TYPE)
}

fn fixed(units: i64) -> Value {
    Value::known(Fixed::from_i64(units, 5).unwrap())
}

const NO_TYPES: u32 = 5;
const NO_DESIGNS: u32 = 6;

struct LandDefs;

impl DefinitionSource for LandDefs {
    fn equipment_stat(&self, index: u32) -> Result<Option<definitions::EquipmentStat>, String> {
        let label = crate::template_stats::stat_labels().find_map(|(id, label)| (id == index as usize).then_some(label));
        Ok(label.map(|label| definitions::EquipmentStat { keyword: label.to_owned(), label_key: label.to_owned(), higher_is_better: false }))
    }

    fn define_fixed5(&self, _: &str, _: &str) -> Result<i64, String> {
        Ok(0)
    }

    fn unit_category_mask(&self, _: &str) -> Result<Option<u64>, String> {
        Ok(Some(1))
    }

    fn idea(&self, _: &str) -> Result<Option<definitions::Idea>, String> {
        Ok(None)
    }

    fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn decision(&self, _: &str) -> Result<Option<definitions::Decision>, String> {
        Ok(None)
    }

    fn focus(&self, _: &str) -> Result<Option<definitions::Focus>, String> {
        Ok(None)
    }

    fn faction_template(&self, _: &str, _: &mut definitions::TokenOf<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn faction_goal(&self, _: &str, _: &mut definitions::TokenOf<'_>) -> Result<Option<definitions::Goal>, String> {
        Ok(None)
    }

    fn leader_trait(&self, _: u32) -> Result<Option<definitions::LeaderTrait>, String> {
        Ok(None)
    }

    fn operation(&self, _: &str) -> Result<Option<definitions::Operation>, String> {
        Ok(None)
    }

    fn sub_unit(&self, token: &str) -> Result<Option<definitions::SubUnit>, String> {
        Ok((token == "zq_inf").then(|| definitions::SubUnit {
            group: Some("zq_line".to_owned()),
            order: 0,
            naval: Ok(false),
            naval_order: None,
            requirements: vec![("zq_rifle_kit".to_owned(), 10_000_000)],
            role: Err("Not a test fact".to_owned()),
        }))
    }

    fn equipment_rank(&self, query: &definitions::EquipmentRankQuery<'_>) -> Result<Option<definitions::EquipmentRank>, String> {
        Ok((query.equipment == "zq_rifle_1").then(|| definitions::EquipmentRank { depth: 1, modular: false, plane: false, failures: Vec::new() }))
    }

    fn equipment_archetype(&self, token: &str) -> Result<Option<String>, String> {
        Ok(match token {
            "zq_rifle_1" | "zq_rifle_kit" => Some("zq_rifle_kit".to_owned()),
            _ => None,
        })
    }

    fn equipment_type_icon(&self, archetype: &str, tag: Option<&str>) -> Result<Option<String>, String> {
        Ok(match (archetype, tag) {
            ("zq_rifle_kit", Some("KRR")) => Some("GFX_KRR_zq_rifle_kit_medium".to_owned()),
            ("zq_rifle_kit", _) => Some("GFX_zq_rifle_kit_medium".to_owned()),
            _ => None,
        })
    }

    fn gui_button_tooltip(&self, window: &str, button: &str) -> Result<Option<String>, String> {
        if window != "military_deployment_conveyor_view" {
            return Err(format!("No interface window {window}"));
        }
        Ok(match button {
            "low_prio" => Some("ZZ_PRIO_LOW".to_owned()),
            "medium_prio" => Some("ZZ_PRIO_MED".to_owned()),
            "high_prio" => Some("ZZ_PRIO_HIGH".to_owned()),
            _ => return Err(format!("{window} has no {button} button")),
        })
    }

    fn division_name_group(&self, group: &[u8], order: i32, _ordered: bool) -> Result<String, String> {
        match group {
            b"ZZ_INF" => Ok(if order == 1 { "1st Zorr Foot".to_owned() } else { format!("{order}th Zorr Foot") }),
            other => Err(format!("Unknown division name group {}", String::from_utf8_lossy(other))),
        }
    }

    fn digest(&self, _: &mut definitions::Hasher) {}
}

fn equipment_names() -> Names {
    let mut names = names();
    names.insert("zq_rifle_kit", "Zeqq rifle kit");
    names.insert("zq_field_gun", "Zeqq field gun");
    names.insert("ZZ_PRIO_LOW", "Low queue");
    names.insert("ZZ_PRIO_MED", "Medium queue");
    names.insert("ZZ_PRIO_HIGH", "High queue");
    names
}

fn by_template(slot: u32, side: u8, template: u64, unknown: i64, needed: Option<i64>, held: i64, need_missing: &str) -> DivisionEquipmentTemplateRow {
    DivisionEquipmentTemplateRow {
        slot,
        side,
        template,
        divisions: Recorded::Value(4),
        unknown: Recorded::Value(unknown),
        types_short: Recorded::Value(1),
        manpower: Recorded::Value(9_000),
        required: Recorded::Value(10_000),
        hp: Recorded::Value(3_000_000),
        hp_max: Recorded::Value(4_000_000),
        needed: needed.map_or(Recorded::NotRecorded, Recorded::Value),
        held: Recorded::Value(held),
        need_missing: need_missing.as_bytes().to_vec(),
        ..Default::default()
    }
}

#[expect(clippy::too_many_arguments, reason = "a fixture row names each recorded figure")]
fn by_type(slot: u32, side: u8, archetype: Option<u32>, held: i64, needed: Option<i64>, filled: i64, missing: i64, short: i64) -> replay_data::rows::DivisionEquipmentTypeRow {
    replay_data::rows::DivisionEquipmentTypeRow {
        slot,
        side,
        archetype,
        held: Recorded::Value(held),
        needed: needed.map_or(Recorded::NotRecorded, Recorded::Value),
        filled: Recorded::Value(filled),
        missing: Recorded::Value(missing),
        short: Recorded::Value(short),
        stock: Recorded::NotRecorded,
    }
}

fn equipment_campaign() -> Campaign {
    use replay_data::rows::{CountryAppearanceRow, DivisionEquipmentDesignRow, VariantDefinitionRow};
    const OWNER: u8 = DivisionEquipmentCountRow::OWNER;
    const HOST: u8 = DivisionEquipmentCountRow::HOST;
    let recording = recording(1, |s, h| {
        holders!(s);
        snapshot(s, TableId::LexicalTokens, &[literal(7, "zq_rifle_kit"), literal(8, "zq_field_gun")]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..Default::default() }, CountryAppearanceRow { country: MNN, ..Default::default() }]);
        let variant = |id: u32, name: &str| VariantDefinitionRow { id: design_handle(id), equipment_token: 7, creator_link: KRR, display_name: name.as_bytes().to_vec(), ..Default::default() };
        snapshot(s, TableId::VariantDefinitions, &[variant(1001, "Zarvel"), variant(1002, "Quillet")]);
        let count = |slot: u32, side: u8, unknown: i64, unresolved: i64| DivisionEquipmentCountRow { slot, side, unknown: Recorded::Value(unknown), unresolved, ..Default::default() };
        let stocked = DivisionEquipmentCountRow { stock_hour: Some(1), ..count(0, OWNER, if h >= 3 { 2 } else { 0 }, 0) };
        snapshot(s, TableId::DivisionEquipmentCounts, &[stocked, count(0, HOST, 0, 0), count(1, OWNER, 0, 1), count(5, OWNER, 0, 0)]);
        if h != NO_TYPES {
            snapshot(
                s,
                TableId::DivisionEquipmentByType,
                &[
                    by_type(0, OWNER, None, 50_000_000, None, 0, 0, 0),
                    replay_data::rows::DivisionEquipmentTypeRow { stock: Recorded::Value(500_000_000), ..by_type(0, OWNER, Some(7), 1_234_500_000, Some(1_500_000_000), 1_200_000_000, 299_950_000, 4) },
                    by_type(0, OWNER, Some(8), 1_000_000, Some(0), 0, 0, 0),
                    by_type(0, HOST, Some(7), 7_700_000, Some(7_700_000), 7_700_000, 0, 0),
                    by_type(1, OWNER, Some(7), 100_000_000, Some(200_000_000), 100_000_000, 100_000_000, 1),
                    by_type(5, OWNER, Some(7), 100_000, Some(100_000), 100_000, 0, 0),
                ],
            );
        }
        if h != NO_DESIGNS {
            let design = |archetype: Option<u32>, variant: Option<u32>, held: i64| DivisionEquipmentDesignRow { slot: 0, side: OWNER, archetype, variant, held: Recorded::Value(held) };
            snapshot(s, TableId::DivisionEquipmentByDesign, &[design(None, None, 50_000_000), design(Some(7), Some(1001), 1_000_000_000), design(Some(7), Some(1002), 234_500_000)]);
        }
        let named = |template: u64, owner: u32, name: &str, key: Option<&str>| DivisionTemplateRow { template, owner, name: name.as_bytes().to_vec(), name_key: key.map_or(Recorded::NotRecorded, |k| Recorded::Value(k.as_bytes().to_vec())), ..Default::default() };
        snapshot(s, TableId::DivisionTemplates, &[named(500, KRR, "Zed Rifles", None), named(501, KRR, "", Some("ZZ_TPL_LINE")), named(502, MNN, "", Some("ZZ_TPL_LINE"))]);
        snapshot(s, TableId::DivisionTemplateIcons, &[icon(500, TemplateGrids::default(), None)]);
        let rows = [
            by_template(0, OWNER, 500, 0, Some(1_000_000), 750_000, ""),
            by_template(0, OWNER, 501, 1, Some(2_000_000), 500_000, ""),
            by_template(0, HOST, 500, 0, Some(1), 1, ""),
            by_template(1, OWNER, 502, 0, None, 0, "Zq need unknown"),
            by_template(5, OWNER, 500, 0, Some(1), 1, ""),
        ];
        snapshot(s, TableId::DivisionEquipmentByTemplate, &rows);
    });
    Campaign {
        facts: Facts { names: Arc::new(equipment_names()), definitions: Arc::new(Definitions::with_source(Arc::new(LandDefs))), ..Facts::default() },
        recording,
        stretches: vec![(0, 0, 6), (0, 9, 12)],
        span: Span::new(0, 12).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn division_equipment_lists_each_type_the_divisions_hold_or_need_with_its_designs_beneath() {
    let by_hour = states(&equipment_campaign(), &crate::equipment::DATASET);
    let h1 = &by_hour[&1];
    let keys: Vec<&str> = h1.table.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["s0/unclassified", "s0/unclassified/vnone", "s0/t7", "s0/t7/v1001", "s0/t7/v1002", "s0/t8", "s1/t7"], "owner-side rows only, each design under its type");
    assert_eq!(text(cell(h1, "s0/t7", "name")).as_deref(), Some("Zeqq rifle kit"));
    assert_eq!(text(cell(h1, "s0/t7", "country")).as_deref(), Some("KRR"));
    assert!(matches!(cell(h1, "s0/t7", "art"), Cell::Art(art) if &*art.handle == "equipment/1/sprite/GFX_KRR_zq_rifle_kit_medium"), "country-specific equipment type icon: {:?}", cell(h1, "s0/t7", "art"));
    assert!(matches!(cell(h1, "s1/t7", "art"), Cell::Art(art) if &*art.handle == "equipment/1/sprite/GFX_zq_rifle_kit_medium"), "generic equipment type icon fallback: {:?}", cell(h1, "s1/t7", "art"));
    assert!(matches!(cell(h1, "s0/t8", "art"), Cell::Art(art) if art.handle.starts_with("equipment/1/unresolved/")), "absent equipment type icon carries a named unresolved handle: {:?}", cell(h1, "s0/t8", "art"));
    assert_eq!(cell(h1, "s0/unclassified", "art"), &Cell::Empty);
    assert_eq!(value(cell(h1, "s0/t7", "held")), &whole(12_345), "whole items, the fraction cut off");
    assert_eq!(value(cell(h1, "s0/t7", "needed")), &whole(15_000));
    assert_eq!(value(cell(h1, "s0/t7", "missing")), &whole(3_000), "a shortfall of 2,999.5 items takes 3,000 to fill: rounded up, so it reconciles with the whole items held");
    assert_eq!(value(cell(h1, "s0/t7", "fill")), &fixed(8_000_000), "filled over needed, in points");
    assert_eq!(value(cell(h1, "s0/t7", "short")), &whole(4));
    assert_eq!((value(cell(h1, "s0/t7", "stock")), value(cell(h1, "s0/t7", "stock-hour"))), (&whole(5_000), &whole(1)), "the type's stockpile in whole items and the hour it was read");
    assert_eq!(value(cell(h1, "s0/t7", "unknown")), &Value::Zero, "no division's equipment went unread");
    assert!(matches!(value(cell(h1, "s0/t7/v1001", "stock")), Value::NotApplicable(_)), "a design's row leaves the stockpile to its type");
    assert_eq!(text(cell(h1, "s0/t7/v1001", "name")).as_deref(), Some("Zarvel"));
    assert_eq!(text(cell(h1, "s0/t7/v1001", "parent")).as_deref(), Some("s0/t7"));
    assert!(matches!(cell(h1, "s0/t7/v1001", "art"), Cell::Art(_)));
    assert_eq!(value(cell(h1, "s0/t7/v1002", "held")), &whole(2_345));
    assert_eq!(text(cell(h1, "s0/unclassified", "name")).as_deref(), Some("Unclassified Equipment"));
    assert!(why(cell(h1, "s0/unclassified", "needed")).contains("Need not recorded"), "an unrecorded need is missing, never zero");
    assert!(why(cell(h1, "s0/unclassified", "short")).contains("Need not recorded"));
    assert!(why(cell(h1, "s0/unclassified/vnone", "name")).contains("names no equipment design"));
    assert!(matches!(value(cell(h1, "s0/t8", "fill")), Value::NotApplicable(_)), "a type nothing needs has no fill");
    assert!(matches!(value(cell(h1, "s1/t7", "needed")), Value::Partial { reason, .. } if reason.as_str() == crate::equipment::UNRESOLVED), "a division without a country link makes the need a partial figure");
    assert_eq!(h1.population.unplaced, 1, "a country no slot holds is counted as not placed");
    let h3 = &by_hour[&3];
    assert!(matches!(value(cell(h3, "s0/t7", "needed")), Value::Partial { reason, .. } if reason.as_str() == "2 divisions not recorded"));
    assert_eq!(value(cell(h3, "s0/t7", "unknown")), &whole(2), "and the type's row counts the divisions whose equipment went unread");
    assert!(matches!(value(cell(h3, "s0/t7", "fill")), Value::Partial { .. }));
    assert_eq!(value(cell(h3, "s0/t7", "held")), &whole(12_345), "holdings stay whole while some divisions are not compared");
    assert!(by_hour[&(NO_TYPES as i32)].missing.as_deref().is_some_and(|why| why.contains("Division equipment was")));
    let h6 = &by_hour[&(NO_DESIGNS as i32)];
    assert!(why(cell(h6, "s0/t7", "designs")).contains("Designs held were"), "designs not recorded are named on the type's row");
    assert!(row(h6, "s0/t7/v1001").is_none());
    assert!(by_hour[&7].missing.is_some(), "an hour without a session is refused");
    assert_eq!(value(cell(&by_hour[&9], "s0/t7", "held")), &whole(12_345), "a new stretch lists the equipment again");
}

#[test]
fn template_equipment_lists_each_template_with_its_manpower_strength_and_equipment_fill() {
    let by_hour = states(&equipment_campaign(), &crate::template_equipment::DATASET);
    let h1 = &by_hour[&1];
    let keys: Vec<&str> = h1.table.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["s0/500", "s0/501", "s1/502"]);
    assert_eq!(text(cell(h1, "s0/500", "name")).as_deref(), Some("Zed Rifles"));
    assert_eq!(text(cell(h1, "s0/501", "name")).as_deref(), Some("Korr Line"));
    assert_eq!(text(cell(h1, "s1/502", "name")).as_deref(), Some("Plain Line"));
    assert!(matches!(cell(h1, "s0/500", "counter"), Cell::Art(_)));
    assert_eq!(value(cell(h1, "s0/500", "divisions")), &whole(4));
    assert_eq!(value(cell(h1, "s0/500", "manpower")), &fixed(9_000_000));
    assert_eq!(value(cell(h1, "s0/500", "strength")), &fixed(7_500_000));
    assert_eq!(value(cell(h1, "s0/500", "fill")), &fixed(7_500_000));
    assert_eq!(value(cell(h1, "s0/500", "short")), &whole(1));
    assert_eq!((value(cell(h1, "s0/500", "unknown")), value(cell(h1, "s0/501", "unknown"))), (&Value::Zero, &whole(1)), "each template counts its divisions whose equipment went unread");
    assert!(matches!(value(cell(h1, "s0/501", "fill")), Value::Partial { value, reason, .. } if *value == Fixed::from_i64(2_500_000, 5).unwrap() && reason.as_str() == "1 division not recorded"));
    assert_eq!(why(cell(h1, "s1/502", "fill")), "Zq need unknown", "the recorded reason a need is unknown names the missing fill");
    assert!(matches!(value(cell(h1, "s1/502", "divisions")), Value::Partial { reason, .. } if reason.as_str() == crate::equipment::UNRESOLVED));
    assert_eq!(h1.population.unplaced, 1);
    assert!(by_hour[&7].missing.is_some());
}

#[test]
fn the_division_equipment_widget_has_two_views_that_show_the_chosen_countrys_tables() {
    let campaign = equipment_campaign();
    let types = states(&campaign, &crate::equipment::DATASET);
    let templates = states(&campaign, &crate::template_equipment::DATASET);
    let (equipment, template) = (&crate::equipment_view::EQUIPMENT, &crate::equipment_view::TEMPLATE);
    assert_eq!((equipment.kind, equipment.view, equipment.title, equipment.label), ("division-equipment", "equipment", "Division Equipment", "By Equipment"));
    assert_eq!((template.kind, template.view, template.title, template.label), ("division-equipment", "template", "Division Equipment", "By Template"));
    let h1 = &types[&1];
    let model = program(equipment)(&chosen(equipment, "KRR"), h1, &h1.population, &views::Beside::NONE, 1).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(keys[1..], ["type", "held", "needed", "missing", "fill", "short"]);
    assert_eq!(&*model.columns()[model.column("missing").unwrap()].label, "Short");
    assert_eq!(model.len(), 6, "only the chosen country's rows");
    let missing = model.column("missing").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(missing).unwrap(), widget_data::Direction::Descending)), "the largest shortfall first");
    let row = (0..model.len()).find(|&r| model.rows().key(r).as_str() == "s0/t7").unwrap();
    let who_col = model.column("type").unwrap();
    assert!(matches!(model.rows().cell(row, who_col), widget_models::table::TableCell::Who(who) if who.art.as_ref().is_some_and(|art| &*art.handle == "equipment/1/sprite/GFX_KRR_zq_rifle_kit_medium")));
    assert!(matches!(model.rows().cell(row, missing), widget_models::table::TableCell::Figure(f) if f.value == whole(3_000) && f.alert), "a shortfall reads as the count short, marked");
    let design = (0..model.len()).find(|&r| model.rows().key(r).as_str() == "s0/t7/v1001").unwrap();
    assert_eq!(model.rows().info(design).parent.as_ref().map(RowKey::as_str), Some("s0/t7"));
    let labels = |model: &widget_models::table::TableModel, key: &str| {
        let at = (0..model.len()).find(|&r| model.rows().key(r).as_str() == key).unwrap();
        model.rows().info(at).tips.iter().map(|t| t.label.to_string()).collect::<Vec<_>>()
    };
    let rifle = labels(&model, "s0/t7");
    assert_eq!(rifle[..2], ["Zarvel", "Quillet"], "the type's hover lists the designs its divisions hold");
    assert!(rifle.len() == 3 && rifle[2].starts_with("In stockpile ("), "and its dated stockpile: {rifle:?}");
    assert!(labels(&model, "s0/t8").is_empty(), "a type with nothing unread, no designs and no stockpile has no extra hover");
    let h1 = &templates[&1];
    let model = program(template)(&chosen(template, "KRR"), h1, &h1.population, &views::Beside::NONE, 1).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(keys[1..], ["template", "divisions", "manpower", "strength", "fill", "short"]);
    assert_eq!(model.len(), 2);
    let fill = model.column("fill").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(fill).unwrap(), widget_data::Direction::Ascending)), "the emptiest template first");
    assert!(labels(&model, "s0/501").is_empty() && labels(&model, "s0/500").is_empty(), "a template never counts its divisions whose equipment went unread");
}

const NO_MANPOWER: u32 = 4;
const NO_LINES: u32 = 5;
const GRADUATED: u32 = 3;

fn training_campaign() -> Campaign {
    use replay_data::rows::{DeploymentConveyorRow, DeploymentLineRow, DeploymentManpowerRow, ProvinceNameRow, ProvinceRow, StateRow};
    let recording = recording(1, |s, h| {
        holders!(s);
        snapshot(s, TableId::Provinces, &[ProvinceRow { id: 10, ..ProvinceRow::default() }]);
        snapshot(s, TableId::ProvinceNames, &[ProvinceNameRow { province: 10, name: if h < 2 { b"Vorn Crossing".to_vec() } else { b"Vorn Gate".to_vec() } }]);
        snapshot::<StateRow>(s, TableId::States, &[]);
        snapshot(s, TableId::LexicalTokens, &[literal(7, "zq_inf"), literal(20, "zq_rifle_1")]);
        snapshot(
            s,
            TableId::VariantDefinitions,
            &[VariantDefinitionRow { id: design_handle(1001), equipment_token: 20, creator_link: KRR, display_name: b"Zarvel".to_vec(), ..Default::default() }],
        );
        let named = |template: u64, owner: u32, name: &str, key: Option<&str>| DivisionTemplateRow { template, owner, name: name.as_bytes().to_vec(), name_key: key.map_or(Recorded::NotRecorded, |k| Recorded::Value(k.as_bytes().to_vec())), ..Default::default() };
        snapshot(s, TableId::DivisionTemplates, &[named(500, KRR, "Zed Rifles", None), named(501, MNN, "", Some("ZZ_TPL_LINE"))]);
        let mut icon500 = icon(500, TemplateGrids::default(), Some(TemplateSettings { names_group: Some(b"ZZ_INF".to_vec()), ..Default::default() }));
        icon500.subunits = vec![unit(7, 2)];
        snapshot(s, TableId::DivisionTemplateIcons, &[icon500]);
        let order = |handle: u64, country: u32, template: u64, ordinal: u32, priority: u32| DeploymentConveyorRow { handle, country, template, ordinal, amount: 1, priority, ..Default::default() };
        let endless = DeploymentConveyorRow { amount: -1, closed: 1, exile_country: Some(MNN), ..order(9002, SECOND_LINK, 501, 0, 0) };
        snapshot(s, TableId::DeploymentConveyors, &[DeploymentConveyorRow { location: 10, ..order(9001, KRR, 500, 1, 2) }, endless, order(9003, MNN, 501, 0, 1), order(9004, 999, 500, 2, 1)]);
        if h != NO_LINES {
            let line = |handle: u64, conveyor: u64, ordinal: u32, training: i64, max: i64, name: &[u8], scripted: u8| DeploymentLineRow {
                handle,
                conveyor,
                ordinal,
                training_raw: training,
                max_training_raw: max,
                custom_name: name.to_vec(),
                custom_flag_b: scripted,
                ..Default::default()
            };
            let mut lines = vec![line(2, 9001, 1, 100_000, 100_000, b"Iron Wolves", 0), line(3, 9002, 0, 30_000, 0, b"2nd Menn Line", 1)];
            if h < GRADUATED {
                let mut generated = line(1, 9001, 0, 50_000, 100_000, b"", 0);
                generated.name_order = 1;
                generated.custom_flag_a = 1;
                lines.push(generated);
            }
            snapshot(s, TableId::DeploymentLines, &lines);
        }
        if h != NO_MANPOWER {
            let men = |line: u64, side: u8, ordinal: u32, amount: i32| DeploymentManpowerRow { line, side, ordinal, source_country: KRR, amount };
            snapshot(s, TableId::DeploymentManpower, &[men(1, 0, 0, 400), men(1, 0, 1, 100), men(1, 1, 0, 500), men(2, 0, 0, 1_000)]);
            let eq = |line: u64, ordinal: u32, amount_raw: i64| DeploymentEquipmentRow { line, ordinal, variant_handle: design_handle(1001), amount_raw };
            snapshot(s, TableId::DeploymentEquipment, &[eq(1, 0, 10_000_000), eq(2, 0, 25_000_000)]);
        }
    });
    Campaign {
        facts: Facts { names: Arc::new(equipment_names()), definitions: Arc::new(Definitions::with_source(Arc::new(LandDefs))), ..Facts::default() },
        recording,
        stretches: vec![(0, 0, 6), (0, 9, 12)],
        span: Span::new(0, 12).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn the_training_queue_lists_each_order_with_the_divisions_training_under_it() {
    let by_hour = states(&training_campaign(), &crate::training::DATASET);
    let h1 = &by_hour[&1];
    assert_eq!(text(cell(h1, "o9001", "name")).as_deref(), Some("Zed Rifles"), "an order is named by its template");
    assert!(matches!(cell(h1, "o9001", "counter"), Cell::Art(_)));
    assert_eq!(text(cell(h1, "o9001", "priority")).as_deref(), Some("High queue"));
    assert_eq!(text(cell(h1, "o9002", "priority")).as_deref(), Some("Low queue"));
    assert_eq!(text(cell(h1, "o9003", "priority")).as_deref(), Some("Medium queue"));
    assert_eq!(text(cell(h1, "o9002", "name")).as_deref(), Some("Korr Line"), "through its country link, by the country's own key");
    assert_eq!(text(cell(h1, "o9003", "name")).as_deref(), Some("Plain Line"));
    assert_eq!(text(cell(h1, "o9003", "country")).as_deref(), Some("MNN"));
    assert_eq!(value(cell(h1, "o9001", "divisions")), &whole(2));
    assert_eq!(value(cell(h1, "o9003", "divisions")), &Value::Zero);
    assert!(matches!(value(cell(h1, "o9001", "training")), Value::NotApplicable(_)));
    assert!(matches!(value(cell(h1, "o9001", "equipment")), Value::NotApplicable(_)));
    assert_eq!(value(cell(h1, "o9001", "manpower")), &whole(1_500), "an order's manpower is its divisions' added");
    assert_eq!(value(cell(h1, "o9001", "needed")), &whole(500));
    assert_eq!(value(cell(h1, "o9001", "ordinal")), &whole(1));
    assert_eq!((value(cell(h1, "o9001", "waves")), value(cell(h1, "o9001", "closed"))), (&whole(1), &Value::Zero), "an order's remaining waves and whether it is closed, as recorded");
    assert!(matches!(cell(h1, "o9001", "exile"), Cell::Empty), "an order for no government in exile names none");
    assert_eq!((value(cell(h1, "o9002", "waves")), value(cell(h1, "o9002", "closed"))), (&whole(-1), &whole(1)), "a repeating order keeps its recorded negative amount");
    assert_eq!(text(cell(h1, "o9002", "exile")).as_deref(), Some("MNN"), "the government in exile is named by its country's tag");
    assert_eq!(text(cell(h1, "o9001", "location")).as_deref(), Some("Vorn Crossing"), "an order names the province it deploys to as the game names it");
    assert_eq!(text(cell(&by_hour[&2], "o9001", "location")).as_deref(), Some("Vorn Gate"), "a rename reaches the order with nothing else changed");
    assert!(
        matches!(cell(h1, "o9002", "location"), Cell::Text(TextValue::NotApplicable(why)) if why.as_str() == crate::training::NO_LOCATION),
        "an order the game holds no deployment province for says so, never a missing location: {:?}",
        cell(h1, "o9002", "location")
    );
    assert!(matches!(cell(h1, "o9001/l1", "location"), Cell::Text(TextValue::NotApplicable(_))));
    assert_eq!(text(cell(h1, "o9001/l1", "parent")).as_deref(), Some("o9001"));
    assert_eq!(text(cell(h1, "o9001/l1", "name")).as_deref(), Some("1st Zorr Foot"), "a generated division name is resolved from its template's name group");
    assert_eq!(text(cell(h1, "o9001/l2", "name")).as_deref(), Some("Iron Wolves"), "a division's own name is shown");
    assert_eq!(text(cell(h1, "o9002/l3", "name")).as_deref(), Some("2nd Menn Line"), "a generated name the game keeps as its override shows while its template has no name group");
    assert!(matches!(cell(h1, "o9002/l3", "name"), Cell::Text(TextValue::Known(_))), "the kept generated name is the game's own text");
    let regenerated = crate::training::division_name(b"9th Zorr Foot", true, Ok(Some(b"ZZ_INF")), 1, true, 0, &Definitions::with_source(Arc::new(LandDefs)));
    assert_eq!(regenerated, TextValue::Known(widget_data::Text::new("1st Zorr Foot").unwrap()), "a kept generated name is generated again while its template's name group resolves");
    let fallback = crate::training::division_name(b"", false, Ok(None), 1, true, 0, &Definitions::with_source(Arc::new(LandDefs)));
    assert!(matches!(fallback, TextValue::Partial { text, reason, .. } if text.as_str() == "Division 1 in training" && reason.as_str().contains("name group")));
    assert_eq!(value(cell(h1, "o9001/l1", "training")), &fixed(5_000_000), "training over its maximum, in points");
    assert_eq!(value(cell(h1, "o9001/l2", "training")), &fixed(10_000_000));
    assert!(
        matches!(value(cell(h1, "o9002/l3", "training")), Value::NotApplicable(why) if why.as_str() == crate::training::ZERO_MAXIMUM),
        "a division whose recorded maximum training is zero has no share of it, never a missing one: {:?}",
        value(cell(h1, "o9002/l3", "training"))
    );
    assert_eq!(value(cell(h1, "o9001/l1", "equipment")), &fixed(5_000_000), "100 rifles held out of 200 needed is 50%");
    assert_eq!(value(cell(h1, "o9001/l2", "equipment")), &fixed(10_000_000), "surplus rifles cap at template need (100%)");
    assert!(why(cell(h1, "o9002/l3", "equipment")).contains("composition was not recorded"), "missing template icons refuse equipment fill by name");
    let kit = "o9001/l1/ezq_rifle_kit";
    assert_eq!(text(cell(h1, kit, "parent")).as_deref(), Some("o9001/l1"), "each equipment type the template needs is a row under its division");
    assert_eq!(text(cell(h1, kit, "name")).as_deref(), Some("Zeqq rifle kit"));
    assert_eq!((value(cell(h1, kit, "held")), value(cell(h1, kit, "need"))), (&fixed(10_000_000), &fixed(20_000_000)), "100 rifles held of the 200 the template needs");
    assert_eq!(value(cell(h1, "o9001/l2/ezq_rifle_kit", "held")), &fixed(25_000_000), "held as recorded, past the need");
    assert!(matches!(value(cell(h1, "o9001/l1", "held")), Value::NotApplicable(_)));
    assert!(row(h1, "o9002/l3/ezq_rifle_kit").is_none(), "a template whose composition was not recorded lists no needs");
    assert!(matches!(cell(h1, "o9001/l1", "priority"), Cell::Text(TextValue::NotApplicable(_))));
    assert_eq!(value(cell(h1, "o9001/l1", "manpower")), &whole(500), "a division's available entries are added");
    assert_eq!(value(cell(h1, "o9001/l1", "needed")), &whole(500));
    assert!(row(h1, "o9004").is_none());
    assert_eq!(h1.population.unplaced, 1, "an order whose country has no link is counted as not placed");
    let h3 = &by_hour[&(GRADUATED as i32)];
    assert!(row(h3, "o9001/l1").is_none(), "a division that leaves the queue leaves the table");
    assert_eq!(value(cell(h3, "o9001", "divisions")), &whole(1));
    assert_eq!(value(cell(h3, "o9001", "manpower")), &whole(1_000));
    let h4 = &by_hour[&(NO_MANPOWER as i32)];
    assert!(why(cell(h4, "o9001/l2/ezq_rifle_kit", "held")).contains("not read in full"), "held equipment not recorded is missing beside the recorded need");
    assert_eq!(value(cell(h4, "o9001/l2/ezq_rifle_kit", "need")), &fixed(20_000_000));
    assert!(why(cell(h4, "o9001/l2", "manpower")).contains("not read in full"), "manpower not recorded is missing, never zero");
    assert!(why(cell(h4, "o9001", "manpower")).contains("manpower was not read whole"));
    assert!(why(cell(h4, "o9001/l2", "equipment")).contains("not read in full"), "equipment not recorded is missing, never zero");
    assert!(by_hour[&(NO_LINES as i32)].missing.as_deref().is_some_and(|why| why.contains("training queue")), "an hour without the lines is refused, naming them");
    assert!(by_hour[&7].missing.is_some());
    assert_eq!(value(cell(&by_hour[&9], "o9001", "divisions")), &whole(1), "a new stretch lists the queue again");
}

#[test]
fn the_training_queue_table_shows_each_order_with_its_divisions_beneath() {
    let by_hour = states(&training_campaign(), &crate::training::DATASET);
    let h1 = &by_hour[&1];
    let view = &crate::training_view::TABLE;
    assert_eq!((view.kind, view.view, view.title, view.label), ("training-queue", "default", "Training Queue", "Table"));
    let model = program(view)(&chosen(view, "KRR"), h1, &h1.population, &views::Beside::NONE, 1).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(keys[1..], ["division", "training", "equipment", "manpower", "priority"]);
    let priority_look = &model.spec().looks[model.column("priority").unwrap()];
    assert!(priority_look.hidden, "the priority is offered as a column but hidden by default, as the old table kept it in the row's hover");
    let tips = |row: usize| model.rows().info(row).tips.iter().map(|t| (t.label.to_string(), t.figure.clone())).collect::<Vec<_>>();
    let endless = tips(0);
    let labels: Vec<&str> = endless.iter().map(|(l, _)| l.as_str()).collect();
    assert_eq!(labels, ["Parallel divisions in training", "Serial waves remaining", "Location", "Equipment priority", "Government in exile", "Closed"], "an order's hover reads its divisions, waves, location, priority, exile and closed state");
    assert!(matches!(&endless[1].1, widget_models::table::TipFigure::Text(TextValue::Known(t)) if t.as_str() == "Continuous"), "a repeating order trains continuously: {:?}", endless[1].1);
    assert_eq!(tips(2).len(), 4, "an open order for no exile names neither");
    assert!(matches!(&tips(2)[2], (label, widget_models::table::TipFigure::Text(TextValue::Known(t))) if label == "Location" && t.as_str() == "Vorn Crossing"));
    let division = tips(3);
    assert_eq!(division.len(), 1, "a division's row carries no order details, only its equipment needs");
    assert!(matches!(&division[0], (label, widget_models::table::TipFigure::Text(TextValue::Known(t))) if label == "Zeqq rifle kit" && t.as_str() == "100 / 200"), "held out of needed, by type: {division:?}");
    let rows: Vec<&str> = (0..model.len()).map(|row| model.rows().key(row).as_str()).collect();
    assert_eq!(rows[0], "o9002", "orders in queue order");
    assert_eq!(rows.iter().filter(|key| key.starts_with("o9001/")).count(), 2, "each order with its divisions beneath");
    let training_of = |key: &str| match model.rows().cell(model.rows().position(&RowKey::from(key)).unwrap(), model.column("training").unwrap()) {
        widget_models::table::TableCell::Figure(f) => f.value.measured(),
        other => panic!("training is a figure: {other:?}"),
    };
    let under: Vec<_> = rows.iter().filter(|key| key.starts_with("o9001/")).map(|key| training_of(key)).collect();
    assert!(under.windows(2).all(|pair| pair[0] <= pair[1]), "an order's divisions lead with the least trained: {under:?}");
    assert!(model.rows().info(0).open, "the first order is open");
    assert_eq!(model.spec().end_note.as_deref(), Some("3 Divisions"), "the foot counts the divisions, not the orders that group them");
    assert_eq!(model.spec().bars, widget_models::table::BarsMode::All, "equipment draws its bar as training does");
    assert_eq!(model.rows().info(3).parent.as_ref().map(RowKey::as_str), Some("o9001"));
    let training = model.column("training").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(training).unwrap(), widget_data::Direction::Ascending)), "the divisions furthest from ready lead");
    let note = |row: usize| match model.rows().cell(row, model.column("division").unwrap()) {
        widget_models::table::TableCell::Who(who) => who.note.as_ref().map(|n| n.as_str().to_owned()),
        other => panic!("a division is named: {other:?}"),
    };
    assert!(note(2).is_some_and(|n| n.contains(" Divisions \u{b7} ") || n.contains(" Division \u{b7} ")), "an order's row says how many divisions it trains and how far their training has come: {:?}", note(2));
    let equipment = model.column("equipment").unwrap();
    assert!(matches!(model.rows().cell(3, equipment), widget_models::table::TableCell::Figure(f) if f.value == fixed(5_000_000)));
    let manpower = model.column("manpower").unwrap();
    assert!(matches!(model.rows().cell(3, manpower), widget_models::table::TableCell::Figure(f) if f.value == whole(500) && f.of == Some(whole(500))), "manpower shows what a division holds out of what it needs");
    let priority = model.column("priority").unwrap();
    assert!(matches!(model.rows().cell(2, priority), widget_models::table::TableCell::Text(TextValue::Known(t), _) if t.as_str() == "High queue"));
}

#[test]
fn the_training_queue_is_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Chain(&crate::training::DATASET);
    let instance = instance(&crate::training::TRAINING_QUEUE);
    let campaign = training_campaign();
    dataset_fixtures::shapes::property(&campaign, registration, &instance, 16).unwrap();
}

fn designed_campaign(rows: &DesignedRows) -> Campaign {
    let rows = rows.clone();
    let recording = recording(1, move |s, _| {
        holders!(s);
        snapshot(s, TableId::SubunitDesigns, &rows.designs);
        snapshot(s, TableId::VariantDefinitions, &rows.variants);
        snapshot(s, TableId::VariantStats, &rows.lanes);
        snapshot::<replay_data::rows::VariantUpgradeRow>(s, TableId::VariantUpgrades, &[]);
        snapshot::<replay_data::rows::VariantModuleRow>(s, TableId::VariantModules, &[]);
        snapshot(s, TableId::AvailableEquipmentVariants, &rows.rosters);
        snapshot(s, TableId::SimulationFeatures, &[replay_data::rows::SimulationFeatureRow::default()]);
        snapshot(s, TableId::LexicalTokens, &rows.lexical);
        snapshot(s, TableId::DivisionTemplates, &[DivisionTemplateRow { template: 500, owner: KRR, name: b"Zed Rifles".to_vec(), ..Default::default() }]);
        snapshot(s, TableId::DivisionTemplateIcons, std::slice::from_ref(&rows.icon));
        snapshot::<DivisionEquipmentCountRow>(s, TableId::DivisionEquipmentCounts, &[]);
        snapshot::<DivisionEquipmentTemplateRow>(s, TableId::DivisionEquipmentByTemplate, &[]);
    });
    let facts = Facts { names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(LandDefs))), ..Facts::default() };
    Campaign { facts, recording, stretches: vec![(0, 0, 2)], span: Span::new(0, 2).unwrap(), witnessed: BTreeMap::new() }
}

#[derive(Clone)]
struct DesignedRows {
    designs: Vec<replay_data::rows::SubunitDesignRow>,
    variants: Vec<VariantDefinitionRow>,
    lanes: Vec<replay_data::rows::VariantStatsRow>,
    rosters: Vec<replay_data::rows::AvailableEquipmentVariantRow>,
    lexical: Vec<LexicalTokenRow>,
    links: Vec<replay_data::rows::CountryLinkRow>,
    icon: DivisionTemplateIconRow,
}

fn designed_rows() -> DesignedRows {
    use replay_data::rows::{ArchetypeWeight, AvailableEquipmentVariantRow, CountryLinkRow, LocalSubunitRequirement, SubunitDesign, SubunitDesignRow, TemplateCell, TemplateGrid, TemplateLayout, UnitBonusGrant, UnitBonusStat, VariantDesignState, VariantStatsRow};
    use crate::template_stats::division::stat;
    const KIT: u32 = 30;
    const LINE: u32 = 40;
    let block = |own: &[(usize, i64)]| {
        let mut stats = vec![0; VariantStatsRow::BASE_STAT_COUNT];
        for &(index, value) in own {
            stats[index] = value;
        }
        stats
    };
    let needs = |amount| (vec![LocalSubunitRequirement { archetype_token: KIT, amount_raw: amount }], vec![ArchetypeWeight { archetype_token: KIT, weight_raw: 100_000 }]);
    let (requirements, fill_weights) = needs(10_000_000);
    let infantry = SubunitDesign { stats: block(&[(stat::MAXIMUM_ORGANISATION, 6_000_000), (0x04, 20_000)]), combat_width: 200_000, group: 21, affects_speed: 1, requirements, fill_weights, categories: vec![LINE], ..SubunitDesign::default() };
    let (requirements, fill_weights) = needs(1_000_000);
    let grant = UnitBonusGrant { category_token: LINE, add: 1, display_as_percentage: 0, stats: vec![UnitBonusStat { selector: stat::MAXIMUM_ORGANISATION as u32, value_raw: 500_000 }] };
    let engineers = SubunitDesign { stats: block(&[(stat::MAXIMUM_ORGANISATION, 2_000_000)]), group: 20, types: 1, requirements, fill_weights, battalion_mults: vec![grant], ..SubunitDesign::default() };
    let design = |token, design| SubunitDesignRow { scope: SubunitDesignRow::GLOBAL, token, design, listing: Recorded::NotRecorded, cost_modifier: Recorded::NotRecorded, adjusters: Recorded::NotRecorded };
    let handle = design_handle(1);
    let stat_cache = [(0x04_u32, 300_000), (0x01, 2_000_000)].map(|(index, value)| replay_data::rows::VariantStatEntry { index, value }).to_vec();
    let variant = VariantDefinitionRow { id: handle, equipment_token: 31, archetype_token: KIT, creator_link: KRR, design: Recorded::Value(Arc::new(VariantDesignState { stat_cache, ..VariantDesignState::default() })), ..Default::default() };
    let lane = VariantStatsRow { variant: handle, values: [Some(0), Some(0), Some(0), Some(0), Some(400_000), Some(90_000), Some(0), Some(0), Some(0), Some(50_000)], ..Default::default() };
    let roster = |roster_kind| AvailableEquipmentVariantRow { country: KRR, roster_kind, ordinal: 0, variant: handle };
    let cell = |token| TemplateCell { token, local: 0, occupied: token != 0 };
    let layout = TemplateLayout {
        regiments: TemplateGrid { columns: 2, rows: 2, cells: vec![cell(7), cell(7), cell(7), cell(0)] },
        support: TemplateGrid { columns: 1, rows: 2, cells: vec![cell(8), cell(0)] },
        regimental_support: TemplateGrid::default(),
    };
    let subunits = crate::template_stats::grouped(&layout);
    let icon = DivisionTemplateIconRow { subunits, country: KRR as i32, layout: Recorded::Value(Some(Arc::new(layout))), ..icon(500, TemplateGrids { regiments: vec![unit(7, 3)], regimental_support: vec![], support: vec![unit(8, 1)] }, Some(settings(1, 1, 0))) };
    DesignedRows {
        designs: vec![design(7, infantry), design(8, engineers)],
        variants: vec![variant],
        lanes: vec![lane],
        rosters: vec![roster(0), roster(2)],
        lexical: vec![literal(7, "zq_inf"), literal(8, "zq_eng"), literal(20, "support"), literal(21, "zq_line"), literal(KIT, "zq_rifle_kit"), literal(31, "zq_rifle_1")],
        links: vec![CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: MNN, canonical_slot: 1 }, CountryLinkRow { id: SECOND_LINK, canonical_slot: 0 }],
        icon,
    }
}

#[test]
fn a_template_read_from_the_frame_has_the_designer_stats_the_dashboard_gives_it_and_an_edit_changes_them() {
    use crate::template_stats::{Framed, Rows, Template, grouped};
    use replay_data::rows::{SimulationFeatureRow, TemplateSubunit};
    let fixture = designed_rows();
    let by_hour = states(&designed_campaign(&fixture), &crate::templates::DATASET);
    let features = [SimulationFeatureRow::default()];
    let rows = Rows { designs: &fixture.designs, variants: &fixture.variants, lanes: &fixture.lanes, upgrades: &[], modules: &[], rosters: &fixture.rosters, features: &features, lexical: &fixture.lexical, links: &fixture.links };
    let mut framed = Framed::new(Arc::new(Definitions::with_source(Arc::new(LandDefs))), rows);
    let Recorded::Value(Some(layout)) = &fixture.icon.layout else { unreachable!() };
    assert_eq!(grouped(layout), [TemplateSubunit { token: 7, local: 0, count: 3 }, TemplateSubunit { token: 8, local: 0, count: 1 }], "a layout groups its sub-units in the order the game first meets them, battalions before support");
    let unedited = framed.figures(&Template { subunits: &fixture.icon.subunits, scope: KRR, owner: KRR, excluded: &[], own: &[] }).expect("the recorded template computes");
    for (key, cell) in crate::template_stats::COLUMNS.iter().map(|spec| spec.key).zip(unedited.cells()) {
        assert_eq!(value(&cell), value(self::cell(&by_hour[&1], "500", key)), "{key}: the window's own calculation of the recorded template is the table's");
    }
    assert!(matches!(value(self::cell(&by_hour[&1], "500", "soft-attack")), Value::Known(_)), "the fixture equips its battalions");
    assert_eq!(unedited.width, 600_000, "three battalions of width two");
    let added = [TemplateSubunit { token: 7, local: 0, count: 4 }, TemplateSubunit { token: 8, local: 0, count: 1 }];
    let edited = framed.figures(&Template { subunits: &added, scope: KRR, owner: KRR, excluded: &[], own: &[] }).expect("an edited layout computes");
    assert_eq!(edited.width, 800_000);
    let attack = |figures: &crate::template_stats::Figures| figures.raw("soft-attack").and_then(Result::ok).unwrap();
    assert_eq!(attack(&edited) - attack(&unedited), 360_000, "a fourth battalion adds its rifles' 3 soft attack at one plus its own 0.2");
    let shown = edited.shown();
    assert_eq!(shown.iter().find(|(key, _)| key == "soft-attack").map(|(_, value)| value.clone()), Some(Ok("17.4".to_owned())), "shown with the table's own format");
    assert!(edited.changed(&unedited).contains(&("soft-attack", "17.4".to_owned(), "+3.6".to_owned())), "the change a pick makes reads as the game's signed difference: {:?}", edited.changed(&unedited));
    assert!(unedited.changed(&unedited).is_empty(), "no change, no difference");
    let unknown = [TemplateSubunit { token: 9, local: 0, count: 1 }];
    assert!(framed.figures(&Template { subunits: &unknown, scope: KRR, owner: KRR, excluded: &[], own: &[] }).is_err_and(|why| why.contains("stat block")), "a sub-unit the recording holds no stat block of is refused by name");
    let needs = |subunits: &[TemplateSubunit]| crate::template_stats::needs(&rows, KRR, subunits);
    assert_eq!(needs(&fixture.icon.subunits[..]), Ok(vec![(30, 31_000_000)]), "the template needs each sub-unit's recorded equipment times its count, summed by equipment type: three battalions of 100 rifles and a company of 10");
    assert_eq!(needs(&added[..]), Ok(vec![(30, 41_000_000)]), "an edit changes the need");
    assert!(needs(&unknown[..]).is_err_and(|why| why.contains("stat block") && why.contains("token 9")), "a sub-unit the recording holds no stat block of is refused by name");
}
