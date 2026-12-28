use crate::tell::{Lines, Tell, answer, answered, bit, digest_of, list, made, maybe, yes};
use replay_files::recording_files as files;
use replay_settings::exit::{Applied, EXIT, Exit, Receipt, What};
use replay_settings::publication;
use replay_settings::recorder_settings::{CampaignChoice, NextLoad, RecorderSettings};
use replay_settings::shared_folders::{SharedFolders, Store};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

const SETTINGS: [&str; 26] = [
    r#""recordEveryCampaign":false"#,
    r#""recordEveryCampaign": "yes""#,
    r#""autoSave" : false"#,
    r#""showAfterSave":true"#,
    r#""firstSaveSeen":false"#,
    r#""firstSaveSeen":true"#,
    r#""startWithReplay":null"#,
    r#""startWithReplay":false"#,
    r#""campaigns":{}"#,
    r#""campaigns":{"A1":{"record":true,"next":"newFile","folder":"Sub","flag":"x\u00e9\n"},"b":{}}"#,
    r#""campaigns":{"a":{"next":"else"}}"#,
    r#""campaigns":[]"#,
    r#""campaigns":{"k":{"record":null,"folder":null},"a":{"next":{"newFile":null}}}"#,
    r#""campaigns":{"k":[true,"continue",null,"f"]}"#,
    r#""campaigns":{"k":{"record":1}}"#,
    r#""campaigns":{"k":{"flag":"a","flag":"b"}}"#,
    r#""chosenNames":[{"folder":"C:\\R","campaign":"AB"},{"folder":"C:/r","campaign":"cd","more":1}]"#,
    r#""chosenNames":[{"folder":1}]"#,
    r#""chosenNames":{}"#,
    r#""chosenNames":[{"campaign":"x"}]"#,
    r#""chosenNames":[["C:/x","y"]]"#,
    r#""chosenNames":[]"#,
    r#""unknown":[1,{"a":[]},null,1.5e3,"\ud83d\ude00"]"#,
    r#""saveFolder":"C:\\Old","earlierSaveFolders":["C:/old","D:\\More","rel"]"#,
    r#""userFolder":"C:\\User","saveFolder":"rel""#,
    r#""earlierSaveFolders":[5]"#,
];

const FOLDERS: [&str; 15] = [
    r#""version":1"#,
    r#""version":1"#,
    r#""version":1"#,
    r#""version":2"#,
    r#""version":"1""#,
    r#""version":-1"#,
    r#""recordings":"C:\\Rec""#,
    r#""recordings":"relative""#,
    r#""recordings":"c:/a""#,
    r#""recordings":null"#,
    r#""earlierRecordings":["C:\\A","b","C:/a","D:\\"]"#,
    r#""earlierRecordings":[]"#,
    r#""user":"D:/U""#,
    r#""user":5"#,
    r#""other":{"x":[true,false]}"#,
];

fn document(seed: u64, pieces: &[&str]) -> String {
    let members: Vec<&str> = (0..made(seed, 1) % 6).map(|at| pieces[(made(seed, 2 + at) % pieces.len() as u64) as usize]).collect();
    let mut text = format!("{{{}}}", members.join(", "));
    match made(seed, 20) % 9 {
        0 => {
            let mut at = (made(seed, 21) % (text.len() as u64 + 1)) as usize;
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            text.truncate(at);
        }
        1 => text.push_str(" ,"),
        2 => text = "[true,false]".to_owned(),
        3 => text = text.replace(',', ",\n\t"),
        _ => {}
    }
    text
}

fn said<V, R>(applied: &io::Result<Applied<V, R>>) -> String {
    match applied {
        Ok(applied) => format!("done {}", maybe(applied.warning.as_ref())),
        Err(why) => format!("!{why}"),
    }
}

fn read(path: &Path) -> String {
    fs::read(path).map_or_else(|_| "nothing".to_owned(), |bytes| format!("{} {:016x}", bytes.len(), digest_of(&bytes)))
}

