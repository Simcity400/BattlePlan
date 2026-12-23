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

struct Installed {
    options: content_reader_layers::content::ResolveOptions,
    identity: replay_recording::identity::Identity,
    pack: std::sync::Arc<Vec<u8>>,
}

impl Installed {
    fn new(root: &Path, files: &[(&str, &str)], prepare: impl FnOnce(&Path)) -> Self {
        Self::recorded(root, files, prepare, false)
    }

    fn recorded(root: &Path, files: &[(&str, &str)], prepare: impl FnOnce(&Path), carries_its_scripts: bool) -> Self {
        app_shell::install();
        dashboard_base::test_fixtures::game::enter();
        let _ = std::fs::remove_dir_all(root);
        let game = root.join("game");
        for (file, text) in files {
            std::fs::create_dir_all(game.join(file).parent().unwrap()).unwrap();
            std::fs::write(game.join(file), text).unwrap();
        }
        prepare(&game);
        Self::of(&game, files, carries_its_scripts)
    }

    fn of(game: &Path, files: &[(&str, &str)], carries_its_scripts: bool) -> Self {
        use content_reader_layers::content::facts::{Source, write, write_manifest_only};

        let user: Vec<(&str, &str)> = files.iter().copied().filter(|(file, _)| file.starts_with("user/")).collect();
        let (options, identity) = dashboard_base::test_fixtures::game_folder(game, &user);
        let options = options.options;
        let gathered = content_reader_layers::gather(&content_reader_layers::GatherOptions {
            game_dir: options.game_dir.clone(),
            user_dir: options.user_dir.clone(),
            cache_dir: options.cache_dir.clone(),
            dlc_order: Some(Vec::new()),
        })
        .unwrap();
        let source = Source { layers: &gathered.layers, withheld: Default::default(), loaded: Default::default() };
        let (pack, _) = if carries_its_scripts {
            write(&source, &identity, Err("no tables".into()), &options.cache_dir, &|| false, |_| Err("no equipment".into())).unwrap()
        } else {
            write_manifest_only(&source, &identity, Err("no tables".into()), "no equipment").unwrap()
        };
        Self { options, identity, pack: std::sync::Arc::new(pack) }
    }

    fn mount(&self) -> content_reader_layers::content::ResolvedContent {
        self.mount_from(&self.options.game_dir)
    }

    fn mount_from(&self, game: &Path) -> content_reader_layers::content::ResolvedContent {
        let pack = content_reader_layers::content::facts::Pack::open(self.pack.clone(), 0, self.pack.len() as u64).unwrap();
        let options = content_reader_layers::content::ResolveOptions { game_dir: game.to_owned(), ..self.options.clone() };
        content_reader_layers::playback(&self.identity, Ok(std::sync::Arc::new(pack)), &options).unwrap()
    }

    fn updated(&self, game: &Path, from: &Path) -> content_reader_layers::content::ResolvedContent {
        (0..)
            .find_map(|round| {
                let_the_file_clock_move_on(game.parent().unwrap());
                std::fs::write(game.join(MOD_IDEAS), format!("ideas = {{ zz_update_{round} = {{ }} }}")).unwrap();
                let content = self.mount_from(game);
                (lock_of(&state_of(&content)) != lock_of(from)).then_some(content)
            })
            .unwrap()
    }

