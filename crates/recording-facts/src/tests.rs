use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;

use dataset::testing::{Campaign, Plan, plans};
use proptest::strategy::{Strategy, ValueTree};
use proptest::test_runner::TestRunner;
use recording::{Choices, Limits, Line, ReadAt, Reader, RunId};
use recording_format::{CloseRules, Evidence, Join, RecordingFile, RunStart, StartReason};
use recording_writer::{Cadence, HourWriter, NoForms, Settings};
use replay_data::identity::{Identity, Verification};
use replay_data::rows::TableId as Table;
use replay_data::scope::CaptureMode;
use widget_core::TextValue;

use crate::definitions::NO_DEFINITIONS;
use crate::session::{NO_CONTENT, NO_IDENTITIES, NO_SESSION, NO_TENURES};

const DAILY_EPOCHS: CloseRules = {
    let daily = recording_format::CloseRule { ceiling: 24, ..recording_format::CloseRule::START };
    CloseRules { hourly: daily, daily, rare: daily }
};

fn settings() -> Settings {
    let held = [Table::TagHolders.index(), Table::TagNames.index()];
    let tables = recording_writer::recorded_tables(CaptureMode::Full).into_iter().filter(|table| held.contains(&table.store)).collect();
    Settings { codec: recording_format::codec::CHOSEN, rules: DAILY_EPOCHS, cadence: Cadence::RECORDING, tables }
}

fn dual(plan: &Plan) -> (Campaign, Option<(Reader, Line)>) {
    let mut writer = HourWriter::create(Vec::new(), settings(), Box::new(NoForms)).expect("a recording in memory");
    let mut open: Option<(i32, u32)> = None;
    let mut runs = 0u32;
    let mut failed: Option<io::Error> = None;
    let campaign = plan.write_seen(&mut |store, run, hour, recorded| {
        if failed.is_some() {
            return;
        }
        let mut step = || -> io::Result<()> {
            let continues = matches!(open, Some((last, at)) if at == run && last + 1 == hour);
            if (!recorded || !continues) && open.take().is_some() {
                writer.finish_run(&[])?;
            }
            if !recorded {
                return Ok(());
            }
            if !continues {
                let join = runs.checked_sub(1).map(|parent| Join { parent: RunId(parent), hour, evidence: Evidence::Only, carried: false });
                let reason = if join.is_some() { StartReason::Load } else { StartReason::Start };
                let loaded = join.is_some().then_some(hour);
                let committed = join.is_some().then(|| RecordingFile::open(Arc::new(writer.sink().clone()))).transpose().map_err(|why| io::Error::other(why.to_string()))?;
                writer.begin_run(RunId(runs), 1, RunStart { first: hour, reason, join, candidates: Vec::new(), branch: Some(1), loaded }, committed.as_ref())?;
                runs += 1;
            }
            writer.hour(store, hour)?;
            open = Some((hour, run));
            Ok(())
        };
        if let Err(error) = step() {
            failed = Some(error);
        }
    });
    if let Some(error) = failed {
        panic!("the campaign was not written in the new format: {error}");
    }
    if open.is_some() {
        writer.finish_run(&[]).expect("the last run finishes");
    }
    let Some(tip) = runs.checked_sub(1) else { return (campaign, None) };
    let file = Arc::new(writer.into_sink()) as Arc<dyn ReadAt + Send + Sync>;
    let reader = Reader::open(file, Limits::ASSIGNED).expect("the reader opens the campaign");
    let line = reader.line(u64::from(tip), &Choices::default()).expect("the line through the last run");
    (campaign, Some((reader, line)))
}

#[test]
fn tenures_read_from_the_written_recording_equal_today_s_from_the_old_recording_on_generated_campaigns() {
    let mut runner = TestRunner::deterministic();
    let (mut moved, mut shared) = (0, 0);
    for case in 0..96 {
        let mut plan = plans().new_tree(&mut runner).expect("a generated campaign").current();
        for hour in plan.runs.iter_mut().flat_map(|run| &mut run.hours) {
            hour.recorded = true;
        }
        let (campaign, written) = dual(&plan);
        let today = &*campaign.facts.tenures;
        let Some((reader, line)) = written else {
            assert!(today.list().is_empty(), "case {case}: a campaign with no recorded hour holds no tenure");
            continue;
        };
        assert_eq!(crate::tenures(&reader, &line), *today, "case {case}: {plan:?}");
        let mut slots: BTreeMap<&str, BTreeSet<u32>> = BTreeMap::new();
        let mut tags: BTreeMap<u32, BTreeSet<&str>> = BTreeMap::new();
        for tenure in today.list() {
            slots.entry(&tenure.tag).or_default().insert(tenure.slot);
            tags.entry(tenure.slot).or_default().insert(&tenure.tag);
        }
        moved += usize::from(slots.values().any(|held| held.len() > 1));
        shared += usize::from(tags.values().any(|held| held.len() > 1));
    }
    assert!(moved > 0 && shared > 0, "the cases hold a tag that changes slot ({moved}) and a slot two tags held ({shared})");
}

