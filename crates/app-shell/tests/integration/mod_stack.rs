use crate::common::{self, recorder};

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use dashboard_base::test_fixtures::{NamedCountry, named_frame};
use replay_data::rows::{CountryAppearanceRow, LexicalTokenRow, TableId, TableRows, VariantDefinitionRow};
use replay_frame::frame::TableView;
use serde_json::Value;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn names(root: &Path, recording: &Path) -> BTreeMap<String, String> {
    let reply = recorder::read(root, [OsStr::new("data"), OsStr::new("read"), recording.as_os_str(), OsStr::new("world.countries"), OsStr::new("--hour"), OsStr::new("0")]);
    assert!(reply["ok"] == true, "the countries of the modded recording are read: {reply}");
    reply["result"]["readings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|reading| reading["rows"].as_array())
        .flatten()
        .filter_map(Value::as_array)
        .filter_map(|row| Some((row.first()?.as_str()?.to_owned(), row.get(1)?.as_str()?.to_owned())))
        .collect()
}

#[test]
fn a_recording_made_through_a_mod_names_what_only_the_mod_defines_lists_the_mod_and_needs_no_installation_to_do_so() {
    app_shell::install();
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let campaign = recorder::Campaign::modded(&root.0);
    let recording = root.0.join("modded.battleplan");
    campaign.uninterrupted(&recording, 0..2);

    let named = names(&root.0, &recording);
    assert_eq!(named.get("ZZA#7").map(String::as_str), Some("Zedland"), "the base game's name is read through the mod stack: {named:?}");
    assert_eq!(named.get("ZZB#8").map(String::as_str), Some("Bexmark"), "the name only the mod defines is read from the mod: {named:?}");
    let info = recorder::read(&root.0, [OsStr::new("recording"), OsStr::new("info"), recording.as_os_str()]);
    let stack = &info["result"]["modStack"];
    assert!(stack.as_array().is_some_and(|mods| mods.iter().any(|layer| layer["name"] == recorder::MOD)), "the recording lists the mod it was made with: {info}");

    std::fs::remove_dir_all(root.0.join("game")).expect("the synthetic installation and its mod are removed");
    assert_eq!(names(&root.0, &recording), named, "the recording names its countries from the facts it carries, not from the installation");

    let opened = app_shell::native::Native::open(&recording, app_shell::native::campaign(&recording).unwrap(), &Default::default()).unwrap();
    let facts = opened.native.facts(opened.recording.branches[0].id).unwrap();
    let icon = |key, tag| facts.definitions.equipment_type_icon(key, Some(tag)).unwrap();
    assert_eq!(icon("zz_walker_chassis", "ZZB").as_deref(), Some("GFX_unit_zz_assault_icon_medium"));
    assert_eq!(icon("zz_tender_kit", "ZZB").as_deref(), Some("GFX_unit_zz_supplies_icon_medium"));
    assert_eq!(icon("zz_wing", "ZZB"), None, "a category never borrows the picture of an individual design");
    assert_eq!(icon("zz_kit", "ZZB").as_deref(), Some("GFX_archetype_zz_kit_medium"));
    assert_eq!(icon("zz_kit", "ZZA").as_deref(), Some("GFX_ZZA_zz_kit_medium"));
}

#[test]
fn the_command_line_tells_an_air_ace_event_from_a_plain_one_with_nothing_cached() {
    app_shell::install();
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-events-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let recording = root.0.join("events.battleplan");
    recorder::Campaign::modded(&root.0).with_events(&recording, 0..2);

    let reply = recorder::read(&root.0, [OsStr::new("data"), OsStr::new("read"), recording.as_os_str(), OsStr::new("politics.feed"), OsStr::new("--from"), OsStr::new("0"), OsStr::new("--to"), OsStr::new("1")]);
    assert_eq!(reply["ok"], true, "the feed is read: {reply}");
    let result = &reply["result"];
    let kind = result["columns"].as_array().unwrap().iter().position(|column| column["key"] == "kind").expect("the feed has a kind column");
    let mut kinds: Vec<&Value> = result["occurrences"].as_array().unwrap().iter().map(|occurrence| &occurrence["cells"][kind]).filter(|kind| kind.to_string().contains("event")).collect();
    kinds.sort_by_key(|kind| kind.to_string());
    assert_eq!(kinds, ["Air ace event", "Country event"], "both events say what they are: {result}");
}

#[test]
fn a_month_saved_with_a_mod_is_not_shown_once_the_mod_is_gone() {
    app_shell::install();
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-months-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let (recording, game) = (root.0.join("months.battleplan"), root.0.join("game"));
    let first = dataset::definitions::game_start_hour("1936.1.31").unwrap();
    recorder::Campaign::relying_on_the_installation(&root.0).without_a_fight(&recording, first..first + 48);
    let months = |data: &str| {
        common::save_folders(&root.0.join(data), &game, &game.join("user"));
        let mut read = recorder::command(&root.0);
        read.args(["data", "read"]).arg(&recording).args(["land.losses-month-totals", "--hour", &(first + 47).to_string(), "--data"]).arg(root.0.join(data));
        let reply = recorder::envelope(&read.output().expect("the program starts"));
        assert_eq!(reply["ok"], true, "the months are read: {reply}");
        reply["result"]["readings"][0]["rows"].clone()
    };

    let with_the_mod = months("used");
    let (installed, removed) = (game.join("mods").join(recorder::MOD), root.0.join("removed"));
    std::fs::rename(&installed, &removed).unwrap();
    let without_it = months("new");
    assert_ne!(with_the_mod, without_it, "how long the game keeps a month is the mod's to say");
    assert_eq!(months("used"), without_it, "what was saved while the mod was there is not taken without it");
    std::fs::rename(&removed, &installed).unwrap();
    assert_eq!(months("used"), with_the_mod, "nor is what was saved without it, once it is back");
}

fn readings(reply: &Value) -> Value {
    assert_eq!(reply["ok"], true, "the dataset is read: {reply}");
    assert!(reply["result"]["readings"].as_array().is_some_and(|readings| !readings.is_empty()), "it has readings: {reply}");
    reply["result"]["readings"].clone()
}

#[test]
fn one_running_server_notices_a_mod_that_goes_and_comes_back() {
    app_shell::install();
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-server-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let (quiet, busy, game) = (root.0.join("quiet.battleplan"), root.0.join("busy.battleplan"), root.0.join("game"));
    let first = dataset::definitions::game_start_hour("1936.1.31").unwrap();
    let campaign = recorder::Campaign::relying_on_the_installation(&root.0);
    campaign.without_a_fight(&quiet, first..first + 48);
    campaign.uninterrupted(&busy, 0..2);
    let asked = [(&quiet, "land.losses-month-totals", first + 47), (&busy, "politics.idea-names", 1)].map(|(path, dataset, hour)| ["data".to_owned(), "read".to_owned(), path.display().to_string(), dataset.to_owned(), "--hour".to_owned(), hour.to_string()]);
    let on_its_own = |data: &str| {
        let data = root.0.join(data);
        common::save_folders(&data, &game, &game.join("user"));
        asked.each_ref().map(|args| readings(&recorder::envelope(&recorder::command(&root.0).args(args).arg("--data").arg(&data).output().expect("the program starts"))))
    };
    common::save_folders(&root.0.join("elsewhere"), &game, &game.join("user"));
    let server = common::served::Served::start(recorder::command(&root.0));
    let served = || asked.each_ref().map(|args| readings(&server.ask(args)));
    let becomes = |before: &[Value; 2], wanted: &[Value; 2]| {
        for _ in 0..1000 {
            let now = served();
            if now == *wanted {
                return;
            }
            assert!(now.iter().zip(before.iter().zip(wanted)).all(|(now, (before, wanted))| now == before || now == wanted), "an answer is of one content or of the other: {now:?}");
        }
        assert_eq!(served(), *wanted, "the server answers what a program started now answers");
    };

    let with_the_mod = on_its_own("with");
    assert_eq!(served(), with_the_mod);
    assert_eq!(served(), with_the_mod, "nothing changed in between");
    let (installed, removed) = (game.join("mods").join(recorder::MOD), root.0.join("removed"));
    std::fs::rename(&installed, &removed).unwrap();
    let without_it = on_its_own("without");
    assert!(with_the_mod.iter().zip(&without_it).all(|(with, without)| with != without), "both need the mod");
    becomes(&with_the_mod, &without_it);
    std::fs::rename(&removed, &installed).unwrap();
    becomes(&without_it, &with_the_mod);
}

const LOOKED_UP: [&str; 6] = ["politics.active-ideas", "politics.idea-names", "politics.focus", "research.technologies", "land.division-choices", "economy.trade-totals"];

#[test]
fn what_was_worked_out_without_the_game_is_worked_out_again_once_it_is_back() {
    app_shell::install();
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-returns-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let (recording, game, away) = (root.0.join("returns.battleplan"), root.0.join("game"), root.0.join("away"));
    recorder::Campaign::relying_on_the_installation(&root.0).uninterrupted(&recording, 0..2);
    let answers = |game: &Path, data: &str| {
        common::save_folders(&root.0.join(data), game, &game.join("user"));
        LOOKED_UP.map(|dataset| {
            let mut read = recorder::command(&root.0);
            read.args(["data", "read"]).arg(&recording).args([dataset, "--hour", "1", "--data"]).arg(root.0.join(data));
            readings(&recorder::envelope(&read.output().expect("the program starts")))
        })
    };
    let without = answers(&away, "used");
    let with = answers(&game, "always");
    assert_ne!(without, with, "some of these need the game");
    assert_eq!(answers(&game, "used"), with, "what was worked out without the game does not stay");
    let saved = || {
        let mut files = common::files_in(&root.0.join("always"));
        files.retain(|file| file.extension().is_some_and(|kind| kind == "form"));
        files.sort();
        files
    };
    let kept = saved();
    assert!(!kept.is_empty(), "the analytics are saved");
    answers(&away, "always");
    assert_eq!(saved(), kept, "what was worked out with it is not worked out again when it is gone");
}

#[cfg(windows)]
#[test]
fn a_file_that_another_program_holds_for_a_moment_leaves_no_result_that_stays() {
    use std::os::windows::fs::OpenOptionsExt;

    app_shell::install();
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-held-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let (recording, game) = (root.0.join("held.battleplan"), root.0.join("game"));
    recorder::Campaign::relying_on_the_installation(&root.0).uninterrupted(&recording, 0..2);
    let read = |data: &str, dataset: &str| {
        common::save_folders(&root.0.join(data), &game, &game.join("user"));
        let mut read = recorder::command(&root.0);
        read.args(["data", "read"]).arg(&recording).args([dataset, "--hour", "1", "--data"]).arg(root.0.join(data));
        readings(&recorder::envelope(&read.output().expect("the program starts")))
    };
    let wanted = LOOKED_UP.map(|dataset| read("always", dataset));
    read("used", "world.countries");
    let defines = game.join("mods").join(recorder::MOD).join("common/defines/00_defines.lua");
    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(defines).unwrap();
    assert_ne!(LOOKED_UP.map(|dataset| read("used", dataset)), wanted, "some of these read the held file");
    drop(held);
    assert_eq!(LOOKED_UP.map(|dataset| read("used", dataset)), wanted, "what was worked out while it could not be read does not stay");
}

#[test]
fn choosing_the_game_folder_shows_what_a_campaign_opened_with_it_shows_even_when_an_export_comes_between() {
    use crate::agent_cli::{ok, state_only};

    let root = state_only("game-folder");
    let recording = root.path.join("open.battleplan");
    let (game, away) = (root.path.join("game"), root.path.join("away"));
    recorder::Campaign::relying_on_the_installation(&root.path).uninterrupted(&recording, 0..2);
    let app = |session: &str, args: &[&str]| ok(&root, &[args, &["--session", session]].concat());
    let open = |session: &str, game: &Path| {
        let profile = root.path.join(format!("profile-{session}"));
        common::save_folders(&profile, game, &root.path.join("game").join("user"));
        ok(&root, &["session", "start", session, "--from-profile", "--data", profile.to_str().unwrap()]);
        app(session, &["app", "open", recording.to_str().unwrap(), "--hour", "1"]);
        app(session, &["app", "page", "--new", "Mine"]);
        app(session, &["app", "page", "Mine", "--add", "subjects/default", "--add", "agency-comparison/default"]);
        app(session, &["app", "show", "page:Mine"]);
        app(session, &["app", "wait", "--pictured", "--timeout", "120"]);
    };
    let shown = |session: &str| -> Vec<String> {
        let ui = app(session, &["app", "ui"]);
        let rows = ui["nodes"].as_array().unwrap().iter().filter(|node| ["row", "list-item"].iter().any(|role| node["role"] == *role));
        rows.map(|node| format!("{} = {}", node["name"], node["value"])).collect()
    };
    open("always", &game);
    let wanted = shown("always");
    open("changed", &away);
    let before = shown("changed");
    assert_eq!(before.len(), wanted.len(), "both widgets show their rows without the game too: {before:?}");
    assert_ne!(before, wanted, "but not by name");
    app("changed", &["app", "settings", "--set", &format!("folders.game={}", game.display())]);
    app("changed", &["app", "click", "Export Page"]);
    app("changed", &["app", "key", "Escape"]);
    for _ in 0..400 {
        let now = shown("changed");
        if now == wanted {
            break;
        }
        assert_eq!(now.len(), before.len(), "no widget goes blank meanwhile: {now:?}");
        app("changed", &["app", "wait", "--seconds", "0.25"]);
    }
    assert_eq!(shown("changed"), wanted);
    ok(&root, &["session", "stop", "--all"]);
}

#[test]
fn the_header_names_a_country_again_once_the_game_is_back() {
    app_shell::install();
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-header-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let (recording, game, away) = (root.0.join("header.battleplan"), root.0.join("game"), root.0.join("away"));
    recorder::Campaign::relying_on_the_installation(&root.0).uninterrupted(&recording, 0..2);
    let header = |game: &Path| {
        content_reader_layers::with_install_dirs(game.to_owned(), game.join("user"), || {
            let (opened, reader) = app_details::io::open_watched_immediate_in(&recording, &Default::default(), Some(&root.0.join("cache")), || Ok(())).unwrap();
            let countries = reader.countries(opened.branches[0].id).unwrap();
            countries.at(1).iter().map(|country| country.label()).collect::<Vec<_>>()
        })
    };
    assert_eq!(header(&away), ["ZZA", "ZZB"], "without the game a country is shown by its tag");
    assert_eq!(header(&game), ["Bexmark (ZZB)", "Zedland (ZZA)"], "the tags are not kept once the names can be read");
}

#[test]
fn a_page_that_is_open_without_the_game_and_when_it_returns_saves_nothing_incomplete_among_the_complete_results() {
    use app_details::io::{Reader, attach_overlay_path, open_watched_immediate_in};
    use dashboard_engine::live::{Ask, Generation};
    use recorder_forms::recorded::{OpenControl, Refreshed, refresh};
    use replay::campaign::recorded::Threads;
    use std::sync::{Arc, Mutex};

    app_shell::install();
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-page-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let (recording, game, away) = (root.0.join("page.battleplan"), root.0.join("game"), root.0.join("away"));
    let first = dataset::definitions::game_start_hour("1936.1.31").unwrap();
    recorder::Campaign::relying_on_the_installation(&root.0).uninterrupted(&recording, first..first + 48);
    let complete = recorder_forms::local_cache::recording_fingerprint(&replay::campaign::file::open_reading(&recording).unwrap(), None);
    let saved = |cache: &Path| -> BTreeMap<String, Vec<u8>> {
        let files = std::fs::read_dir(cache.join(&complete)).into_iter().flatten().map(|entry| entry.unwrap().path());
        let content = |file: &Path| if file.extension().is_some_and(|kind| kind == "form") { Vec::new() } else { std::fs::read(file).unwrap() };
        files.filter(|file| file.extension().is_some()).map(|file| (file.file_name().unwrap().to_string_lossy().into_owned(), content(&file))).collect()
    };
    let open = |cache: &Path| {
        let (opened, reader) = open_watched_immediate_in(&recording, &Default::default(), Some(cache), || Ok(())).unwrap();
        (opened.branches[0].id, reader)
    };
    let worked_out = |cache: &Path, branch: u64, page: Reader| {
        let ask = |page: &Reader| -> Vec<String> {
            let live = page.native().live(branch).unwrap();
            let instances = LOOKED_UP.iter().chain(&["land.losses-month-totals"]).flat_map(|dataset| recorder_forms::instances(catalogue::dataset(dataset).unwrap().descriptor()));
            instances
                .map(|instance| match live.answer(&[Ask { instance: instance.clone(), at: live.at(first + 47) }], &Generation::new(0)).remove(0) {
                    Ok(answer) => format!("{instance}: {:?}", answer.state.table.rows().iter().map(|row| (row.key.as_str(), &row.cells)).collect::<Vec<_>>()),
                    Err(why) => format!("{instance}: {why:?}"),
                })
                .collect()
        };
        ask(&page);
        let shown = Arc::new(Mutex::new(page));
        let show = Arc::clone(&shown);
        let control = OpenControl {
            cache_root: Some(cache.to_owned()),
            on_shard_ready: Some(Arc::new(move |path: PathBuf, groups: Vec<String>| {
                let mut page = show.lock().unwrap();
                *page = attach_overlay_path(&page, &path, &groups).expect("a finished file is shown");
                page.native().keep_rows(&groups, &Generation::new(0));
            })),
            ..OpenControl::default()
        };
        assert!(matches!(refresh(&recording, Threads::Global, &control, || {}, None), Ok(Refreshed::Updated { .. })));
        drop(control);
        let page = Arc::into_inner(shown).unwrap().into_inner().unwrap();
        (ask(&page), page)
    };
    let with = |game: &Path, work: &mut dyn FnMut()| content_reader_layers::with_install_dirs(game.to_owned(), game.join("user"), work);

    let (used, always) = (root.0.join("used"), root.0.join("always"));
    let mut page = None;
    with(&away, &mut || {
        let (branch, opened) = open(&used);
        page = Some((branch, worked_out(&used, branch, opened).1));
    });
    assert_eq!(saved(&used).into_keys().collect::<Vec<_>>(), Vec::<String>::new(), "nothing made without the game is among the complete results");
    with(&game, &mut || {
        let (branch, opened) = page.take().unwrap();
        opened.reload_content();
        let (shown, _) = worked_out(&used, branch, opened);
        let (branch, opened) = open(&always);
        assert_eq!(shown, worked_out(&always, branch, opened).0, "the open page shows what one that always had the game shows");
    });
    let (used, always) = (saved(&used), saved(&always));
    assert!(used.keys().any(|name| name.ends_with(".form")) && always.keys().any(|name| name.ends_with(".rows")), "complete results are saved: {:?} {:?}", used.keys(), always.keys());
    let wrong: Vec<_> = used.iter().filter(|(name, bytes)| always.get(*name) != Some(bytes)).map(|(name, _)| name).collect();
    assert_eq!(wrong, Vec::<&String>::new(), "each is what a page that always had the game saves");
}

#[test]
fn a_design_shows_a_picture_that_only_the_installed_game_holds() {
    const PICTURE: &str = "gfx/interface/zz_kestrel.dds";
    app_shell::install();
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-pictures-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let (recording, game) = (root.0.join("pictures.battleplan"), root.0.join("game"));
    let pools = format!("default = {{ zz_scout_frame = {{ pool = {{ icons = {{ \"{PICTURE}\" }} }} }} }}");
    let files = [
        ("map/default.map", "definitions=definition.csv provinces=provinces.bmp terrain=terrain.bmp rivers=rivers.bmp heightmap=heightmap.bmp tree_definition=trees.bmp continent=continent.txt"),
        ("map/continent.txt", "continents={zz_continent}"),
        ("common/units/equipment/zz_planes.txt", "equipments = { zz_scout_frame = { is_archetype = yes } zz_scout_frame_1 = { archetype = zz_scout_frame } }"),
        ("gfx/interface/equipmentdesigner/graphic_db/00_zz_planes.txt", pools.as_str()),
        (PICTURE, "a picture"),
        ("localisation/english/zz_planes_l_english.yml", "\u{feff}l_english:\n zz_scout_frame_1:0 \"Sky Kestrel Mk I\"\n"),
    ];
    let frames = (0..2).map(|hour| {
        let maker = NamedCountry { slot: 7, id: 701, tag: "ZZA", name_tag: "", colour: [0.25, 0.5, 0.75], group: "zeal", military: 5 };
        let mut frame = named_frame(hour, &[maker]);
        let tokens = vec![LexicalTokenRow { token: 7, literal: b"zz_scout_frame_1".to_vec() }];
        let from_a_pool = VariantDefinitionRow { id: 1, equipment_token: 7, creator_link: 701, display_name: b"Kestrel".to_vec(), icon_kind: 1, icon: b".".to_vec(), ..Default::default() };
        let TableView::Complete(TableRows::CountryAppearance(looks)) = &*frame.tables[TableId::CountryAppearance.index()] else { unreachable!() };
        let looks = looks.iter().cloned().map(|look| CountryAppearanceRow { graphical_culture: b"zz_gfx".to_vec(), ..look }).collect();
        for rows in [
            TableRows::LexicalTokens(tokens),
            TableRows::VariantDefinitions(vec![from_a_pool]),
            TableRows::CountryAppearance(looks),
            TableRows::Factions(Vec::new()),
            TableRows::FactionMembers(Vec::new()),
            TableRows::States(Vec::new()),
        ] {
            let table = rows.table().index();
            frame.tables[table] = TableView::Complete(rows).into();
        }
        frame
    }).collect();
    recorder::Campaign::holding(&root.0, &files).showing(&recording, frames);
    let design = |game: &Path, data: &str| {
        common::save_folders(&root.0.join(data), game, &game.join("user"));
        let mut read = recorder::command(&root.0);
        read.args(["data", "read"]).arg(&recording).args(["production.designs", "--hour", "1", "--data"]).arg(root.0.join(data));
        let reply = recorder::envelope(&read.output().expect("the program starts"));
        assert_eq!(reply["ok"], true, "the designs are read: {reply}");
        reply["result"]["readings"][0]["rows"].to_string()
    };
    let (installed, removed) = (design(&game, "with"), design(&root.0.join("removed"), "without"));
    let found = format!("/path/{PICTURE}");
    assert!(installed.contains(&found), "the game's file is found: {installed}");
    assert!(removed.contains("Kestrel") && !removed.contains(&found), "without the game the design is still read, and its picture is not guessed: {removed}");
}

#[test]
fn content_read_again_is_refused_only_when_its_files_changed() {
    use content_reader_layers::content::facts::{Pack, Source, write_manifest_only};
    use std::sync::Arc;

    app_shell::install();
    dashboard_base::test_fixtures::game::enter();
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-reread-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    let game = root.0.join("game");
    let (first, second) = ("common/ideas/zz_first.txt", "common/ideas/zz_second.txt");
    let files = [(first, "ideas = { }"), (second, "ideas = { hidden_ideas = { } }")];
    let (options, identity) = dashboard_base::test_fixtures::game_folder(&game, &files);
    let options = options.options;
    let gathered = content_reader_layers::gather(&content_reader_layers::GatherOptions {
        game_dir: options.game_dir.clone(),
        user_dir: options.user_dir.clone(),
        cache_dir: options.cache_dir.clone(),
        dlc_order: Some(Vec::new()),
    })
    .unwrap();
    let source = Source { layers: &gathered.layers, withheld: Default::default(), loaded: Default::default() };
    let (pack, _) = write_manifest_only(&source, &identity, Err("no tables".into()), "no equipment").unwrap();
    let length = pack.len() as u64;
    let pack = Arc::new(pack);
    for (last, changed) in [(&[first][..], first), (&[first, second], second)] {
        for (file, text) in files {
            std::fs::write(options.game_dir.join(file), text).unwrap();
        }
        let content = content_reader_layers::playback(&identity, Ok(Arc::new(Pack::open(pack.clone(), 0, length).unwrap())), &options).unwrap();
        let layers = &content.layers;
        layers.release_caches();
        let again = |files: &[&str]| {
            let read = layers.product("zz read again", 1, &[], |layers| files.iter().map(|file| layers.read(file).map(|bytes| bytes.to_vec())).collect::<std::io::Result<Vec<_>>>());
            layers.release_caches();
            read.map(|read| read.len())
        };
        assert_eq!(again(&[first]).unwrap(), 1);
        assert_eq!(again(&[first, second]).unwrap(), 2, "a build that also reads another unchanged file is no change");
        assert_eq!(again(&[first]).unwrap(), 1, "nor is one that reads fewer");
        assert_eq!(again(last).unwrap(), last.len());
        std::fs::write(options.game_dir.join(changed), "ideas = { changed = { } }").unwrap();
        let refused = again(&[first]).expect_err("a file that changed since the last build is refused, even one this build does not read");
        assert!(refused.to_string().contains("changed"), "{refused}");
    }
}