    fn kept(&self, namespace: &str) -> Vec<PathBuf> {
        content_reader_layers::disk_cache::flush_async();
        let (mut folders, mut found) = (vec![self.options.cache_dir.join("map-cache")], Vec::new());
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).into_iter().flatten() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if folder.ends_with(namespace) {
                    found.push(path);
                }
            }
        }
        found
    }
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
fn one_running_server_notices_a_mod_that_goes_comes_back_and_is_edited() {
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
    let without_it = on_its_own("with");
    assert!(with_the_mod.iter().zip(&without_it).all(|(with, without)| with != without), "both need the mod");
    becomes(&with_the_mod, &without_it);
    std::fs::rename(&removed, &installed).unwrap();
    becomes(&without_it, &with_the_mod);

    let defines = installed.join("common/defines/00_defines.lua");
    let before = std::fs::read_to_string(&defines).unwrap();
    let edited = before.replace("COMBAT_LOG_MAX_MONTHS = 7", "COMBAT_LOG_MAX_MONTHS = 0");
    std::fs::write(&defines, edited).unwrap();
    let with_the_edit = on_its_own("with");
    assert_ne!(with_the_edit[0], with_the_mod[0], "how long the game keeps a month is the mod's to say");
    becomes(&with_the_mod, &with_the_edit);
    std::fs::write(&defines, before).unwrap();
    becomes(&with_the_edit, &with_the_mod);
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
    let installed = game.join("mods").join(recorder::MOD);
    for changed in [false, true] {
        let (always, used) = (format!("always-{changed}"), format!("used-{changed}"));
        if changed {
            let names = installed.join("localisation/english/zz_mod_l_english.yml");
            let edited = std::fs::read_to_string(&names).unwrap().replace("Bexmark", "Bexland");
            std::fs::write(&names, edited).unwrap();
        }
        let wanted = LOOKED_UP.map(|dataset| read(&always, dataset));
        read(&used, "world.countries");
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(installed.join("common/defines/00_defines.lua")).unwrap();
        assert_ne!(LOOKED_UP.map(|dataset| read(&used, dataset)), wanted, "some of these read the held file");
        drop(held);
        assert_eq!(LOOKED_UP.map(|dataset| read(&used, dataset)), wanted, "what was worked out while it could not be read does not stay, with a mod changed: {changed}");
    }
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
    assert!(!before.is_empty() && before.len() == wanted.len(), "both widgets show their rows without the game too: {before:?} {wanted:?}");
    assert_ne!(before, wanted, "but not by name");
    app("changed", &["app", "settings", "--set", &format!("folders.game={}", game.display())]);
    app("changed", &["app", "click", "Export Page"]);
    app("changed", &["app", "key", "Escape"]);
    for _ in 0..400 {
        let now = shown("changed");
        if now == wanted {
            break;
        }
        assert!(now.len() == before.len() && now.iter().zip(before.iter().zip(&wanted)).all(|(now, (before, wanted))| now == before || now == wanted), "a row is the one before or the one after, and none goes blank: {now:?}");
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
    use app_details::io::{Reader, attach_shards, open_shard, open_watched_immediate_in, refresh_analytics};
    use dashboard_engine::live::{Ask, Generation};
    use recorder_forms::recorded::{OpenControl, Refreshed, refresh};
    use replay::campaign::recorded::Threads;
    use std::sync::{Arc, Mutex};

    app_shell::install();
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-page-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let (recording, game, away) = (root.0.join("page.battleplan"), root.0.join("game"), root.0.join("away"));
    let month = dataset::definitions::game_start_hour("1936.2.1").unwrap();
    recorder::Campaign::relying_on_the_installation(&root.0).uninterrupted(&recording, month - 2..month + 2);
    let complete = recorder_forms::local_cache::recording_fingerprint(&replay::campaign::file::open_reading(&recording).unwrap(), None);
    let saved = |cache: &Path| -> BTreeMap<String, Vec<u8>> {
        let files = std::fs::read_dir(cache.join(&complete)).into_iter().flatten().map(|entry| entry.unwrap().path());
        let any_order = |file: &Path| file.extension().is_some_and(|kind| kind == "form") || file.file_name().is_some_and(|name| name.to_string_lossy().starts_with("header-"));
        let content = |file: &Path| if any_order(file) { Vec::new() } else { std::fs::read(file).unwrap() };
        files.filter(|file| file.extension().is_some()).map(|file| (file.file_name().unwrap().to_string_lossy().into_owned(), content(&file))).collect()
    };
    let open = |cache: &Path| {
        let (opened, reader) = open_watched_immediate_in(&recording, &Default::default(), Some(cache), || Ok(())).unwrap();
        (opened.branches[0].id, reader)
    };
    let by_row: std::collections::BTreeSet<String> = recorder_forms::decl::written()
        .filter(|(decl, registration)| registration.chain() && decl.not_live.is_none() && recorder_forms::kind_of(decl, *registration) == recording_format::FormKind::Points)
        .flat_map(|(_, registration)| recorder_forms::instances(registration.descriptor()))
        .map(|instance| recorder_forms::form_name(&instance))
        .take(6)
        .collect();
    let ask = |page: &Reader, branch: u64| -> Vec<String> {
            let live = page.native().live(branch).unwrap();
            let instances = LOOKED_UP.iter().chain(&["land.losses-month-totals"]).flat_map(|dataset| recorder_forms::instances(catalogue::dataset(dataset).unwrap().descriptor()));
            instances
                .map(|instance| match live.answer(&[Ask { instance: instance.clone(), at: live.at(month + 1) }], &Generation::new(0)).remove(0) {
                    Ok(answer) => format!("{instance}: {:?}", answer.state.table.rows().iter().map(|row| (row.key.as_str(), &row.cells)).collect::<Vec<_>>()),
                    Err(why) => format!("{instance}: {why:?}"),
                })
                .collect()
    };
    let worked_out = |cache: &Path, branch: u64, page: Reader| {
        ask(&page, branch);
        let by_row = by_row.clone();
        let primary = page.native().reader().primary_file().unwrap();
        let shown = Arc::new(Mutex::new(page));
        let show = Arc::clone(&shown);
        let control = OpenControl {
            cache_root: Some(cache.to_owned()),
            on_shard_ready: Some(Arc::new(move |path: PathBuf, groups: Vec<String>| {
                let mut page = show.lock().unwrap();
                let shard = open_shard(&primary, &path, groups.clone()).expect("a finished file is shown");
                *page = attach_shards(&page, std::slice::from_ref(&shard)).unwrap();
                let rows: Vec<String> = groups.into_iter().filter(|name| by_row.contains(name)).collect();
                page.native().keep_rows(shard.folder(), &rows, &Generation::new(0));
            })),
            ..OpenControl::default()
        };
        assert!(matches!(refresh(&recording, Threads::Global, &control, || {}, None), Ok(Refreshed::Updated { .. })));
        drop(control);
        let page = Arc::into_inner(shown).unwrap().into_inner().unwrap();
        (ask(&page, branch), page)
    };
    let with = |game: &Path, work: &mut dyn FnMut()| content_reader_layers::with_install_dirs(game.to_owned(), game.join("user"), work);

    let (used, always) = (root.0.join("used"), root.0.join("always"));
    let (mut page, mut kept) = (None, Default::default());
    with(&away, &mut || {
        let (branch, opened) = open(&used);
        page = Some((branch, worked_out(&used, branch, opened).1));
    });
    assert_eq!(saved(&used).into_keys().collect::<Vec<_>>(), Vec::<String>::new(), "nothing made without the game is among the complete results");
    with(&game, &mut || {
        let (branch, opened) = page.take().unwrap();
        let control = OpenControl { cache_root: Some(used.clone()), ..OpenControl::default() };
        let opened = Arc::new(opened);
        let refreshed = refresh_analytics(&recording, &Mutex::new(Arc::clone(&opened)), &Default::default(), &control, true, || {}).unwrap();
        let Ok((_, page)) = refreshed else { panic!("the analytics are worked out again") };
        page.native().keep_rows(page.native().results_folder().unwrap(), &by_row.iter().cloned().collect::<Vec<_>>(), &Generation::new(0));
        assert_eq!(page.content_generation(), opened.content_generation() + 1, "it is another content");
        assert!(page.current_countries(branch).is_some(), "and its countries are read before it is shown");
        let shown = ask(&page, branch);
        let (branch, opened) = open(&always);
        assert_eq!(shown, worked_out(&always, branch, opened).0, "the open page shows what one that always had the game shows");
        let (branch, again) = open(&always);
        assert!(again.countries(branch).is_ok());
        assert_eq!(shown, ask(&again, branch), "and what that one shows when it is opened again");
        kept = (saved(&used), saved(&always));
        let named = |cache: &Path| {
            let (branch, page) = open(cache);
            let mut countries = page.countries(branch).unwrap().at(month + 1);
            countries.sort_by_key(|country| country.sort_key());
            countries
        };
        assert_eq!(named(&used), named(&always), "the saved headers name the same countries");
    });
    let (used, always) = kept;
    assert!(used.keys().any(|name| name.ends_with(".form")) && always.keys().any(|name| name.ends_with(".rows")), "complete results are saved: {:?} {:?}", used.keys(), always.keys());
    let wrong: Vec<_> = used.iter().filter(|(name, bytes)| always.get(*name) != Some(bytes)).map(|(name, _)| (name, always.contains_key(name))).collect();
    assert!(wrong.is_empty(), "each is what a page that always had the game saves: {wrong:?} of {:?}", always.keys());
    assert!(used.keys().any(|name| name.ends_with(".rows")), "rows are kept beside them: {:?}", used.keys());
}

#[test]
fn an_open_page_that_is_held_keeps_its_content_when_the_game_folders_change_after_that() {
    app_shell::install();
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-hold-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let (recording, game, away) = (root.0.join("hold.battleplan"), root.0.join("game"), root.0.join("away"));
    recorder::Campaign::relying_on_the_installation(&root.0).uninterrupted(&recording, 0..2);
    let before = (away.clone(), away.join("user"));
    content_reader_layers::set_install_dirs(before.0.clone(), before.1.clone());
    let open = || app_details::io::open_watched_immediate_in(&recording, &Default::default(), Some(&root.0.join("cache")), || Ok(())).unwrap();
    let ((opened, held), (_, free)) = (open(), open());
    let months = |page: &app_details::io::Reader| page.native().facts(opened.branches[0].id).unwrap().definitions.define_i32("NGame", "COMBAT_LOG_MAX_MONTHS").ok();
    assert_eq!((months(&held), months(&free)), (None, None), "the figure is the mod's to say");
    held.native().hold_content(&before);
    content_reader_layers::set_install_dirs(game.clone(), game.join("user"));
    for page in [&held, &free] {
        page.native().facts(opened.branches[0].id).unwrap().definitions.release_caches();
    }
    assert_eq!((months(&held), months(&free)), (None, Some(7)), "only the page that is not held takes the new folders");
}

#[test]
fn what_was_worked_out_without_the_game_is_shown_first_when_the_campaign_is_opened_again() {
    use recorder_forms::rebuild::Demand;
    use recorder_forms::recorded::{OpenControl, Refreshed, refresh};
    use replay::campaign::recorded::Threads;
    use std::sync::{Arc, Mutex};

    app_shell::install();
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-again-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let (recording, away) = (root.0.join("again.battleplan"), root.0.join("away"));
    recorder::Campaign::relying_on_the_installation(&root.0).uninterrupted(&recording, 0..24);
    let forms: Vec<String> = recorder_forms::cache::all_group_names().into_iter().filter(|name| !name.contains('?')).take(3).collect();
    let [one, two, missing] = &forms[..] else { panic!("there are three forms to work out: {forms:?}") };
    for (page, other) in [(one, two), (two, one)] {
        let derived = |wanted: &[&String]| {
            let shown = Arc::new(Mutex::new(Vec::<(bool, Vec<String>)>::new()));
            let sink = Arc::clone(&shown);
            let control = OpenControl {
                wanted_groups: Some(wanted.iter().map(|name| (*name).clone()).collect()),
                cache_root: Some(root.0.join(page)),
                demand: Arc::new(Demand::of([page.clone()].into())),
                on_shard_ready: Some(Arc::new(move |path: PathBuf, groups: Vec<String>| sink.lock().unwrap().push((path.extension().is_some_and(|kind| kind == "form"), groups)))),
                ..OpenControl::default()
            };
            let refreshed = content_reader_layers::with_install_dirs(away.clone(), away.join("user"), || refresh(&recording, Threads::Global, &control, || {}, None));
            assert!(matches!(refreshed, Ok(Refreshed::Updated { .. })));
            let shown = shown.lock().unwrap().clone();
            shown
        };
        derived(&[page]);
        derived(&[other]);
        let expected = [(true, vec![page.clone()]), (true, vec![other.clone()]), (false, vec![missing.clone()])];
        assert_eq!(derived(&[page, other, missing]), expected, "what was kept is shown before the rest is made, the page's own first");
    }
}

#[test]
fn a_dataset_that_says_it_reads_no_content_is_not_handed_any() {
    use dataset::{Facts, Registration};
    use std::sync::Arc;

    app_shell::install();
    let kept_content = |registration: Registration| {
        recorder_forms::instances(registration.descriptor()).iter().any(|instance| {
            let facts = Facts::default();
            let kept = || Arc::strong_count(&facts.definitions) > 1 || Arc::strong_count(&facts.groups) > 1;
            match registration {
                Registration::Chain(dataset) => {
                    let _open = (dataset.open)(instance, &facts);
                    kept()
                }
                Registration::Stream(dataset) => {
                    let _open = (dataset.open)(instance, &facts);
                    kept()
                }
            }
        })
    };
    let (reading, not_reading): (Vec<Registration>, Vec<Registration>) = catalogue::datasets().partition(|registration| registration.descriptor().content);
    let handed = |of: &[Registration]| of.iter().filter(|registration| kept_content(**registration)).map(|registration| registration.descriptor().name).collect::<Vec<_>>();
    assert_eq!(handed(&not_reading), Vec::<&str>::new(), "these keep the game's definitions or unit groups, so they can answer from them, and say that they read no content");
    assert!(handed(&reading).contains(&"production.produced"), "a dataset that reads content is seen to keep it");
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
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-reread-{}", std::process::id())));
    let (first, second) = ("common/ideas/zz_first.txt", "common/ideas/zz_second.txt");
    let files = [(first, "ideas = { }"), (second, "ideas = { hidden_ideas = { } }")];
    let installed = Installed::new(&root.0, &files, |_| {});
    for (last, changed) in [(&[first][..], first), (&[first, second], second)] {
        for (file, text) in files {
            std::fs::write(installed.options.game_dir.join(file), text).unwrap();
        }
        let content = installed.mount();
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
        std::fs::write(installed.options.game_dir.join(changed), "ideas = { changed = { } }").unwrap();
        let refused = again(&[first]).expect_err("a file that changed since the last build is refused, even one this build does not read");
        assert!(refused.to_string().contains("changed"), "{refused}");
    }
}

fn files_hashed(game: &Path, user: &Path, cache: &Path) -> u64 {
    let options = content_reader_layers::GatherOptions { game_dir: game.to_owned(), user_dir: user.to_owned(), cache_dir: cache.to_owned(), dlc_order: Some(Vec::new()) };
    content_reader_layers::gather(&options).unwrap().stats.files_read
}

fn with_wrong_hashes_of_earlier_versions(saved: &Path, cache: &Path) -> [PathBuf; 2] {
    use content_reader_layers::disk_cache::{KeyHasher, read_verified, write_verified};
    const WRONG: [u8; 32] = [7; 32];
    let key = || {
        let mut key = KeyHasher::new();
        key.update_str("content hashes");
        key.finish()
    };
    let now = read_verified(saved, 4, key()).expect("the hashes just saved");
    let (mut third, mut second, mut dated) = (now[..8].to_vec(), Vec::new(), 0u64);
    let mut at = 8;
    while at < now.len() {
        let name_end = at + 4 + u32::from_le_bytes(now[at..at + 4].try_into().unwrap()) as usize;
        let name = std::str::from_utf8(&now[at + 4..name_end]).unwrap();
        third.extend_from_slice(&now[at..name_end]);
        third.push(if now[name_end] == 1 { 0 } else { 2 });
        third.extend_from_slice(&now[name_end + 1..name_end + 41]);
        third.extend_from_slice(&WRONG);
        if let Ok(meta) = std::fs::metadata(name) {
            let modified = meta.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap();
            second.extend_from_slice(&now[at..name_end]);
            second.extend_from_slice(&meta.len().to_le_bytes());
            second.extend_from_slice(&modified.as_secs().to_le_bytes());
            second.extend_from_slice(&modified.subsec_nanos().to_le_bytes());
            second.extend_from_slice(&WRONG);
            dated += 1;
        }
        at = name_end + 73;
    }
    assert!(dated > 0, "the earlier file names files of the game");
    let earlier = ["content-hashes-v2.bin", "content-hashes-v3.bin"].map(|name| cache.join(name));
    std::fs::create_dir_all(cache).unwrap();
    std::fs::write(&earlier[0], [b"HOI4HC\x00\x02".as_slice(), &dated.to_le_bytes(), &second].concat()).unwrap();
    write_verified(&earlier[1], 3, key(), &third).unwrap();
    earlier
}

#[test]
fn saved_hashes_are_taken_only_from_this_version_and_no_program_waits_for_another() {
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-hashes-{}", std::process::id())));
    let files = mod_files(&root.0);
    let installed = Installed::new(&root.0, &files.each_ref().map(|(file, text)| (*file, text.as_str())), |_| {});
    let (game, user) = (installed.options.game_dir.clone(), installed.options.user_dir);
    let cache = root.0.join("hashes");
    let saved = || std::fs::read(cache.join("content-hashes-v4.bin")).ok();
    let read = || {
        let (told, hears) = std::sync::mpsc::channel();
        let (game, user, cache) = (game.clone(), user.clone(), cache.clone());
        std::thread::spawn(move || told.send(files_hashed(&game, &user, &cache)));
        hears.recv_timeout(std::time::Duration::from_secs(60)).expect("no program waits for the one that is saving")
    };
    std::fs::create_dir_all(&cache).unwrap();

    let writing = std::fs::File::create(cache.join("content-hashes.lock")).unwrap();
    writing.lock().unwrap();
    let all = read();
    assert!(all > 0 && saved().is_none(), "while another program saves, the game is hashed without the file");
    assert_eq!((read(), saved()), (0, None), "and nothing is hashed twice meanwhile");
    writing.unlock().unwrap();
    assert_eq!(read(), 0);
    let kept = saved().expect("the hashes are saved at the next chance");

    let updated = root.0.join("updated");
    let earlier = with_wrong_hashes_of_earlier_versions(&cache.join("content-hashes-v4.bin"), &updated);
    assert_eq!(files_hashed(&game, &user, &updated), all, "what an earlier version saved is not believed");
    assert!(earlier.iter().all(|earlier| !earlier.exists()), "and is cleared away");

    let names = |bytes: &[u8], name: &[u8]| bytes.windows(name.len()).any(|at| at == name);
    assert!(names(&kept, b"zz_ideas.txt"));
    std::fs::write(root.0.join("game/user/dlc_load.json"), r#"{"enabled_mods":[],"disabled_dlcs":[]}"#).unwrap();
    std::fs::remove_dir_all(root.0.join("game/mods/zz")).unwrap();
    std::fs::create_dir_all(root.0.join("game/common/ideas")).unwrap();
    std::fs::write(root.0.join("game/common/ideas/new.txt"), "ideas = { }").unwrap();
    assert!(read() > 0, "a new file is hashed");
    let kept = saved().unwrap();
    assert!(names(&kept, b"new.txt"), "and its hash is saved at once");
    assert!(!names(&kept, b"zz_ideas.txt"), "while what is no longer installed is forgotten");
}

#[test]
fn the_app_the_command_line_and_the_recorder_keep_their_hashes_in_one_place() {
    app_shell::install();
    let shared = dashboard_core::config::Config::content_cache_dir_in(platform::process()).unwrap();
    assert_eq!(replay_settings::recorder_settings::content_cache_directory(), shared, "the recorder names the app's folder");

    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-one-place-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let (recording, game, data) = (root.0.join("one.battleplan"), root.0.join("game"), root.0.join("data"));
    recorder::Campaign::relying_on_the_installation(&root.0).uninterrupted(&recording, 0..2);
    common::save_folders(&data, &game, &game.join("user"));
    let mut asked = recorder::command(&root.0);
    asked.args(["data", "read"]).arg(&recording).args(["politics.idea-names", "--hour", "1", "--data"]).arg(&data);
    readings(&recorder::envelope(&asked.output().expect("the program starts")));

    let place = platform::Folders::under(&data, &data).content_cache().unwrap();
    assert!(place.join("content-hashes-v4.bin").is_file(), "the command line keeps them where the app with this profile does");
    let user = game.join("user");
    assert!(files_hashed(&game, &user, &place) < files_hashed(&game, &user, &root.0.join("clean")), "and another program goes on from there");
}

const MOD_IDEAS: &str = "mods/zz/common/ideas/zz_ideas.txt";

fn mod_files(root: &Path) -> [(&'static str, String); 3] {
    let folder = root.join("game/mods/zz").display().to_string().replace('\\', "/");
    [
        ("user/mod/zz.mod", format!("name=\"zz\"\npath=\"{folder}\"\n")),
        ("user/dlc_load.json", r#"{"enabled_mods":["mod/zz.mod"],"disabled_dlcs":[]}"#.to_owned()),
        (MOD_IDEAS, "ideas = { zz_a = { } }".to_owned()),
    ]
}

fn let_the_file_clock_move_on(folder: &Path) {
    let probe = folder.join("clock");
    let now = || {
        std::fs::write(&probe, "tick").unwrap();
        std::fs::metadata(&probe).unwrap().modified().unwrap()
    };
    let before = now();
    while now() <= before {}
    std::fs::remove_file(&probe).unwrap();
}

fn dated(file: &Path, date: std::time::SystemTime) {
    std::fs::File::options().write(true).open(file).unwrap().set_modified(date).unwrap();
}

#[test]
fn a_mod_file_changed_behind_the_same_size_and_date_is_noticed() {
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-replaced-{}", std::process::id())));
    let files = mod_files(&root.0);
    let installed = Installed::new(&root.0, &files.each_ref().map(|(file, text)| (*file, text.as_str())), |_| {});
    let file = root.0.join("game").join(MOD_IDEAS);
    let changed = || installed.mount().changed.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(changed(), [""; 0], "nothing changed since the recording");
    assert_eq!(changed(), [""; 0], "and the saved hashes still say so");

    let before = std::fs::metadata(&file).unwrap();
    let ways: [(&str, fn(&Path, &str)); 2] = [
        ("another file moved over it", |file, text| {
            let other = file.with_extension("other");
            std::fs::write(&other, text).unwrap();
            std::fs::rename(other, file).unwrap();
        }),
        ("written in place", |file, text| std::fs::write(file, text).unwrap()),
    ];
    for (way, replace) in ways {
        let standing = installed.mount();
        standing.layers.validate_generation().unwrap_or_else(|error| panic!("{way}: a mount stands while nothing changes: {error}"));
        let_the_file_clock_move_on(&root.0);
        replace(&file, "ideas = { zz_b = { } }");
        dated(&file, before.modified().unwrap());
        assert!(standing.layers.validate_generation().is_err(), "{way}: a mount is over once a file it took on trust has changed");
        let after = std::fs::metadata(&file).unwrap();
        assert_eq!((after.len(), after.modified().unwrap()), (before.len(), before.modified().unwrap()), "size and date give nothing away");
        let found = changed();
        assert!(matches!(&found[..], [one] if one.starts_with("Mod ") && one.contains("zz")), "{way}: the mod is named as changed: {found:?}");
        let_the_file_clock_move_on(&root.0);
        replace(&file, "ideas = { zz_a = { } }");
        dated(&file, before.modified().unwrap());
        assert_eq!(changed(), [""; 0], "{way}: the recorded bytes are back");
    }

    let other = root.0.join("game/another-name.txt");
    std::fs::hard_link(&file, &other).unwrap();
    assert_eq!(changed(), [""; 0], "a second name changes nothing");
    let_the_file_clock_move_on(&root.0);
    std::fs::write(&other, "ideas = { zz_b = { } }").unwrap();
    dated(&other, before.modified().unwrap());
    let found = changed();
    assert!(matches!(&found[..], [one] if one.starts_with("Mod ") && one.contains("zz")), "written through its other name: {found:?}");
}

#[test]
fn a_second_load_names_the_files_a_visual_mod_supplied_like_the_first() {
    use content_reader_layers::content::visual::{Choice, RecordedMod, apply, installed};

    let sprite = |texture: &str| format!("spriteTypes = {{\n\tspriteType = {{\n\t\tname = \"GFX_zz_bird\"\n\t\ttexturefile = \"gfx/interface/{texture}.dds\"\n\t}}\n}}\n");
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-look-{}", std::process::id())));
    let look = format!("name=\"look\"\npath=\"{}\"\n", root.0.join("game/mods/look").display().to_string().replace('\\', "/"));
    let (files, plain, shown) = (mod_files(&root.0), sprite("zz_plain"), sprite("zz_shown"));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(file, text)| (*file, text.as_str()))
        .chain([("user/mod/look.mod", look.as_str()), ("interface/zz_birds.gfx", plain.as_str()), ("mods/look/interface/zz_birds.gfx", shown.as_str())])
        .collect();
    let campaign = Installed::new(&root.0, &files, |_| {});
    let load = || {
        let (mut content, cancel) = (campaign.mount(), std::sync::atomic::AtomicBool::new(false));
        let mods = installed(&campaign.options, &cancel).unwrap();
        let look = mods.iter().find(|found| found.name == "look").unwrap_or_else(|| panic!("the visual mod is installed: {mods:?}"));
        let recorded: Vec<RecordedMod> = campaign.identity.mods.iter().map(|recorded| RecordedMod { id: recorded.id.clone(), name: recorded.display_name.clone() }).collect();
        apply(&mut content.layers, &campaign.options, &[Choice { id: look.id.clone(), name: look.name.clone() }], &recorded, &cancel).unwrap();
        content.layers.set_cache_dir(&campaign.options.cache_dir);
        let registry = content.layers.artwork("sprites", content_reader_gui::gui::native::resources::Registry::load_object_layers_kept).unwrap();
        let bird = format!("{:?}", registry.sprite(b"GFX_zz_bird"));
        let mut notes = Vec::new();
        content.layers.read_warnings().append_to(&mut notes);
        (bird, notes)
    };
    let first = load();
    assert!(first.1.iter().any(|note| note.contains("look (1)")), "the mod's file is named: {:?}", first.1);
    let saved = (0..100_000).any(|_| {
        std::thread::yield_now();
        campaign.kept("gui").iter().any(|file| file.extension() == Some(OsStr::new("bin")))
    });
    assert!(saved, "the sprites are saved");
    assert_eq!(load(), first, "and named again when the sprites come from the saved data");
}

#[test]
fn a_file_still_being_written_is_never_read_as_the_file_it_was() {
    use std::io::{Seek as _, Write as _};

    const FLAG: &str = "mods/zz/gfx/flags/ZZZ.tga";
    for (recording, file, carries_its_scripts) in [("scripts", MOD_IDEAS, false), ("artwork", FLAG, true)] {
        let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-writing-{recording}-{}", std::process::id())));
        let files = mod_files(&root.0);
        let files: Vec<(&str, &str)> = files.iter().map(|(file, text)| (*file, text.as_str())).chain([(FLAG, "zz_a")]).collect();
        let installed = Installed::recorded(&root.0, &files, |_| {}, carries_its_scripts);
        let asked = file.strip_prefix("mods/zz/").unwrap();
        let first = files.iter().find(|(name, _)| *name == file).unwrap().1.to_owned();
        let saved = |content: &content_reader_layers::content::ResolvedContent, name: &str| {
            content.layers.cached_content("zz", name, 1, |layers| Ok(layers.read(asked).map_or_else(|error| error.to_string(), |bytes| String::from_utf8_lossy(&bytes).into_owned())))
        };
        assert_eq!(saved(&installed.mount(), "before").unwrap(), first, "{recording}: nothing is written yet");

        let mut writer = std::fs::File::options().write(true).open(root.0.join("game").join(file)).unwrap();
        for write in ["zz_b", "zz_c"] {
            let text = first.replace("zz_a", write);
            let_the_file_clock_move_on(&root.0);
            writer.rewind().unwrap();
            writer.write_all(text.as_bytes()).unwrap();
            let mut outdated = 0;
            let content = loop {
                let content = installed.mount();
                let held = content.layers.read(asked).unwrap();
                assert_eq!(&held[..], text.as_bytes(), "{recording}, {write}: only what the file holds now is read");
                assert_eq!(saved(&content, write).unwrap(), text, "{recording}, {write}: also after the mount has met the change");
                let Err(error) = content.layers.admit_generation() else {
                    break content;
                };
                assert!(!installed.kept("zz").iter().any(|file| file.file_name().unwrap().to_string_lossy().starts_with(write)), "{recording}, {write}: a mount that met a change saves nothing after it");
                drop(held);
                assert!(error.to_string().contains("changed"), "{recording}, {write}: {error}");
                outdated += 1;
                assert!(outdated < 2, "{recording}, {write}: the next mount asks the file itself");
            };
            let changed: Vec<String> = content.changed.iter().map(ToString::to_string).collect();
            assert!(
                matches!(&changed[..], [one] if one.starts_with("Mod ") && one.contains("zz")) || carries_its_scripts && changed.is_empty(),
                "{recording}, {write}: a mod whose scripts are read from the installed game is named as changed: {changed:?}"
            );
            content.layers.validate_generation().expect("and that mount stands");
        }

        let_the_file_clock_move_on(&root.0);
        writer.rewind().unwrap();
        writer.write_all(first.as_bytes()).unwrap();
        drop(writer);
        let content = installed.mount();
        assert!(content.changed.is_empty(), "{recording}: the recorded bytes are back");
        assert_eq!(saved(&content, "zz_b").unwrap(), first, "{recording}: nothing was saved under the file as it was");
    }
}

#[test]
fn a_mod_that_gains_or_loses_a_file_is_read_as_it_is_now() {
    type Change = (&'static str, Option<&'static str>, fn(&Path, &str), &'static str);

    const NAMES: [&str; 2] = ["asked.dds", "later.dds"];
    let changes: [Change; 4] = [
        ("added", Some("beside-"), |folder, name| std::fs::write(folder.join(name), "the mod's").unwrap(), "the mod's"),
        ("removed", Some(""), |folder, name| std::fs::remove_file(folder.join(name)).unwrap(), "the game's"),
        ("renamed", Some("beside-"), |folder, name| std::fs::rename(folder.join(format!("beside-{name}")), folder.join(name)).unwrap(), "the mod's"),
        (
            "folder added",
            None,
            |folder, name| {
                std::fs::create_dir_all(folder).unwrap();
                std::fs::write(folder.join(name), "the mod's").unwrap();
            },
            "the mod's",
        ),
    ];
    for (drive, folder) in [("known", "gfx/models/zz"), ("known", "gfx/interface/zz"), ("unknown", "gfx/models/zz"), ("unknown", "gfx/interface/zz")] {
        for (change, held, apply, wanted) in &changes {
            for when in ["closed", "listed", "open", "loading"] {
                let case = format!("{drive} drive, {folder}, {change} while {when}");
                let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-gains-{}-{}", std::process::id(), case.replace(['/', ',', ' '], "-"))));
                let files = mod_files(&root.0);
                let in_game = NAMES.map(|name| format!("{folder}/{name}"));
                let in_mod: Vec<String> = held.iter().flat_map(|prefix| NAMES.map(|name| format!("mods/zz/{folder}/{prefix}{name}"))).collect();
                let files: Vec<(&str, &str)> = files
                    .iter()
                    .map(|(file, text)| (*file, text.as_str()))
                    .chain(in_game.iter().map(|file| (file.as_str(), "the game's")))
                    .chain(in_mod.iter().map(|file| (file.as_str(), "the mod's")))
                    .collect();
                let installed = Installed::new(&root.0, &files, |game| {
                    if drive == "unknown" {
                        content_reader_layers::content::take_for_an_unknown_drive(game).unwrap();
                    }
                });
                let read = |content: &content_reader_layers::content::ResolvedContent, name: &str| {
                    let _generation = content.layers.enter_generation();
                    String::from_utf8(content.layers.read_uncovered(&format!("{folder}/{name}")).unwrap().to_vec()).unwrap()
                };
                let before = if *held == Some("") { "the mod's" } else { "the game's" };
                let apply = || NAMES.map(|name| apply(&root.0.join("game/mods/zz").join(folder), name));
                let mut standing = installed.mount();
                let load = (when == "loading").then(|| standing.layers.enter_load());
                if when != "listed" {
                    assert_eq!(read(&standing, "asked.dds"), before, "{case}: before");
                }
                if when == "open" {
                    standing.layers.admit_generation().unwrap_or_else(|error| panic!("{case}: nothing changed yet: {error}"));
                }
                let_the_file_clock_move_on(&root.0);
                apply();
                if load.is_some() {
                    read(&standing, "later.dds");
                    assert!(standing.layers.admit_generation().is_err(), "{case}: the end of the load notices at once");
                } else if when != "closed" {
                    assert_eq!(&read(&standing, "later.dds"), wanted, "{case}: a file this mount had not asked for");
                }
                drop(load);
                drop(standing);
                let fresh = installed.mount();
                assert_eq!(NAMES.map(|name| read(&fresh, name)), [*wanted; 2], "{case}: after");
            }
        }
    }
}

#[test]
fn campaigns_with_other_versions_of_a_mod_each_keep_their_saved_data() {
    use content_reader_layers::disk_cache;

    const IDEAS: &str = "common/ideas/zz_ideas.txt";
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-saved-{}", std::process::id())));
    let files = mod_files(&root.0);
    let files = files.each_ref().map(|(file, text)| (*file, text.as_str()));
    let old = Installed::new(&root.0, &files, |_| {});
    let game = root.0.join("game");
    let loaded = |campaign: &Installed, game: &Path| {
        let content = campaign.mount_from(game);
        let layers = &content.layers;
        let place = layers.saved().unwrap().entry("derived", "map_regions");
        let mut built = false;
        let text = disk_cache::load_or_build_serde(Some(place), &layers.standing(), 1, disk_cache::Digest::of(layers.context_digest()), || {
            built = true;
            Ok(layers.read(IDEAS).map(|text| String::from_utf8(text.to_vec()).unwrap()).unwrap_or_default())
        });
        disk_cache::flush_async();
        (text.unwrap(), built)
    };

    let (first, second) = ("ideas = { zz_a = { } }".to_owned(), "ideas = { zz_b = { } }".to_owned());
    assert_eq!(loaded(&old, &game), (first, true));
    let_the_file_clock_move_on(&root.0);
    std::fs::write(game.join(MOD_IDEAS), &second).unwrap();
    let new = Installed::of(&game, &files, false);
    assert_eq!(loaded(&new, &game), (second.clone(), true), "a campaign on another version of the mod has its own");
    assert_eq!(loaded(&old, &game), (second.clone(), true), "the mod was updated under the old campaign");
    let nowhere = root.0.join("nowhere");
    let without_the_game = loaded(&old, &nowhere).0;
    assert_ne!(without_the_game, second, "a reader without the game has what it can read");
    for _ in 0..2 {
        assert_eq!(loaded(&new, &game), (second.clone(), false), "opened in turns, none builds again");
        assert_eq!(loaded(&old, &game), (second.clone(), false));
        assert_eq!(loaded(&old, &nowhere), (without_the_game.clone(), false));
    }
    let settled = |game: &Path| old.mount_from(game).layers.saved().unwrap().recorded_entry("localisation", "packed");
    assert_eq!(settled(&nowhere), settled(&game), "what the recording settles on its own has one place, with the game and without it");
}

const FOREIGN: &[u8] = b"original";

fn put(file: PathBuf, bytes: &[u8]) -> PathBuf {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, bytes).unwrap();
    file
}

fn ours() -> Vec<u8> {
    content_reader_layers::disk_cache::encode_frame(1, content_reader_layers::disk_cache::Digest::of([7; 32]), b"data")
}

fn below(folder: &Path) -> BTreeMap<PathBuf, std::time::SystemTime> {
    let (mut folders, mut found) = (vec![folder.to_owned()], BTreeMap::new());
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                found.extend(std::fs::metadata(&path).and_then(|file| file.modified()).ok().map(|written| (path, written)));
            }
        }
    }
    found
}