fn identity(verification: Verification) -> Identity {
    Identity {
        game_version: "synthetic".into(),
        exe_hash: [1; 32],
        exe_size: 1,
        vanilla_hash: [2; 32],
        dlc: vec![],
        mods: vec![],
        coverage_policy: 1,
        language: "l_english".into(),
        recorder_version: "test".into(),
        collector_hash: [3; 32],
        verification,
    }
}

fn names_refusal(facts: &dataset::Facts) -> String {
    facts.names.get("ZZ_ANY").expect_err("the names are unavailable")
}

#[test]
fn a_part_the_pack_does_not_hold_is_unavailable_with_its_reason_never_empty() {
    let session = identity(Verification::Unchecked);
    let none = crate::facts(None, Some(&session), None);
    assert_eq!(names_refusal(&none), NO_CONTENT);
    assert_eq!(none.tenures.why().map(|why| &**why), Some(NO_TENURES));
    let country = none.identities.at("ZZA", 10);
    assert!(matches!(&country.name, TextValue::Partial { text, reason, .. } if text.as_str() == "ZZA" && reason.as_str() == NO_IDENTITIES), "a country shows its tag with the reason: {:?}", country.name);
    let pack = Arc::new(b"not a pack".to_vec());
    assert_eq!(names_refusal(&crate::facts(Some((crate::SESSION_FACTS_FORMAT, Arc::clone(&pack))), None, None)), NO_SESSION);
    let unknown = crate::SESSION_FACTS_FORMAT + 1;
    assert!(names_refusal(&crate::facts(Some((unknown, Arc::clone(&pack))), Some(&session), None)).contains(&format!("format {unknown}")));
    let warning = crate::unverified(&session, [&session]).expect("an unchecked session is warned about");
    assert!(warning.starts_with(crate::WITHHELD), "{warning}");
    let withheld = crate::facts(Some((crate::SESSION_FACTS_FORMAT, Arc::clone(&pack))), Some(&session), Some(&warning));
    assert_eq!(names_refusal(&withheld), warning);
    let broken = crate::facts(Some((crate::SESSION_FACTS_FORMAT, pack)), Some(&session), None);
    let why = names_refusal(&broken);
    assert!(why.starts_with("Content names are unavailable from the recording's own facts") && why.contains("cannot be read"), "{why}");
    assert_eq!(*broken.groups, dataset::army::Groups::default(), "unreadable content gives no unit groups, as today");
    assert_eq!(none.definitions.idea("zz_idea"), Err(NO_CONTENT.to_owned()), "a pack the recording does not hold refuses its definitions by name");
    assert_eq!(withheld.definitions.define_i32("NGame", "ZZ_ANY"), Err(warning), "withheld content refuses its definitions with the warning");
    let unread = broken.definitions.idea("zz_idea").expect_err("an unreadable pack gives no definition");
    assert!(unread.contains("cannot be read"), "{unread}");
    assert!(broken.definitions.has_caches());
    broken.definitions.release_caches();
    assert!(!broken.definitions.has_caches());
    let query = dataset::definitions::VariantIconQuery { equipment: "zz_any".to_owned(), entry: dataset::definitions::RecordedIcon::Pool, capital: false, designer: Ok(None), owner: Ok(None) };
    assert_eq!(broken.definitions.variant_icon(&query), Err(NO_DEFINITIONS.to_owned()), "a definition not yet read from this format is refused by name");
    let group = broken.definitions.division_name_group(b"ZZ_ANY", 1, true).expect_err("an unreadable pack gives no division name");
    assert!(group.contains("cannot be read"), "{group}");
    let sprite = broken.definitions.sprite("GFX_zz_any").expect_err("an unreadable pack gives no sprite");
    assert!(sprite.contains("cannot be read"), "{sprite}");
    let folder = broken.definitions.technology_details("zz_tech", None).expect_err("an unreadable pack gives no technology");
    assert!(folder.contains("cannot be read"), "{folder}");
    assert!(broken.definitions.has_caches());
    broken.definitions.release_caches();
    assert!(!broken.definitions.has_caches());
    assert_eq!(broken.definitions.idea("zz_idea"), Err(unread));
    assert_eq!(broken.definitions.technology_details("zz_tech", None).unwrap_err(), folder);
}

struct Held {
    layers: std::sync::Arc<content_reader_layers::ResolvedLayers>,
    tables: Option<engine_executable::executable_tables::Tables>,
    localisation: Option<std::sync::Arc<content_reader_localisation::localisation::Localisation>>,
}

impl crate::definitions::Holder for Held {
    fn layers(&self) -> Result<crate::definitions::HeldLayers, String> {
        Ok(crate::definitions::HeldLayers::Direct(std::sync::Arc::clone(&self.layers)))
    }
    fn tables(&self) -> Option<engine_executable::executable_tables::Tables> {
        self.tables
    }
    fn localisation(&self) -> Result<std::sync::Arc<content_reader_localisation::localisation::Localisation>, String> {
        self.localisation.clone().ok_or_else(|| "no localisation in this test".to_owned())
    }
    fn ideas(&self) -> Result<std::sync::Arc<content_reader_politics::ideas::IdeaContent>, String> {
        Err("no politics in this test".to_owned())
    }
    fn characters(&self) -> Result<std::sync::Arc<content_reader_key_names::characters::Characters>, String> {
        Err("no politics in this test".to_owned())
    }
    fn names(&self) -> Result<std::sync::Arc<content_reader_politics::names::NameLists>, String> {
        Err("no politics in this test".to_owned())
    }
    fn events(&self) -> Result<std::sync::Arc<content_reader_events::events::LazyEvents>, String> {
        Err("no events in this test".to_owned())
    }
}

