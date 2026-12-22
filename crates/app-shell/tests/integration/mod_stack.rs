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
        use content_reader_layers::content::facts::{Source, write, write_manifest_only};

        app_shell::install();
        dashboard_base::test_fixtures::game::enter();
        let _ = std::fs::remove_dir_all(root);
        let game = root.join("game");
        for (file, text) in files {
            std::fs::create_dir_all(game.join(file).parent().unwrap()).unwrap();
            std::fs::write(game.join(file), text).unwrap();
        }
        prepare(&game);
        let user: Vec<(&str, &str)> = files.iter().copied().filter(|(file, _)| file.starts_with("user/")).collect();
        let (options, identity) = dashboard_base::test_fixtures::game_folder(&game, &user);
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
        let pack = content_reader_layers::content::facts::Pack::open(self.pack.clone(), 0, self.pack.len() as u64).unwrap();
        content_reader_layers::playback(&self.identity, Ok(std::sync::Arc::new(pack)), &self.options).unwrap()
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
                content_reader_layers::disk_cache::flush_async();
                let kept = std::fs::read_dir(installed.options.cache_dir.join("map-cache/zz")).unwrap();
                assert!(!kept.into_iter().any(|entry| entry.unwrap().file_name().to_string_lossy().starts_with(write)), "{recording}, {write}: a mount that met a change saves nothing after it");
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
                let standing = installed.mount();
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
fn a_load_saves_nothing_until_its_end_has_stood() {
    const FOLDER: &str = "gfx/models/zz";
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-staged-{}", std::process::id())));
    let files = mod_files(&root.0);
    let (in_game, in_mod) = (format!("{FOLDER}/asked.dds"), format!("mods/zz/{FOLDER}/other.dds"));
    let files: Vec<(&str, &str)> = files.iter().map(|(file, text)| (*file, text.as_str())).chain([(in_game.as_str(), "the game's"), (in_mod.as_str(), "the mod's")]).collect();
    let installed = Installed::new(&root.0, &files, |_| {});
    let kept = |wanted: &str| {
        content_reader_layers::disk_cache::flush_async();
        let folder = std::fs::read_dir(installed.options.cache_dir.join("map-cache/zz"));
        folder.into_iter().flatten().filter(|entry| entry.as_ref().unwrap().file_name().to_string_lossy().ends_with(wanted)).count()
    };
    let build = |layers: &content_reader_layers::ResolvedLayers, name: &str| {
        layers.cached_content("zz", name, 1, |layers| Ok(String::from_utf8(layers.read_uncovered(&in_game)?.to_vec()).unwrap())).unwrap()
    };
    let beside = |layers: &content_reader_layers::ResolvedLayers, name: &str| std::thread::scope(|scope| scope.spawn(|| build(layers, name)).join().unwrap());

    let content = installed.mount();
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

    let content = installed.mount();
    let load = content.layers.enter_load();
    assert_eq!(build(&content.layers, "staged"), "the mod's", "and the next one does not find it");
    content.layers.end_load().unwrap();
    assert_eq!((kept(".bin"), kept("")), (1, 1), "a load that stood is saved");
    drop(load);
}

#[test]
fn a_load_that_takes_the_files_as_they_stand_reads_what_is_there_and_saves_nothing() {
    const FOLDER: &str = "gfx/models/zz";
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-stands-{}", std::process::id())));
    let files = mod_files(&root.0);
    let (in_game, in_mod) = (format!("{FOLDER}/asked.dds"), format!("mods/zz/{FOLDER}/other.dds"));
    let files: Vec<(&str, &str)> = files.iter().map(|(file, text)| (*file, text.as_str())).chain([(in_game.as_str(), "the game's"), (in_mod.as_str(), "the mod's")]).collect();
    let installed = Installed::new(&root.0, &files, |_| {});
    let content = installed.mount();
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
    content_reader_layers::disk_cache::flush_async();
    assert!(!installed.options.cache_dir.join("map-cache/zz").exists(), "nothing of it is saved");
    assert_eq!(saved(&installed.mount().layers), "the mod's");
    content_reader_layers::disk_cache::flush_async();
    assert!(installed.options.cache_dir.join("map-cache/zz").exists(), "as any other mount's is");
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