fn copied(from: &Path, to: &Path) {
    for file in below(from).keys() {
        let copy = to.join(file.strip_prefix(from).unwrap());
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::copy(file, copy).unwrap();
    }
}

fn lock_of(state: &Path) -> String {
    let names: Vec<&str> = state.iter().skip_while(|name| *name != "stacks").skip(1).map(|name| name.to_str().unwrap()).collect();
    blake3::hash(names.join("/").as_bytes()).to_hex()[..3].to_owned()
}

fn state_of(content: &content_reader_layers::content::ResolvedContent) -> PathBuf {
    content.layers.saved().unwrap().entry("derived", "map_regions").parent().unwrap().parent().unwrap().to_owned()
}

fn tidied(content: &content_reader_layers::content::ResolvedContent) -> (PathBuf, bool) {
    use content_reader_layers::disk_cache;

    let (layers, mut built) = (&content.layers, false);
    let place = layers.saved().unwrap().entry("derived", "map_regions");
    disk_cache::load_or_build_serde(Some(place), &layers.standing(), 1, disk_cache::Digest::of(layers.context_digest()), || {
        built = true;
        Ok(String::new())
    })
    .unwrap();
    layers.saved().unwrap().tidy_after_the_first_picture();
    disk_cache::flush_async();
    (state_of(content), built)
}