#[test]
fn definitions_are_read_in_the_recording_s_own_tables_on_a_worker_and_refused_by_name_without_its_registries() {
    let root = std::env::temp_dir().join(format!("recording-facts-faction-templates-{}", std::process::id()));
    let path = root.join("common/factions/templates/a.txt");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "zz_pact = { name = ZZ_PACT visible = { always = yes } }").unwrap();
    let held = |tables| Held { layers: std::sync::Arc::new(content_reader_layers::ResolvedLayers::from_folders(&[(&root, &[][..])]).unwrap()), tables, localisation: None };
    let on_worker = |held: Held| std::thread::spawn(move || crate::definitions::Decoded::default().faction_template(&held, "zz_pact", &mut |_| Ok(None))).join();
    let read = on_worker(held(Some(content_reader_script::test_game::tables())));
    let without = on_worker(held(None));
    let loaders = std::thread::spawn({
        let held = held(None);
        move || {
            let decoded = crate::definitions::Decoded::default();
            [
                ("strategic regions", decoded.strategic_region(&held, 1).map(drop)),
                ("terrain", decoded.terrain(&held, "zz_any").map(drop)),
                ("states", decoded.state(&held, 1).map(drop)),
                ("buildings", decoded.building(&held, "zz_any").map(drop)),
                ("interface", decoded.gui_button_tooltip(&held, "zz_any", "zz_any").map(drop)),
                ("medals", decoded.medal(&held, 0, "zz_any").map(drop)),
                ("air ace on_actions", decoded.ace_event(&held, "zz_any").map(drop)),
                ("operations", decoded.operation(&held, "zz_any").map(drop)),
                ("ideologies", decoded.ideology(&held, "zz_any").map(drop)),
                ("power balances", decoded.power_balance(&held, "zz_any").map(drop)),
                ("province terrain", decoded.province_terrain(&held, 1).map(drop)),
            ]
        }
    })
    .join();
    let untabled = std::thread::spawn({
        let held = held(None);
        move || {
            let decoded = crate::definitions::Decoded::default();
            [("unit category names", decoded.unit_category_mask(&held, "convoy").map(drop)), ("equipment stat names", decoded.equipment_stat(&held, 0).map(drop))]
        }
    })
    .join();
    std::fs::remove_dir_all(&root).unwrap();
    let untabled = untabled.expect("a recording with no executable tables refuses what they name, never a panic");
    assert!(untabled.iter().all(|(names, read)| read.as_ref().is_err_and(|why| why.contains(names) && why.ends_with("it carries no executable tables"))), "the absent tables are named: {untabled:?}");
    let loaders = loaders.expect("every definition loader without the recording's registries refuses, never a panic");
    let unnamed: Vec<_> = loaders.iter().filter(|(_, read)| !read.as_ref().is_err_and(|why| why.starts_with(crate::definitions::NO_REGISTRIES))).collect();
    assert!(unnamed.is_empty(), "these loaders read without the recording's registries instead of refusing by name: {unnamed:?}");
    let read = read.expect("a worker with no tables in scope reads the templates in the recording's own tables, never panicking");
    assert_eq!(read, Err("Faction template \"zz_pact\": no localisation in this test".to_owned()), "the template is found and only its name waits on the localisation");
    let without = without.expect("a recording with no tables is refused, never a panic");
    assert!(without.as_ref().is_err_and(|why| why.starts_with(crate::definitions::NO_REGISTRIES)), "the missing registries are named: {without:?}");
}