fn inside(folder: &Path, out: &mut Lines) {
    let mut names: Vec<String> = fs::read_dir(folder).map(|all| all.map(|entry| entry.expect("an entry").file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    for name in names {
        let path = folder.join(&name);
        out.say(format!("  {name} {}", if path.is_dir() { "folder".to_owned() } else { read(&path) }));
    }
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub fn files_of(options: &[String], folder: &str, inputs: &str) -> String {
    let mut tell = Tell::new(options);
    let root = Path::new(folder);
    let _ = fs::remove_dir_all(root);
    fs::create_dir_all(root).expect("a folder");
    for seed in 0..60_u64 {
        let at = format!("seed {seed}");
        tell.topic(&at, "recorder", |out| (0..5).for_each(|round| recorder(out, &root.join("recorder").join("settings.json"), seed * 10 + round)));
        tell.topic(&at, "folders", |out| (0..5).for_each(|round| folders(out, root, seed * 10 + round)));
    }
    tell.topic("0", "exit", |out| exits(out, &root.join("exit")));
    tell.topic("0", "recordings", |out| recordings(out, &root.join("recordings"), Path::new(inputs)));
    tell.out
}

fn change(settings: &mut RecorderSettings, seed: u64) -> bool {
    match made(seed, 30) % 5 {
        0 => settings.auto_save = !settings.auto_save,
        1 => {
            settings.campaigns.insert("a".to_owned(), CampaignChoice::default());
        }
        2 => {
            settings.campaigns.insert(format!("c{}", seed % 3), CampaignChoice { record: Some(seed % 2 == 0), next: NextLoad::NewFile, folder: Some("In".to_owned()), flag: None });
        }
        3 => return settings.choose_name(Path::new("c:/R"), "Ab", seed % 2 == 0),
        _ => return settings.choose_name(Path::new("D:\\Neu\u{e9}"), "zz", true),
    }
    false
}

fn recorder(out: &mut Lines, path: &Path, seed: u64) {
    fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    if made(seed, 40) % 7 == 0 {
        let _ = fs::remove_file(path);
    } else if made(seed, 40) % 3 != 0 {
        fs::write(path, document(seed, &SETTINGS)).expect("a file");
    }
    match RecorderSettings::load_from(path) {
        Err(why) => out.say(format!("!{why}")),
        Ok(held) => {
            out.say(serde_json::to_string_pretty(&held).expect("a text"));
            for campaign in ["A1", "a", "b", "k", "c0", "c1"] {
                out.say(format!("{} {}", bit(held.records_campaign(campaign)), shown(&held.campaign_folder(Path::new("C:\\root"), campaign))));
            }
            out.say(format!("{} {}", bit(held.name_chosen(Path::new("C:\\r"), b"aB")), bit(held.name_chosen(Path::new("C:\\x"), b"y"))));
        }
    }
    if made(seed, 41) % 3 == 0 {
        out.say(yes(&RecorderSettings::hold_at(path, |held| held.show_saved())));
    }
    let applied = RecorderSettings::update_at(path, |settings| change(settings, seed));
    out.say(format!("{} {}", said(&applied), maybe(applied.as_ref().ok().map(|applied| bit(applied.result)))));
    inside(path.parent().expect("a folder"), out);
}

fn folders(out: &mut Lines, root: &Path, seed: u64) {
    let store = Store { path: root.join("shared").join("folders.json"), recorder: root.join("shared").join("old.json"), default_recordings: PathBuf::from("C:\\Default") };
    fs::create_dir_all(root.join("shared")).expect("a folder");
    match made(seed, 50) % 4 {
        0 => {
            let _ = fs::remove_file(&store.path);
        }
        1 | 2 => fs::write(&store.path, document(seed, &FOLDERS)).expect("a file"),
        _ => {}
    }
    match made(seed, 51) % 4 {
        0 => {
            let _ = fs::remove_file(&store.recorder);
        }
        1 | 2 => fs::write(&store.recorder, document(seed + 5000, &SETTINGS)).expect("a file"),
        _ => {}
    }
    let told = |folders: &SharedFolders| serde_json::to_string_pretty(folders).expect("a text");
    out.say(answer(&store.peek().map(|held| told(&held))));
    match store.read() {
        Err(why) => out.say(format!("!{why}")),
        Ok(held) => {
            out.say(format!("{} {}", bit(held.migrated), held.warnings.join("|")));
            let mut own = held.folders.clone();
            let default = &store.default_recordings;
            out.say(format!("{} {}", shown(&store.effective_recordings(&own)), list(own.session_roots(default).iter().map(|path| shown(path)))));
            out.say(format!("roots {}", list(own.session_roots(Path::new("c:/A")).iter().map(|path| shown(path)))));
            out.say(bit(own.keep_session_root(PathBuf::from(["C:/A", "E:\\New", "c:\\default"][(seed % 3) as usize]), default)));
            out.say(told(&own));
            own.forget_recordings(Path::new("c:\\a"));
            out.say(answer(&own.choose_recordings(PathBuf::from(["D:/More", "rel", "C:\\DEFAULT"][(seed / 3 % 3) as usize]), default).map(|()| "chosen")));
            out.say(told(&own));
        }
    }
    let chosen = store.choose_recordings(PathBuf::from(["C:\\One", "C:\\Two", "rel"][(made(seed, 52) % 3) as usize]));
    out.say(said(&chosen));
    let changed = store.change(|folders| {
        if seed % 4 == 0 {
            return Err(io::Error::other("not today"));
        }
        folders.user = Some(PathBuf::from("D:\\Game"));
        Ok(())
    });
    out.say(said(&changed));
    out.say(bit(store.stamp().is_some()));
    inside(&root.join("shared"), out);
}

fn admitted(held: &io::Result<Receipt<'_>>) -> String {
    match held {
        Ok(receipt) => format!("{:?}", receipt.what()),
        Err(why) => format!("!{why}"),
    }
}

fn exits(out: &mut Lines, folder: &Path) {
    let _ = &EXIT;
    let all = [What::Change, What::Export, What::Install, What::Recording, What::WaitingRecording, What::Recovery];
    for first in all {
        for second in all {
            let exit = Exit::new();
            let one = exit.admit(first);
            let two = exit.admit(second);
            out.say(format!("{} {} {} {:?}", admitted(&one), admitted(&two), exit.count(second), exit.held()));
            let more = one.as_ref().expect("the first").split();
            drop(one);
            drop(two);
            out.say(format!("{} {}", exit.count(first), bit(exit.empty_within(Duration::from_millis(5)))));
            out.say(format!("{} {} {}", bit(exit.seal()), bit(exit.seal()), bit(exit.sealed())));
            exit.wait_sealed();
            out.say(admitted(&exit.admit(second)));
            drop(more);
            out.say(format!("{} {}", bit(exit.empty_within(Duration::from_millis(5))), list(exit.notices())));
        }
    }
    let exit = Exit::new();
    let leave = exit.admit(What::Export).expect("leave");
    let path = folder.join("deep").join("one.txt");
    for text in ["first", "second"] {
        out.say(said(&leave.replace(&path, |file| io::Write::write_all(file, text.as_bytes()))));
    }
    inside(&folder.join("deep"), out);
    let stage = folder.join("deep").join("two.part");
    fs::write(&stage, "third").expect("a file");
    out.say(said(&leave.replace_staged(&stage, &path)));
    fs::write(&stage, "fourth").expect("a file");
    out.say(said(&leave.replace_staged(&stage, &stage)));
    let missing = folder.join("deep").join("missing.part");
    out.say(said(&leave.replace_staged(&missing, &path)));
    inside(&folder.join("deep"), out);
    for (name, times) in [("Export.csv", 3), ("plain", 2), (".hidden", 2), ("a.b.c", 2)] {
        for _ in 0..times {
            fs::write(&stage, "fifth").expect("a file");
            let applied = leave.publish_distinct(&stage, &folder.join("out").join(name));
            out.say(format!("{} {}", said(&applied), applied.map_or_else(|_| "-".to_owned(), |applied| shown(&applied.value))));
        }
    }
    out.say(said(&leave.publish_distinct(&missing, &folder.join("out").join("x"))));
    inside(&folder.join("out"), out);
    out.say(answered(&exit.under_lock(&folder.join("locks").join("a.lock"), What::Change, |receipt| Ok(Some(format!("{:?}", receipt.what()))))));
}

fn found(held: &io::Result<files::Found>) -> String {
    match held {
        Ok(held) => list(held.iter().map(|(campaign, paths)| format!("{}={}", String::from_utf8_lossy(campaign), list(paths.iter().map(|path| shown(path)))))),
        Err(why) => format!("!{why}"),
    }
}

fn recordings(out: &mut Lines, folder: &Path, inputs: &Path) {
    out.say(found(&files::recordings(folder)));
    out.say(answered(&files::recording_of(folder, b"x").map(|path| path.map(|path| shown(&path)))));
    fs::create_dir_all(folder).expect("a folder");
    let copies = [("fixture6", "One"), ("fixture8", "Two"), ("open8", "Three"), ("loads8", "Four"), ("joined7", "Five")];
    for (input, name) in copies {
        fs::copy(inputs.join(format!("{input}.battleplan")), folder.join(format!("{name}.battleplan"))).expect("a copy");
    }
    fs::write(folder.join("empty.battleplan"), "").expect("a file");
    fs::write(folder.join("junk.BATTLEPLAN"), "this is no recording at all, not even a short one").expect("a file");
    fs::write(folder.join("other.txt"), "text").expect("a file");
    fs::create_dir_all(folder.join("sub.battleplan")).expect("a folder");
    let whole = fs::read(folder.join("One.battleplan")).expect("a recording");
    fs::write(folder.join("cut.battleplan"), &whole[..whole.len() / 2]).expect("a file");
    fs::write(folder.join("short.battleplan"), &whole[..9]).expect("a file");
    let names = ["One", "Two", "Three", "Four", "Five", "empty", "junk", "cut", "short", "missing"];
    let mut campaigns = vec![b"nobody".to_vec()];
    for name in names {
        let path = folder.join(format!("{name}.battleplan"));
        let campaign = files::campaign_of(&path);
        out.say(format!("{name} {} {}", answered(&campaign.as_ref().map(|held| held.as_ref().map(|held| String::from_utf8_lossy(held)))), yes(&files::uncommitted(&path))));
        campaigns.extend(campaign.ok().flatten());
    }
    out.say(found(&files::recordings(folder)));
    match files::listing(folder) {
        Ok(held) => out.say(list(held.iter().map(|(path, length, _)| format!("{}:{length}", shown(path))))),
        Err(why) => out.say(format!("!{why}")),
    }
    for campaign in &campaigns {
        let upper = campaign.to_ascii_uppercase();
        out.say(answer(&files::recordings_of(folder, &upper).map(|paths| list(paths.iter().map(|path| shown(path))))));
        out.say(answered(&files::recording_of(folder, campaign).map(|path| path.map(|path| shown(&path)))));
    }
    let shown_path = |held: &io::Result<PathBuf>| match held {
        Ok(path) => shown(path),
        Err(why) => format!("!{why}"),
    };
    let one = folder.join("One.battleplan");
    out.say(shown_path(&files::unique_path(folder, "One", Some(&one))));
    out.say(shown_path(&files::unique_path(folder, "One", None)));
    out.say(shown_path(&files::unique_path(folder, "Neu", None)));
    let named = files::rename(&one, "Two");
    out.say(shown_path(&named));
    let named = named.expect("a name");
    out.say(shown_path(&files::rename(&named, "Two")));
    let again = files::rename(&folder.join("missing.battleplan"), "Else");
    out.say(shown_path(&again));
    let held = publication::open_to_rename(&named).expect("a held file");
    let moved = files::rename_held(&held, &named, "Three");
    drop(held);
    out.say(shown_path(&moved));
    let stray = folder.join("stray.tmp");
    fs::write(&stray, "bytes").expect("a file");
    out.say(shown_path(&files::place_new(&stray, folder, "Four")));
    out.say(shown_path(&files::place_new(&stray, folder, "Four")));
    out.say(shown_path(&files::publish_new(folder, "Four", |file| io::Write::write_all(file, b"written"))));
    out.say(shown_path(&files::publish_new(folder, "Four", |_| Err(io::Error::other("no more ink")))));
    let first = files::NamesLock::wait(folder).expect("the lock");
    out.say(bit(files::NamesLock::try_now(folder).expect("an answer").is_some()));
    drop(first);
    out.say(bit(files::NamesLock::try_now(folder).expect("an answer").is_some()));
    out.say(shown(&publication::unsaved_path(folder, "abc")));
    let unsaved = publication::create_unsaved_folder(folder).expect("a folder");
    out.say(shown(&unsaved));
    let known = campaigns.get(1).map(|campaign| String::from_utf8_lossy(campaign).into_owned()).unwrap_or_default();
    let other = campaigns.get(2).map(|campaign| String::from_utf8_lossy(campaign).into_owned()).unwrap_or_default();
    let tell_unsaved = |out: &mut Lines| match files::unsaved_recordings(folder) {
        Err(why) => out.say(format!("!{why}")),
        Ok(held) => {
            for (campaign, path) in &held {
                out.say(format!("{} {}", String::from_utf8_lossy(campaign), answer(&path.as_ref().map(|path| shown(path)))));
            }
            out.say(answered(&files::unsaved_recording(folder, known.as_bytes()).map(|path| path.map(|path| shown(&path)))));
        }
    };
    tell_unsaved(out);
    fs::write(unsaved.join(format!("{known}.battleplan")), &whole).expect("a file");
    fs::write(unsaved.join("ffffffff-1111-4222-8333-444444444444.battleplan"), "").expect("a file");
    fs::write(unsaved.join("note.txt"), "").expect("a file");
    tell_unsaved(out);
    fs::write(unsaved.join("else.battleplan"), &whole).expect("a file");
    fs::write(unsaved.join(format!("{}.battleplan", other.to_uppercase())), &whole).expect("a file");
    tell_unsaved(out);
    out.say(answer(&publication::discard_recording(&unsaved.join("else.battleplan"), || Err(io::Error::other("still needed"))).map(|()| "gone")));
    out.say(answer(&publication::discard_recording(&unsaved.join("else.battleplan"), || Ok(())).map(|()| "gone")));
    out.say(answer(&publication::discard_recording(&unsaved.join("else.battleplan"), || Ok(())).map(|()| "gone")));
    inside(&unsaved, out);
    inside(folder, out);
}