#[test]
fn what_was_saved_for_files_from_before_an_update_goes_once_nobody_uses_it_and_nothing_else_does() {
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-outdated-{}", std::process::id())));
    let files = mod_files(&root.0);
    let campaign = Installed::new(&root.0, &files.each_ref().map(|(file, text)| (*file, text.as_str())), |_| {});
    let game = root.0.join("game");
    let open = campaign.mount();
    let (before, _) = tidied(&open);
    let foreign = [
        put(before.join("derived/own.bin"), FOREIGN), put(before.join("derived/.tmp.001.002"), &ours()), put(before.join("derived/.tmp.1.2"), FOREIGN), put(before.join("derived/.tmp.1.4"), b""),
        put(before.join("derived/deeper/map.bin"), &ours()), put(before.join("own.txt"), FOREIGN), put(before.parent().unwrap().join("own.txt"), FOREIGN),
        put(before.with_file_name("installed-mine").join("derived/map.bin"), &ours()),
    ];
    let left_behind = put(before.join("derived/.tmp.1.3"), &ours()[..20]);

    let updated = campaign.updated(&game, &before);
    let (after, _) = tidied(&updated);
    assert_ne!(before, after);
    assert!(before.join("derived/map_regions.bin").exists(), "a map that is still open keeps its files");
    drop(open);
    let (away, _) = tidied(&campaign.mount_from(&root.0.join("nowhere")));
    assert!(before.join("derived/map_regions.bin").exists() && after.exists(), "a reader without the game removes nothing");
    assert_eq!(tidied(&updated), (after.clone(), false));
    for gone in [before.join("derived/map_regions.bin"), left_behind] {
        assert!(!gone.exists(), "nobody uses it any more: {}", gone.display());
    }
    assert!(after.join("derived/map_regions.bin").exists() && away.join("derived/map_regions.bin").exists());
    for file in &foreign {
        assert!(file.exists(), "{} is not ours to remove", file.display());
    }

    let (newest, _) = tidied(&campaign.updated(&game, &after));
    assert_ne!(newest, after);
    assert_eq!(tidied(&updated), (after, false), "a clean-up of an older load");
    assert!(newest.join("derived/map_regions.bin").exists(), "leaves what came after it");
}