#[test]
fn a_faction_goal_s_name_description_and_term_are_read_from_the_recording_s_own_content() {
    let root = std::env::temp_dir().join(format!("recording-facts-faction-goals-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (file, text) in [
        ("common/factions/goals/zz_goals.txt", "zz_goal_unity = { name = ZZ_GOAL_UNITY_NAME description = ZZ_GOAL_UNITY_DESC category = long_term }\nzz_goal_scripted = { name = ZZ_GOAL_SCRIPTED_NAME category = medium_term }\n"),
        ("localisation/english/zz_l_english.yml", "\u{feff}l_english:\n ZZ_GOAL_UNITY_NAME:0 \"Unity of the Pact\"\n ZZ_GOAL_UNITY_DESC:0 \"Stand together across every front.\"\n ZZ_GOAL_SCRIPTED_NAME:0 \"[Root.GetName] Pledge\"\n LONG_TERM:0 \"Long Term\"\n"),
    ] {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let layers = std::sync::Arc::new(content_reader_layers::ResolvedLayers::from_folders(&[(&root, &[][..])]).unwrap());
    let localisation = std::sync::Arc::new(content_reader_localisation::localisation::read(&layers, "english").unwrap());
    let held = Held { layers, tables: Some(content_reader_script::test_game::tables()), localisation: Some(localisation) };
    let decoded = crate::definitions::Decoded::default();
    let unity = decoded.faction_goal_details(&held, "zz_goal_unity", &mut |_| Ok(None));
    let scripted = decoded.faction_goal_details(&held, "zz_goal_scripted", &mut |_| Ok(None));
    let absent = decoded.faction_goal_details(&held, "zz_goal_absent", &mut |_| Ok(None));
    std::fs::remove_dir_all(&root).unwrap();
    let unity = unity.expect("the recording's goals are read").expect("the goal is defined");
    assert_eq!(unity.name, Ok("Unity of the Pact".to_owned()));
    assert_eq!(unity.description, Ok(Some("Stand together across every front.".to_owned())));
    assert_eq!((unity.term.as_deref(), unity.term_name.as_deref()), (Some("long_term"), Some("Long Term")));
    let scripted = scripted.expect("the recording's goals are read").expect("the goal is defined");
    assert!(scripted.name.as_ref().is_err_and(|why| why.contains("[Root.GetName]")), "a name the game evaluates at the hour is not named, with why: {:?}", scripted.name);
    assert_eq!(scripted.description, Ok(None), "a goal with no description has none");
    assert_eq!((scripted.term.as_deref(), scripted.term_name.as_deref()), (Some("medium_term"), None), "a term the localisation does not name is kept unnamed");
    assert_eq!(absent, Ok(None), "a goal the content does not define is absent, not refused");
}

#[test]
fn faction_goals_are_cached_on_decoded_even_when_unheld_layers_release_caches() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct CountingHeld {
        layers: Arc<content_reader_layers::ResolvedLayers>,
        tables: Option<engine_executable::executable_tables::Tables>,
        localisation: Option<Arc<content_reader_localisation::localisation::Localisation>>,
        layer_reads: AtomicUsize,
    }
    impl crate::definitions::Holder for CountingHeld {
        fn layers(&self) -> Result<crate::definitions::HeldLayers, String> {
            self.layer_reads.fetch_add(1, Ordering::Relaxed);
            Ok(crate::definitions::HeldLayers::Direct(Arc::clone(&self.layers)))
        }
        fn tables(&self) -> Option<engine_executable::executable_tables::Tables> {
            self.tables
        }
        fn localisation(&self) -> Result<Arc<content_reader_localisation::localisation::Localisation>, String> {
            self.localisation.clone().ok_or_else(|| "no localisation in this test".to_owned())
        }
        fn ideas(&self) -> Result<Arc<content_reader_politics::ideas::IdeaContent>, String> {
            Err("no ideas".to_owned())
        }
        fn characters(&self) -> Result<Arc<content_reader_key_names::characters::Characters>, String> {
            Err("no characters".to_owned())
        }
        fn names(&self) -> Result<Arc<content_reader_politics::names::NameLists>, String> {
            Err("no names".to_owned())
        }
        fn events(&self) -> Result<Arc<content_reader_events::events::LazyEvents>, String> {
            Err("no events".to_owned())
        }
        fn release_if_unheld(&self) {
            self.layers.release_caches();
        }
    }
    let root = std::env::temp_dir().join(format!("recording-facts-faction-goals-cached-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (file, text) in [
        ("common/factions/goals/zz_goals.txt", "zz_goal_unity = { name = ZZ_GOAL_UNITY_NAME category = long_term }\n"),
        ("localisation/english/zz_l_english.yml", "\u{feff}l_english:\n ZZ_GOAL_UNITY_NAME:0 \"Unity of the Pact\"\n"),
    ] {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let layers = Arc::new(content_reader_layers::ResolvedLayers::from_folders(&[(&root, &[][..])]).unwrap());
    let localisation = Arc::new(content_reader_localisation::localisation::read(&layers, "english").unwrap());
    let held = CountingHeld {
        layers,
        tables: Some(content_reader_script::test_game::tables()),
        localisation: Some(localisation),
        layer_reads: AtomicUsize::new(0),
    };
    let decoded = crate::definitions::Decoded::default();
    assert!(decoded.faction_goal_details(&held, "zz_goal_unity", &mut |_| Ok(None)).unwrap().is_some());
    assert!(decoded.faction_goal_details(&held, "zz_goal_unity", &mut |_| Ok(None)).unwrap().is_some());
    assert!(decoded.faction_goal(&held, "zz_goal_unity", &mut |_| Ok(None)).unwrap().is_some());
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(held.layer_reads.load(Ordering::Relaxed), 1, "faction goals should load from layers once and stay cached on Decoded");
}

#[test]
fn an_ability_is_named_by_the_key_its_definition_declares_in_the_recording_s_own_content() {
    let root = std::env::temp_dir().join(format!("recording-facts-abilities-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let path = root.join("common/abilities/zz.txt");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "ability = { zz_last_stand = { name = ABILITY_ZZ_LAST_STAND desc = ABILITY_ZZ_LAST_STAND_DESC } }").unwrap();
    let terrain = root.join("common/terrain/00_terrain.txt");
    std::fs::create_dir_all(terrain.parent().unwrap()).unwrap();
    std::fs::write(terrain, "categories = { plains = { } }").unwrap();
    let held = Held { layers: Arc::new(content_reader_layers::ResolvedLayers::from_folders(&[(&root, &[][..])]).unwrap()), tables: Some(content_reader_script::test_game::tables()), localisation: None };
    let decoded = crate::definitions::Decoded::default();
    let (named, absent) = (decoded.ability_name_key(&held, "zz_last_stand"), decoded.ability_name_key(&held, "zz_absent"));
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(named, Ok(Some("ABILITY_ZZ_LAST_STAND".to_owned())), "the game names an ability by its declared key, not its token");
    assert_eq!(absent, Ok(None), "an ability the content does not define is absent, not refused");
}

#[test]
fn a_decision_s_category_keeps_the_spelling_its_localisation_is_keyed_by() {
    let root = std::env::temp_dir().join(format!("recording-facts-decision-categories-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (file, text) in [
        ("common/decisions/categories/zz.txt", "ZZA_the_long_war = { }"),
        ("common/decisions/zz.txt", "ZZA_the_long_war = { zz_mobilise = { } }"),
    ] {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let held = Held { layers: Arc::new(content_reader_layers::ResolvedLayers::from_folders(&[(&root, &[][..])]).unwrap()), tables: Some(content_reader_script::test_game::tables()), localisation: None };
    let decision = crate::definitions::Decoded::default().decision(&held, "zz_mobilise");
    std::fs::remove_dir_all(&root).unwrap();
    let decision = decision.expect("the recording's decisions are read").expect("the decision is defined");
    assert_eq!(decision.category, "ZZA_the_long_war", "the game names a category by its token as written, so its lowercased identity finds no localisation");
}

#[test]
fn a_focus_with_an_alternate_icon_is_drawn_with_the_icon_the_focus_window_shows_by_default() {
    let root = std::env::temp_dir().join(format!("recording-facts-focus-icons-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (file, text) in [
        ("common/national_focus/zz.txt", "focus_tree = { id = zz_tree focus = { id = ZZ_plan icon = GFX_focus_zz_plan alternate_icon = GFX_focus_zz_plan_historical } }"),
        ("interface/zz.gfx", "spriteTypes = { spriteType = { name = GFX_focus_zz_plan texturefile = gfx/zz_plan.dds } spriteType = { name = GFX_focus_zz_plan_historical texturefile = gfx/zz_plan_historical.dds } }"),
    ] {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let layers = std::sync::Arc::new(content_reader_layers::ResolvedLayers::from_folders(&[(&root, &[][..])]).unwrap());
    let held = Held { layers, tables: Some(content_reader_script::test_game::tables()), localisation: None };
    let details = crate::definitions::Decoded::default().focus_details(&held, "ZZ_plan", false, Some("ZZA"));
    std::fs::remove_dir_all(&root).unwrap();
    let details = details.expect("the recording's focuses are read").expect("the focus is defined");
    assert_eq!(details.icon, Ok(Some("GFX_focus_zz_plan".to_owned())), "the alternate icon shows only while a viewer turns on the focus window's alternate-icon toggle, so the icon is the one the window shows with it off");
}

#[test]
fn an_equipment_type_s_production_category_falls_back_to_its_archetype_as_the_game_does() {
    let root = std::env::temp_dir().join(format!("recording-facts-categories-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let path = root.join("common/units/equipment/zz.txt");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        "equipments = { zz_chassis = { is_archetype = yes interface_category = interface_category_armor } zz_chassis_1 = { archetype = zz_chassis } zz_chassis_own = { archetype = zz_chassis interface_category = interface_category_land } zz_bare = { is_archetype = yes } }",
    )
    .unwrap();
    let held = Held { layers: std::sync::Arc::new(content_reader_layers::ResolvedLayers::from_folders(&[(&root, &[][..])]).unwrap()), tables: Some(content_reader_script::test_game::tables()), localisation: None };
    let decoded = crate::definitions::Decoded::default();
    let category = |token: &str| decoded.equipment_category(&held, token);
    let read = [category("zz_chassis"), category("zz_chassis_1"), category("zz_chassis_own"), category("zz_bare")];
    let absent = category("zz_absent");
    std::fs::remove_dir_all(&root).unwrap();
    let armor = Ok(Some("interface_category_armor".to_owned()));
    assert_eq!(read, [armor.clone(), armor, Ok(Some("interface_category_land".to_owned())), Ok(None)]);
    assert!(absent.is_err_and(|why| why.contains("zz_absent")), "a type the content lacks is refused by name");
}

#[test]
fn the_game_speed_levels_are_read_from_the_recording_s_own_defines_and_refused_by_name_without_them() {
    let carried = std::env::temp_dir().join(format!("recording-facts-speeds-{}", std::process::id()));
    let bare = std::env::temp_dir().join(format!("recording-facts-no-speeds-{}", std::process::id()));
    for (root, define) in [(&carried, "NDefines = { NGame = { GAME_SPEED_SECONDS = { 2.0, 0.5, 0.2, 0.1, 0.0 } } }"), (&bare, "NDefines = { NGame = { START_DATE = \"1936.1.1.12\" } }")] {
        let _ = std::fs::remove_dir_all(root);
        let path = root.join("common/defines/00_defines.lua");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, define).unwrap();
    }
    let read = |root: &std::path::Path| {
        let held = Held { layers: std::sync::Arc::new(content_reader_layers::ResolvedLayers::from_folders(&[(root, &[][..])]).unwrap()), tables: Some(content_reader_script::test_game::tables()), localisation: None };
        crate::definitions::Decoded::default().define_numbers(&held, "NGame", "GAME_SPEED_SECONDS")
    };
    let (speeds, missing) = (read(&carried), read(&bare));
    std::fs::remove_dir_all(&carried).unwrap();
    std::fs::remove_dir_all(&bare).unwrap();
    assert_eq!(speeds, Ok(vec![2.0, 0.5, 0.2, 0.1, 0.0]), "the five seconds per game hour the recording carries");
    assert!(missing.as_ref().is_err_and(|why| why.contains("NDefines.NGame.GAME_SPEED_SECONDS")), "a recording without the define is refused by its name: {missing:?}");
}

#[test]
fn both_sessions_keep_their_commands_in_the_hour_the_later_one_read_again_even_when_it_holds_only_that_hour() {
    use recording::{Join as Joined, Run, Stretch};
    let run = |id: u32, first, last| Run { id: RunId(id), first, last, live: false, loaded: None, parent: None, carried: true, candidates: Vec::new(), spool_branch: Some(u64::from(id) + 1) };
    let runs = [run(0, 0, 10), run(1, 10, 10), run(2, 11, 20)];
    let stretch = |id: u32, first, last| Stretch { run: RunId(id), first, last };
    let line = Line {
        id: dataset::live::LineId(7),
        stretches: vec![stretch(0, 0, 10), stretch(1, 11, 10), stretch(2, 11, 20)].into(),
        joins: vec![
            Joined { hour: 10, parent: RunId(0), child: RunId(1), carried: true, rereads: true },
            Joined { hour: 11, parent: RunId(1), child: RunId(2), carried: true, rereads: false },
        ]
        .into(),
    };
    let pieces = crate::commands::pieces(&line, &runs, &[]);
    let held: Vec<_> = pieces.iter().map(|piece| (piece.segment, piece.first_hour, piece.last_hour)).collect();
    assert_eq!(held, [(1, 0, 10), (2, 10, 10), (3, 11, 20)], "the session that held only the hour it read again keeps its packets, and its parent keeps that hour too");
    assert_eq!(replay_capture_spool::commands::command_hours(&pieces), [(0, 10), (10, 10), (11, 20)], "both sessions' commands of the shared hour are read");
}

#[test]
fn the_campaign_start_is_read_from_the_branchs_first_hour_and_never_guessed_without_one() {
    use dataset::testing::snapshot;
    use replay_data::rows::CampaignRow;

    let written = |start: Option<Option<i32>>| {
        let recording = dataset::testing::recording(1, |synthetic, _| {
            if let Some(start) = start {
                snapshot(synthetic, Table::Campaign, &[CampaignRow { id: b"campaign".to_vec(), start: start.into() }]);
            }
        });
        let tables = recording_writer::recorded_tables(CaptureMode::Full).into_iter().filter(|table| table.store == Table::Campaign.index()).collect();
        let settings = Settings { codec: recording_format::codec::CHOSEN, rules: DAILY_EPOCHS, cadence: Cadence::RECORDING, tables };
        let mut writer = HourWriter::create(Vec::new(), settings, Box::new(NoForms)).expect("a recording in memory");
        writer.begin_run(RunId(0), 1, RunStart { first: 3, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(1), loaded: None }, None).expect("a run");
        let mut cursor = recording.cursor(0, &[]);
        for hour in 3..6 {
            cursor.at(hour, hour == 3);
            writer.hour(cursor.store(), hour).expect("an hour");
        }
        writer.finish_run(&[]).expect("the run finishes");
        let reader = Reader::open(Arc::new(writer.into_sink()) as Arc<dyn ReadAt + Send + Sync>, Limits::ASSIGNED).expect("the reader opens");
        let line = reader.line(0, &Choices::default()).expect("the line");
        crate::campaign::start(&reader, &line, &dataset::definitions::Definitions::default())
    };
    assert_eq!(written(Some(Some(2))), Some(2), "the start date the game holds for the campaign, recorded with it");
    assert_eq!(written(Some(None)), None, "a start the collector refused is not known, and with no defines nothing is guessed");
    assert_eq!(written(None), None, "with no campaign row and no defines, nothing is guessed");
}

#[test]
fn a_catalogue_entry_a_mod_the_game_did_not_prove_could_define_is_withheld_by_name() {
    use content_reader_layers::content::{LayerRole, facts, fixtures::folder_of};
    use replay_data::identity::{Identity, Mod, Roster, Verification};
    let root = std::env::temp_dir().join(format!("recording_facts_unproven_catalogue_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut vanilla = folder_of("vanilla", &root.join("vanilla"), &[
        ("common/ideas/base.txt", b"ideas = { country = { base_idea = { } } }"),
        ("common/decisions/base.txt", b"base_category = { base_decision = { } }"),
    ]);
    vanilla.role = LayerRole::Vanilla;
    let mut utility = folder_of("utility", &root.join("utility"), &[
        ("common/ideas/utility.txt", b"ideas = { country = { utility_idea = { } } }"),
        ("common/continuous_focus/utility.txt", b"continuous_focus_palette = { focus = { id = utility_focus } }"),
        ("interface/utility.gfx", b"spriteTypes = { spriteType = { name = \"GFX_utility\" } }"),
        ("common/units/equipment/convoy.txt", b"equipments = { convoy = { is_archetype = yes } }"),
    ]);
    utility.role = LayerRole::Mod;
    let mut identity = Identity {
        game_version: "synthetic".into(),
        exe_hash: [3; 32],
        exe_size: 1,
        vanilla_hash: [4; 32],
        dlc: Vec::new(),
        mods: vec![Mod { id: "utility".into(), display_name: "Utility".into(), declared_version: String::new(), hash: [5; 32] }],
        coverage_policy: replay_data::identity::COVERAGE_POLICY_VERSION,
        language: "l_english".into(),
        recorder_version: "test".into(),
        collector_hash: [0; 32],
        verification: Verification::Unchecked,
    };
    let layers = content_reader_layers::ResolvedLayers::from_test_layers(vec![vanilla, utility]).unwrap();
    let source = facts::Source { layers: &layers, withheld: Default::default(), loaded: Default::default() };
    let (pack, _) = facts::write(&source, &identity, Err("none".to_owned()), &root.join("cache"), &|| false, |_| Err("none".to_owned())).unwrap();
    identity.verification = Verification::Partial {
        reason: "mod utility was not mounted".into(),
        launcher: identity.roster(),
        memory: identity.roster(),
        loaded: replay_identity::Loaded { unproven: Roster { dlc: Vec::new(), mods: vec!["utility".into()] }, ..Default::default() },
    };
    let facts = crate::facts(Some((crate::SESSION_FACTS_FORMAT, std::sync::Arc::new(pack))), Some(&identity), None);
    let refused = facts.definitions.idea("utility_idea").unwrap_err();
    assert!(refused.contains("Utility") && refused.contains("withheld"), "{refused}");
    let refused = facts.definitions.idea("country").unwrap_err();
    assert!(refused.contains("Utility"), "a key the mod's files declare is withheld too: {refused}");
    let untouched = facts.definitions.decision("base_decision");
    assert!(untouched.as_ref().err().is_none_or(|why| !why.contains("Utility")), "a catalogue the mod does not touch stays: {untouched:?}");
    let base = facts.definitions.idea("base_idea");
    assert!(base.as_ref().err().is_none_or(|why| !why.contains("Utility")), "an entry the mod cannot define stays: {base:?}");
    let refused = facts.definitions.focus_details("utility_focus", true, None).unwrap_err();
    assert!(refused.contains("Utility"), "a continuous focus the mod defines is withheld from its own catalogue: {refused}");
    assert_eq!(
        facts.definitions.equipment_archetypes_in_category("convoy"),
        Ok(None),
        "a category list the mod could change is not offered whole, so each token is classified, and checked, on its own"
    );
    let folders = facts.definitions.research_folders();
    assert!(folders.as_ref().err().is_none_or(|why| !why.contains("Utility")), "interface sprites never withhold research folders: {folders:?}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_definition_a_mod_unproven_after_packing_could_have_dropped_never_reads_as_missing() {
    use content_reader_layers::content::{LayerRole, facts, fixtures::folder_of};
    use replay_data::identity::{Identity, Mod, Roster, Verification};
    let tables = content_reader_script::test_game::enter();
    let executable = engine_executable::executable_tables::scope(Some(tables), engine_executable::executable_tables::recorded_facts);
    let root = std::env::temp_dir().join(format!("recording_facts_unproven_after_packing_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut vanilla = folder_of("vanilla", &root.join("vanilla"), &[
        ("interface/base.gfx", b"spriteTypes = { spriteType = { name = \"GFX_kept\" texturefile = \"gfx/kept.dds\" } spriteType = { name = \"GFX_dropped\" texturefile = \"gfx/dropped.dds\" } }"),
        ("interface/other.gfx", b"spriteTypes = { spriteType = { name = \"GFX_other\" texturefile = \"gfx/other.dds\" } }"),
        ("common/units/equipment/gear.txt", b"equipments = { kept_gear = { is_archetype = yes type = infantry } dropped_gear = { is_archetype = yes type = infantry } }"),
        ("common/technologies/tech.txt", b"technologies = { gear_tech = { enable_equipments = { dropped_gear } } }"),
        ("common/terrain/terrain.txt", b"categories = { plains = { } }"),
        ("common/ideas/base.txt", b"ideas = { country = { kept_spirit = { } dropped_spirit = { } } }"),
        ("common/defines/test.lua", b"NDefines={NCharacter={OFFICER_CORP_ADVISOR_ENTRIES_IN_MENU={}}}"),
        ("common/decisions/base.txt", b"raids_category = { anti_democratic_raids = { } }"),
        ("common/decisions/categories/base.txt", b"raids_category = { }"),
        ("localisation/english/decisions_l_english.yml", "\u{feff}l_english:\n anti_democratic_raids:0 \"Anti-Democratic Raids\"\n".as_bytes()),
        ("localisation/english/ideas_l_english.yml", "\u{feff}l_english:\n dropped_spirit_desc:0 \"A description that survived\"\n".as_bytes()),
    ]);
    vanilla.role = LayerRole::Vanilla;
    let mut utility = folder_of("utility", &root.join("utility"), &[
        ("interface/base.gfx", b"spriteTypes = { spriteType = { name = \"GFX_kept\" texturefile = \"gfx/kept.dds\" } }"),
        ("common/units/equipment/gear.txt", b"equipments = { kept_gear = { is_archetype = yes type = infantry } }"),
        ("common/ideas/base.txt", b"ideas = { country = { kept_spirit = { } } }"),
        ("localisation/english/utility_l_english.yml", "\u{feff}l_english:\n utility_text:0 \"Utility\"\n".as_bytes()),
    ]);
    utility.role = LayerRole::Mod;
    let mut identity = Identity {
        game_version: "synthetic".into(),
        exe_hash: tables.identity().sha256,
        exe_size: 1,
        vanilla_hash: [4; 32],
        dlc: Vec::new(),
        mods: vec![Mod { id: "utility".into(), display_name: "Utility".into(), declared_version: String::new(), hash: [5; 32] }],
        coverage_policy: replay_data::identity::COVERAGE_POLICY_VERSION,
        language: "l_english".into(),
        recorder_version: "test".into(),
        collector_hash: [0; 32],
        verification: Verification::Unchecked,
    };
    let layers = content_reader_layers::ResolvedLayers::from_test_layers(vec![vanilla, utility]).unwrap();
    let utility_only = Roster { dlc: Vec::new(), mods: vec!["utility".into()] };
    let read = |identity: &Identity, packed: replay_identity::Loaded, verdict: replay_identity::Loaded| {
        let source = facts::Source { layers: &layers, withheld: Default::default(), loaded: packed };
        let (pack, _) = facts::write(&source, identity, executable.clone(), &root.join("cache"), &|| false, |_| Err("none".to_owned())).unwrap();
        let mut identity = identity.clone();
        identity.verification = Verification::Partial { reason: "sessions of this recording loaded mod utility differently".into(), launcher: identity.roster(), memory: identity.roster(), loaded: verdict };
        identity.validate().unwrap();
        crate::facts(Some((crate::SESSION_FACTS_FORMAT, std::sync::Arc::new(pack))), Some(&identity), None)
    };
    let after_packing = read(
        &identity,
        replay_identity::Loaded::default(),
        replay_identity::Loaded { unproven: utility_only.clone(), shadowed: utility_only.clone(), ..Default::default() },
    );
    let refused = after_packing.definitions.sprite("GFX_dropped").unwrap_err();
    assert!(refused.contains("Utility") && refused.contains("not recorded"), "a definition the mod's copy may have dropped reads as withheld, not missing: {refused}");
    let named = after_packing.definitions.technology_details("gear_tech", None);
    assert!(
        matches!(&named, Ok(Some(details)) if details.name_key.as_ref().is_err_and(|why| why.contains("not recorded"))),
        "a technology named by an equipment the mod's copy may have dropped is not named by its template: {:?}",
        named.as_ref().map(|details| details.as_ref().map(|details| details.name_key.clone()))
    );
    let described = after_packing.definitions.idea_description_key("dropped_spirit");
    assert!(described.as_ref().is_err_and(|why| why.contains("not recorded")), "a spirit whose definition the mod's copy may have dropped has no authoritative description: {described:?}");
    let titled = after_packing.definitions.decision_name_key("anti_democratic_raids", "GER", "", "fascism");
    assert_eq!(titled, Ok(Some("anti_democratic_raids".to_owned())), "an ideology-specific title the mod might have dropped falls back to the generic title");
    let other = after_packing.definitions.sprite("GFX_other");
    assert!(matches!(other, Ok(Some(_))), "a definition from a file the mod did not replace still shows: {other:?}");
    identity.verification = Verification::Unchecked;
    let known = read(
        &identity,
        replay_identity::Loaded { unproven: utility_only.clone(), ..Default::default() },
        replay_identity::Loaded { unproven: utility_only, ..Default::default() },
    );
    assert!(known.definitions.sprite("GFX_dropped").is_err_and(|why| why.contains("Utility")), "packed knowing the mod was unproven, the replaced copy's keys are known and withheld");
    let never = known.definitions.sprite("GFX_never");
    assert!(matches!(never, Ok(None)), "and a key no layer defines is simply absent: {never:?}");
    let _ = std::fs::remove_dir_all(&root);
}