#[test]
fn two_installations_keep_what_the_other_one_uses() {
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-two-games-{}", std::process::id())));
    let files = mod_files(&root.0);
    let campaign = Installed::new(&root.0, &files.each_ref().map(|(file, text)| (*file, text.as_str())), |_| {});
    let (game, other) = (root.0.join("game"), root.0.join("other"));
    copied(&game, &other);
    std::fs::create_dir_all(other.join("common/ideas")).unwrap();
    std::fs::write(other.join("common/ideas/zz_only_here.txt"), "ideas = { }").unwrap();
    let (first, _) = tidied(&campaign.mount_from(&game));
    let (second, _) = tidied(&campaign.mount_from(&other));
    assert_ne!(first, second, "their files differ");
    for _ in 0..2 {
        assert_eq!(tidied(&campaign.mount_from(&game)), (first.clone(), false), "used in turns, neither builds again");
        assert_eq!(tidied(&campaign.mount_from(&other)), (second.clone(), false));
    }
    let (updated, _) = tidied(&campaign.updated(&game, &first));
    assert_ne!(updated, first);
    assert!(!first.exists(), "what was saved before the update goes, but these files are left of it: {:#?}", below(&first));
    assert!(second.join("derived/map_regions.bin").exists(), "the installation that was not updated keeps its own, but has: {:#?}", below(&second));
}

#[test]
fn nothing_is_saved_or_read_without_the_lock() {
    const NAMES: &str = "mods/zz/localisation/english/zz_l_english.yml";
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-lock-{}", std::process::id())));
    let files = mod_files(&root.0);
    let files: Vec<(&str, &str)> = files.iter().map(|(file, text)| (*file, text.as_str())).chain([(NAMES, "\u{feff}l_english:\n zz_bird:0 \"Kestrel\"\n")]).collect();
    let campaign = Installed::new(&root.0, &files, |_| {});
    let names = || {
        let content = campaign.mount();
        content_reader_localisation::localisation::read_cached(&content.layers, "english", &campaign.options.cache_dir).unwrap();
        content.layers.saved().is_some()
    };
    drop(campaign.mount());
    let locks: Vec<PathBuf> = below(&campaign.options.cache_dir.join("map-cache/stacks/.locks")).into_keys().collect();
    let [lock] = &locks[..] else { panic!("one folder, one lock: {locks:?}") };
    assert_eq!(lock.file_name().unwrap(), &*lock_of(&state_of(&campaign.mount())));
    let removing = std::fs::File::options().write(true).open(lock).unwrap();
    removing.lock().unwrap();
    assert!(!names(), "a map that meets the clean-up at work does not wait");
    assert!(campaign.kept("localisation").is_empty(), "and the names are not saved behind its back");
    removing.unlock().unwrap();
    assert!(names());
    let content = campaign.mount();
    assert_eq!(campaign.kept("localisation").len(), 1);
    assert!(removing.try_lock().is_err(), "whoever has the content open holds the lock");
    drop(content);
    assert!(removing.try_lock().is_ok());
    assert_eq!(std::fs::metadata(lock).unwrap().len(), 0);
}

#[test]
fn nothing_is_removed_where_a_link_leads_elsewhere() {
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-links-{}", std::process::id())));
    let files = mod_files(&root.0);
    let campaign = Installed::new(&root.0, &files.each_ref().map(|(file, text)| (*file, text.as_str())), |_| {});
    let (state, _) = tidied(&campaign.mount());
    let (stack, cache) = (state.parent().unwrap().to_owned(), campaign.options.cache_dir.clone());
    let game = state.file_name().unwrap().to_str().unwrap().rsplit_once('-').unwrap().1;
    let outdated = (0_u64..).map(|files| stack.join(format!("installed-{files:016x}-{game}"))).find(|outdated| lock_of(outdated) != lock_of(&state)).unwrap();
    copied(&state, &outdated);
    let data = outdated.join("derived").join("map_regions.bin");
    let map_cache = cache.join("map-cache");
    for (round, link) in [outdated.join("derived"), outdated.clone(), stack, map_cache.join("stacks"), map_cache, cache].iter().enumerate() {
        let elsewhere = root.0.join(format!("elsewhere-{round}"));
        std::fs::rename(link, &elsewhere).unwrap();
        crate::acceptance::link_folder(link, &elsewhere);
        tidied(&campaign.mount());
        assert!(data.exists(), "a link at {}", link.display());
        #[cfg(windows)]
        std::fs::remove_dir(link).unwrap();
        #[cfg(not(windows))]
        std::fs::remove_file(link).unwrap();
        std::fs::rename(&elsewhere, link).unwrap();
    }
    tidied(&campaign.mount());
    assert!(!outdated.exists(), "without a link it goes");
}

#[test]
fn after_a_game_update_the_map_loads_and_one_state_is_left_which_another_campaign_finds() {
    use crate::common::map::{Session, another_campaign, world};

    let session = Session::new("map-after-an-update");
    let states = || {
        let mut states = BTreeMap::<PathBuf, BTreeMap<PathBuf, std::time::SystemTime>>::new();
        for (file, written) in below(&session.folder) {
            if let Some(state) = file.ancestors().find(|folder| folder.is_dir() && folder.file_name().is_some_and(|name| name.to_string_lossy().starts_with("installed-"))) {
                states.entry(state.to_owned()).or_default().insert(file.clone(), written);
            }
        }
        states
    };
    let until = |what: &str, done: &dyn Fn() -> bool| {
        for _ in 0..60 {
            if done() {
                return;
            }
            session.ok(&["app", "wait", "--seconds", "1"]);
        }
        panic!("{what}: {:#?}\n{}", states(), session.log_tail());
    };
    let has_models = |files: &BTreeMap<PathBuf, std::time::SystemTime>| files.keys().any(|file| file.extension() == Some(OsStr::new("bin")) && file.parent().is_some_and(|folder| folder.ends_with("mesh")));
    let stop = || {
        session.ok(&["session", "stop", "--all"]);
        for lock in below(&session.folder).into_keys().filter(|file| file.parent().is_some_and(|folder| folder.ends_with("stacks/.locks"))) {
            let used_by_the_session = std::fs::File::options().write(true).open(lock).unwrap();
            used_by_the_session.lock().unwrap();
            used_by_the_session.unlock().unwrap();
        }
    };
    let (first, second) = (session.folder.join("first.battleplan"), session.folder.join("second.battleplan"));
    let game = world(&first);
    another_campaign(&second, &game);

    session.open(&game, &first);
    session.loaded(0, &[]);
    until("the first load saves", &|| states().values().any(has_models));
    stop();
    let before = states();
    let [(old, _)] = &before.iter().collect::<Vec<_>>()[..] else { panic!("one state is saved: {before:#?}") };

    let (shaders, away) = (game.game_dir.join("gfx").join("FX"), session.folder.join("shaders-away"));
    std::fs::rename(&shaders, &away).unwrap();
    session.open(&game, &first);
    session.refused();
    stop();
    assert_eq!(states().get(*old), before.get(*old), "a load that fails removes nothing");
    std::fs::rename(&away, &shaders).unwrap();

    std::fs::write(game.game_dir.join("gfx").join("interface").join("zz_new_with_the_update.dds"), "an update's new picture").unwrap();
    session.open(&game, &first);
    session.loaded(0, &[]);
    until("one state is left, with the data of the files installed now", &|| {
        let saved = states();
        saved.len() == 1 && saved.iter().all(|(state, files)| state != *old && has_models(files))
    });
    stop();
    let updated = states();

    session.open(&game, &second);
    session.loaded(0, &[]);
    stop();
    assert_eq!(states(), updated, "another campaign with the same mods finds every file and writes none");
}

#[test]
fn layers_of_no_recording_keep_one_file_that_the_next_one_replaces() {
    const NAMES: &str = "mods/zz/localisation/english/zz_l_english.yml";
    let text = |name: &str| format!("\u{feff}l_english:\n zz_bird:0 \"{name}\"\n");
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-recorder-{}", std::process::id())));
    let (files, first) = (mod_files(&root.0), text("Kestrel"));
    let files: Vec<(&str, &str)> = files.iter().map(|(file, text)| (*file, text.as_str())).chain([(NAMES, first.as_str())]).collect();
    let installed = Installed::new(&root.0, &files, |_| {});
    let cache = installed.options.cache_dir.clone();
    let bird = || {
        let options = content_reader_layers::GatherOptions { game_dir: installed.options.game_dir.clone(), user_dir: installed.options.user_dir.clone(), cache_dir: cache.clone(), dlc_order: Some(Vec::new()) };
        let layers = content_reader_layers::gather(&options).unwrap().layers;
        let names = content_reader_localisation::localisation::read_cached(&layers, "english", &cache).unwrap();
        names.get("zz_bird").map(str::to_owned)
    };
    assert_eq!(bird().as_deref(), Some("Kestrel"));
    let saved = installed.kept("localisation");
    assert_eq!(saved, [cache.join("map-cache/localisation/packed.bin")]);
    let before = std::fs::read(&saved[0]).unwrap();
    let_the_file_clock_move_on(&root.0);
    std::fs::write(root.0.join("game").join(NAMES), text("Kite")).unwrap();
    assert_eq!(bird().as_deref(), Some("Kite"));
    assert_eq!(installed.kept("localisation"), saved, "the mod's update adds no second file, since nothing would remove the first");
    assert_ne!(std::fs::read(&saved[0]).unwrap(), before);
}

#[test]
fn a_load_saves_nothing_until_its_end_has_stood() {
    const FOLDER: &str = "gfx/models/zz";
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-staged-{}", std::process::id())));
    let files = mod_files(&root.0);
    let (in_game, in_mod) = (format!("{FOLDER}/asked.dds"), format!("mods/zz/{FOLDER}/other.dds"));
    let files: Vec<(&str, &str)> = files.iter().map(|(file, text)| (*file, text.as_str())).chain([(in_game.as_str(), "the game's"), (in_mod.as_str(), "the mod's")]).collect();
    let installed = Installed::new(&root.0, &files, |_| {});
    let kept = |wanted: &str| installed.kept("zz").iter().filter(|file| file.to_string_lossy().ends_with(wanted)).count();
    let build = |layers: &content_reader_layers::ResolvedLayers, name: &str| {
        layers.cached_content("zz", name, 1, |layers| Ok(String::from_utf8(layers.read_uncovered(&in_game)?.to_vec()).unwrap())).unwrap()
    };
    let beside = |layers: &content_reader_layers::ResolvedLayers, name: &str| std::thread::scope(|scope| scope.spawn(|| build(layers, name)).join().unwrap());

    let mut content = installed.mount();
    let load = content.layers.enter_load();
    assert_eq!((build(&content.layers, "staged"), beside(&content.layers, "beside")), ("the game's".to_owned(), "the game's".to_owned()));
    assert_eq!(kept(".bin"), 0, "the load has not ended yet, on whatever thread it was built");
    content.layers.validate_generation().expect("a question about the files");
    assert_eq!(kept(".bin"), 0, "ends nothing");
    let_the_file_clock_move_on(&root.0);
    std::fs::write(root.0.join("game/mods/zz").join(FOLDER).join("asked.dds"), "the mod's").unwrap();
    assert!(content.layers.end_load().is_err(), "a file the load had called absent is there");
    drop(load);
    assert_eq!(beside(&content.layers, "late"), "the mod's");
    assert_eq!(kept(""), 0, "a refused load leaves nothing behind, and its mount saves nothing more");

    let mut content = installed.mount();
    let load = content.layers.enter_load();
    assert_eq!(build(&content.layers, "staged"), "the mod's", "and the next one does not find it");
    content.layers.end_load().unwrap();
    assert_eq!((kept(".bin"), kept("")), (1, 1), "a load that stood is saved");
    drop(load);
}

#[test]
fn a_cancelled_load_takes_only_its_own_saves_with_it_and_a_late_one_of_a_good_load_is_kept() {
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-owners-{}", std::process::id())));
    let files = mod_files(&root.0);
    let installed = Installed::new(&root.0, &files.each_ref().map(|(file, text)| (*file, text.as_str())), |_| {});
    let shared = installed.mount();
    let save = |layers: &content_reader_layers::ResolvedLayers, name: &str| layers.cached_content("zz", name, 1, |_| Ok(name.to_owned())).unwrap();
    let kept = || {
        let mut names: Vec<String> = installed.kept("zz").iter().map(|file| file.file_name().unwrap().to_string_lossy().split('-').next().unwrap().to_owned()).collect();
        names.sort();
        names
    };

    let (mut cancelled, mut good) = (shared.clone(), shared.clone());
    let load = cancelled.layers.enter_load();
    save(&cancelled.layers, "cancelled");
    save(&shared.layers, "inside");
    std::thread::scope(|scope| scope.spawn(|| save(&shared.layers, "window")).join().unwrap());
    assert_eq!(kept().last().map(String::as_str), Some("window"), "what a window saves beside the load does not wait for it");
    let (hold, held) = std::sync::mpsc::channel::<()>();
    let encoded = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let lazily = |layers: &content_reader_layers::ResolvedLayers, name: &str, encode: Box<dyn FnOnce() -> Option<Vec<u8>> + Send>| {
        let key = content_reader_layers::disk_cache::Digest::of([1; 32]);
        layers.cached_bytes_lazy("zz", name, 1, key, |_| Ok(()), |()| Some(encode), |_| None).unwrap();
    };
    let (start, started) = std::sync::mpsc::channel::<()>();
    let slow = Box::new(move || {
        start.send(()).unwrap();
        held.recv().unwrap();
        Some(Vec::new())
    });
    std::thread::scope(|scope| scope.spawn(|| lazily(&shared.layers, "slow", slow)).join().unwrap());
    let seen = std::sync::Arc::clone(&encoded);
    lazily(&cancelled.layers, "waiting", Box::new(move || {
        seen.store(true, std::sync::atomic::Ordering::Release);
        Some(Vec::new())
    }));
    started.recv().unwrap();
    drop(load);
    hold.send(()).unwrap();
    save(&cancelled.layers, "after");
    assert_eq!(kept(), ["slow", "window"], "the cancelled load leaves nothing, not even what its own thread saved through other layers, and takes nothing of other threads with it");
    assert!(!encoded.load(std::sync::atomic::Ordering::Acquire), "what still waited is not even encoded");

    let load = good.layers.enter_load();
    save(&good.layers, "good");
    good.layers.end_load().unwrap();
    drop(load);
    save(&good.layers, "late");
    assert_eq!(kept(), ["good", "late", "slow", "window"], "a worker that finishes after a good load still saves");
}

#[test]
fn a_load_that_takes_the_files_as_they_stand_reads_what_is_there_and_saves_nothing() {
    const FOLDER: &str = "gfx/models/zz";
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-stands-{}", std::process::id())));
    let files = mod_files(&root.0);
    let (in_game, in_mod) = (format!("{FOLDER}/asked.dds"), format!("mods/zz/{FOLDER}/other.dds"));
    let files: Vec<(&str, &str)> = files.iter().map(|(file, text)| (*file, text.as_str())).chain([(in_game.as_str(), "the game's"), (in_mod.as_str(), "the mod's")]).collect();
    let installed = Installed::new(&root.0, &files, |_| {});
    let mut content = installed.mount();
    let saved = |layers: &content_reader_layers::ResolvedLayers| {
        layers.cached_content("zz", "stands", 1, |layers| Ok(String::from_utf8(layers.read_uncovered(&in_game)?.to_vec()).unwrap())).unwrap()
    };
    let load = content.layers.enter_load_as_it_stands();
    assert_eq!(&content.layers.read_uncovered(&format!("{FOLDER}/other.dds")).unwrap()[..], b"the mod's");
    std::fs::write(root.0.join("game/mods/zz").join(FOLDER).join("asked.dds"), "the mod's").unwrap();
    std::fs::write(root.0.join("game").join(MOD_IDEAS), "ideas = { zz_b = { } }").unwrap();
    assert_eq!(saved(&content.layers), "the mod's", "a file added during the load is read");
    assert_eq!(&content.layers.read("common/ideas/zz_ideas.txt").unwrap()[..], b"ideas = { zz_b = { } }", "and so is one that was rewritten");
    content.layers.admit_generation().expect("its end compares nothing");
    drop(load);
    assert!(content.layers.admit_generation().is_err(), "nothing else is opened on that mount");
    assert_eq!(installed.kept("zz").len(), 0, "nothing of it is saved");
    assert_eq!(saved(&installed.mount().layers), "the mod's");
    assert_eq!(installed.kept("zz").len(), 1, "as any other mount's is");
}

#[test]
fn a_campaign_that_stays_open_reads_the_files_updated_under_it() {
    use app_shell::native::{Native, campaign};

    let updated = |file: &Path, change: &dyn Fn(Vec<u8>) -> Vec<u8>| {
        let (before, date) = (std::fs::read(file).unwrap(), std::fs::metadata(file).unwrap().modified().unwrap());
        let after = change(before.clone());
        assert_eq!(after.len(), before.len());
        std::fs::write(file, after).unwrap();
        dated(file, date);
    };

    app_shell::install();
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-open-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let recording = root.0.join("flags.battleplan");
    let game = crate::common::map::world(&recording);
    let open = Native::open(&recording, campaign(&recording).unwrap(), &Default::default()).unwrap();
    let artwork = app_content::art::read_native(open.native.recorded(), &game.game_dir, &game.user_dir, &root.0.join("art"));
    let flag = |tag: &str| artwork.flag(&format!("flag-chain/1/{tag}"), [1, 1]).map(|image| image.rgba).map_err(|missing| missing.reason);
    assert_eq!(flag("ZZA"), Ok(vec![120, 60, 30, 255]), "the page shows one flag");
    updated(&game.game_dir.join("gfx/flags/ZZB.tga"), &|mut bytes| {
        let colour = bytes.len() - 4;
        bytes[colour..].copy_from_slice(&[200, 100, 50, 255]);
        bytes
    });
    assert_eq!(flag("ZZB"), Ok(vec![50, 100, 200, 255]), "another page asks for a flag that was updated since: it is not missing");
    assert_eq!(flag("ZZA"), Ok(vec![120, 60, 30, 255]), "and the first one still shows");

    let recording = root.0.join("names.battleplan");
    recorder::Campaign::relying_on_the_installation(&root.0).uninterrupted(&recording, 0..2);
    let game = root.0.join("game");
    content_reader_layers::with_install_dirs(game.clone(), game.join("user"), || {
        let open = Native::open(&recording, campaign(&recording).unwrap(), &Default::default()).unwrap();
        let facts = open.native.facts(open.recording.branches[0].id).unwrap();
        let _ = facts.definitions.equipment_type_icon("zz_kit", Some("ZZB"));
        updated(&game.join("mods/zz/localisation/english/zz_mod_l_english.yml"), &|bytes| String::from_utf8(bytes).unwrap().replace("Bexmark", "Newmark").into_bytes());
        let name = facts.names.get("ZZB").unwrap();
        assert!(matches!(name.as_deref(), Some("Bexmark" | "Newmark")), "a name whose file was updated is not missing: {name:?}");
        assert_eq!(facts.names.get("ZZA").unwrap().as_deref(), Some("Zedland"), "nor is any other");
    });
}

#[test]
fn a_file_with_an_impossible_date_leaves_its_mod_mounted() {
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-dates-{}", std::process::id())));
    let files = mod_files(&root.0);
    let before_unix = std::time::Duration::from_secs(if cfg!(windows) { 11_644_473_599 } else { 315_619_200 });
    let installed = Installed::new(&root.0, &files.each_ref().map(|(file, text)| (*file, text.as_str())), |game| {
        std::fs::write(game.join("mods/zz/readme.txt"), "unpacked").unwrap();
        for file in [MOD_IDEAS, "mods/zz/readme.txt"] {
            dated(&game.join(file), std::time::UNIX_EPOCH - before_unix);
        }
    });
    for mount in ["first", "second"] {
        let content = installed.mount();
        assert!(content.changed.is_empty(), "{mount} mount: nothing changed");
        assert!(content.layers.unproven_paths().is_empty(), "{mount} mount: nothing is withheld");
        assert_eq!(&content.layers.read("common/ideas/zz_ideas.txt").unwrap()[..], b"ideas = { zz_a = { } }", "{mount} mount: the mod's own file answers");
    }
}
