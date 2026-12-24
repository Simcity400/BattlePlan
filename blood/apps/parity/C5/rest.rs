//! The small ones: chosen folders, findings, keys of players, a recording's revision, resources of buildings.
use super::{Random, hex, one_line, option, said};
use content_reader_key_names::key_name_products::KeyNameProducts;
use content_reader_layers::ResolvedLayers;
use content_reader_localisation::localisation::Localisation;
use content_reader_parser::DiagnosticKind;
use content_reader_script::scope_tables;
use content_reader_settings::{keybinds::{self, Keybinds}, map_settings::read_installed};
use dashboard_core::{config::Config, findings::{Finding, Kind}, map_settings, protocol};
use dashboard_tables::{state_resources, table_access::{TokenKeys, TokenNames}};
use replay_data::rows::LexicalTokenRow;
use std::{fmt::Write as _, fs, path::{Path, PathBuf}};

/// Players' folders with a profile of their own, one of the game's, one that is nowhere, broken files, and settings that are a folder.
pub fn players(work: &Path) -> Vec<PathBuf> {
    let mine = "camera_pan_up = { primary=\"Q\" secondary=\"\" }\nnew_key = { secondary = \"F13\" primary = \"X\" primary = \"Y\" }\nnothing = 3\nempty = { }\n";
    let all: [(Option<&[u8]>, &str); 9] = [(None, mine), (Some(b"keybind_profile=\"Mine\"\n"), mine), (Some(b"keybind_profile=\"wasd_camera\"\n"), mine), (Some(b"keybind_profile=\"Nowhere\"\n"), mine), (Some(b"keybind_profile=\"\"\n"), mine), (Some(b"keybind_profile={ \"Mine\" }\n"), mine), (Some(b"keybind_profile=\"Mine\"\nbroken={ "), mine), (Some(b"keybind_profile=\"Mine\"\n"), "a = { primary=\"Q\""), (Some(b"language=\"l_english\"\nkeybind_profile=mine\n"), mine)];
    fs::create_dir_all(work.join("players/9/settings.txt")).unwrap();
    all.iter().enumerate().map(|(at, (settings, profile))| {
        let user = work.join("players").join(at.to_string());
        fs::create_dir_all(user.join("keybind_profiles")).unwrap();
        if let Some(settings) = settings { fs::write(user.join("settings.txt"), settings).unwrap(); }
        fs::write(user.join("keybind_profiles/Mine.txt"), profile).unwrap();
        user
    }).chain([work.join("players/9")]).collect()
}
pub fn show_binds(binds: &Keybinds) -> String { format!("{:?} {:?}", binds.named.iter().map(|(name, bind)| (name, &bind.file, &bind.keys)).collect::<Vec<_>>(), binds.notices) }

fn configs(out: &mut String, work: &Path, game: &str) {
    let (here, users) = (work.display().to_string().replace('\\', "/"), work.join("stacks/vanilla").display().to_string().replace('\\', "/"));
    let texts: Vec<Option<Vec<u8>>> = vec![
        None, Some(b"".to_vec()), Some(b"null".to_vec()), Some(b"\xff".to_vec()), Some(b"{}".to_vec()), Some(b"{\"game_dir\":\"\",\"user_dir\":\"\"}".to_vec()), Some(b"{\"game_dir\":\"\"}".to_vec()), Some(b"{\"game_dir\":1,\"user_dir\":\"\"}".to_vec()),
        Some(format!("{{\"game_dir\":\"{game}\",\"user_dir\":\"{users}\"}}").into_bytes()), Some(format!("{{\"game_dir\":\"{game}\",\"user_dir\":\"{here}/nobody\", \"more\": [1]}}").into_bytes()),
        Some(format!("{{\"game_dir\":\"{game}\",\"user_dir\":\"{here}/settings.bin\"}}").into_bytes()), Some(format!("{{\"game_dir\":\"{here}\",\"user_dir\":\"{users}\"}}").into_bytes()),
        Some(b"{\"game_dir\":\"games/here\",\"user_dir\":\"\"}".to_vec()), Some("{\"game_dir\":\"C:\\\\Games\\\\Caf\u{e9}\",\"user_dir\":\"C:relative\"}".into()), Some("{\"user_dir\":\"\\\\\\\\server\\\\share\\\\\u{e9}\",\"game_dir\":\"C:\\\\Games \\u0041\"}".into()), Some(b"{\"game_dir\":\"\",\"user_dir\":\"/rooted\"}".to_vec()),
    ];
    for (at, text) in texts.iter().chain([&None]).enumerate() {
        let (config, local) = (work.join("chosen").join(at.to_string()).join("config"), work.join("chosen").join(at.to_string()).join("local"));
        let folders = platform::Folders::under(&config, &local);
        let path = Config::path_in(&folders).unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        if let Some(text) = text { fs::write(&path, text).unwrap(); }
        if at == 16 { fs::create_dir_all(&path).unwrap(); }
        writeln!(out, "path {at} | {}", one_line(&path.display().to_string())).unwrap();
        let told = |why: String| { let why = why.replace(&path.display().to_string(), "FILE"); if why.contains(" at line ") || why.contains("not text") { "?".to_owned() } else { why } };
        let read = Config::load_in(&folders).map_err(|why| told(why.to_string()));
        writeln!(out, "chosen {at} | {}", said(read.clone(), |config| one_line(&serde_json::to_string_pretty(&config).unwrap()))).unwrap();
        if let Ok(config) = read { writeln!(out, "options {at} | {}", said(config.resolve_options_in(&folders), |options| one_line(&format!("{} {} {}", options.game_dir.display(), options.user_dir.display(), options.cache_dir.display())))).unwrap(); }
    }
}
fn findings(out: &mut String) {
    let mut random = Random(0x7777_1234_9999_4321);
    let kinds = [DiagnosticKind::ParseFailure, DiagnosticKind::Misread, DiagnosticKind::Unsettled, DiagnosticKind::Unsupported, DiagnosticKind::Refused, DiagnosticKind::Ambiguous, DiagnosticKind::Fallback, DiagnosticKind::Logged, DiagnosticKind::Warning];
    let words = ["map", "Map", "", "common/x.txt", "\u{e9}"];
    let mut all: Vec<Finding> = (0..400).map(|_| {
        let (subject, message, reason) = (words[random.below(5)], words[random.below(5)], words[random.below(5)]);
        match random.below(4) {
            0 => Finding::reader(subject, (kinds[random.below(9)], message.to_owned())),
            1 => Finding::grouped(Kind::from(kinds[random.below(9)]), subject, reason, message),
            2 => Finding::new([Kind::Content, Kind::Offline][random.below(2)], subject, message),
            _ => {
                let mut own = Finding::new(Kind::Warning, subject, message);
                (own.file, own.line, own.count, own.examples) = (Some(reason.to_owned()), Some(random.below(4) as u32), Some(random.below(4)), vec![message.to_owned()]);
                own
            }
        }
    }).collect();
    all.sort();
    for own in &all { writeln!(out, "finding | {own:?}").unwrap(); }
}
fn revisions(out: &mut String, work: &Path, game: &str) {
    for name in ["common/defines/00_defines.lua", "hoi4.exe", "common", "no such file", "no folder/no file", "history/states/1-Corsica.txt"] {
        writeln!(out, "revision {name} | {}", said(protocol::replay_revision(Path::new(game).join(name)), |text| text)).unwrap();
    }
    for (at, (seconds, before)) in [(0, false), (1, true), (7, false), (86_400, true)].into_iter().enumerate() {
        let odd = work.join(format!("odd-time-{at}.txt"));
        fs::write(&odd, "123").unwrap();
        let step = std::time::Duration::new(seconds, 123_456_700);
        let time = if before { std::time::UNIX_EPOCH - step } else { std::time::UNIX_EPOCH + step };
        fs::File::options().write(true).open(&odd).unwrap().set_modified(time).unwrap();
        writeln!(out, "revision odd {at} | {}", said(protocol::replay_revision(&odd), |text| text)).unwrap();
    }
}
/// Games without what is asked for: an empty one, one whose keys are a file, one with a folder among its keys, one whose program is none.
fn odd_games(work: &Path) -> Vec<PathBuf> {
    let all: Vec<PathBuf> = (0..4).map(|at| work.join("odd-game").join(at.to_string())).collect();
    for game in &all { fs::create_dir_all(game).unwrap(); }
    fs::write(all[1].join("keybinds"), "no folder").unwrap();
    fs::create_dir_all(all[2].join("keybinds/b.txt")).unwrap();
    fs::write(all[3].join("hoi4.exe"), "no program").unwrap();
    all.into_iter().chain([work.join("odd-game/no such game")]).collect()
}
fn installed(out: &mut String, work: &Path, game: &str) {
    let users: [Option<&str>; 5] = [Some("graphics={ multi_sampling=2 } maprenderingoptions={ draw_trees=no texture_quality=1 } master_volume=30"), Some("graphics={ }"), Some(""), None, None];
    for (at, text) in users.iter().enumerate() {
        let user = work.join("kept").join(at.to_string());
        fs::create_dir_all(&user).unwrap();
        if let Some(text) = text { fs::write(user.join("settings.txt"), text).unwrap(); }
        if at == 4 { fs::create_dir_all(user.join("settings.txt")).unwrap(); }
        for (which, folder) in [None, Some(PathBuf::from(game))].into_iter().chain(odd_games(work).into_iter().map(Some)).enumerate() {
            let read = scope_tables(None, || read_installed(&user, folder.as_deref(), &work.join("cache")));
            writeln!(out, "installed {at} {which} | {}", said(read, |own| format!("{} {}", serde_json::to_string(&own.graphics).unwrap(), serde_json::to_string(&own.audio).unwrap()))).unwrap();
        }
    }
    for (at, game) in odd_games(work).iter().enumerate() { writeln!(out, "odd keys {at} | {}", said(keybinds::read_keybinds(game, &work.join("players/0")), |binds| show_binds(&binds))).unwrap(); }
}
pub fn answers(out: &mut String, work: &Path, game: &str) {
    configs(out, work, game);
    findings(out);
    revisions(out, work, game);
    installed(out, work, game);
    tokens(out, work);
    for user in players(work) { writeln!(out, "installed keys {} | {}", user.file_name().unwrap().display(), said(keybinds::read_keybinds(Path::new(game), &user), |binds| show_binds(&binds))).unwrap(); }
    let mut random = Random(0x5555_1234_0000_4321);
    for turn in 0..400 {
        let counts: Vec<u32> = (0..random.below(6)).map(|_| random.below(10) as u32).collect();
        map_settings::set_sample_counts(counts.iter().copied());
        writeln!(out, "{turn} samples | {:?}", map_settings::sample_counts().unwrap_or_default()).unwrap();
        let id: Vec<u8> = (0..random.below(20)).map(|_| random.below(256) as u8).collect();
        writeln!(out, "{turn} campaign | {}", map_settings::campaign_key(&id)).unwrap();
        let (start, end, hour) = (random.below(9) as i32 - 3, random.below(9) as i32 - 3, random.below(9) as i32 - 3);
        writeln!(out, "{turn} ongoing | {}", dashboard_tables::ongoing(start, end, hour)).unwrap();
        let mut texts = Localisation::default();
        texts.language = ["", "english", "french"][random.below(3)].to_owned();
        let (recorded, bytes) = (["english", "german"][random.below(2)], [b"".as_slice(), b"Caf\xc3\xa9", b"\xff\x00"][random.below(3)]);
        writeln!(out, "{turn} stored | {}", said(dashboard_tables::stored_text(&texts, recorded, bytes, "a name"), |text| text)).unwrap();
    }
    let _ = hex(&[]);
}
/// The tokens of an hour: some spelled alike, some no text, some not recorded.
fn tokens(out: &mut String, work: &Path) {
    let words = super::read_blocks(&work.join("spelled.bin"));
    let mut random = Random(0x1357_0000_2468_0001);
    for turn in 0..120 {
        let mut token = random.below(2) as u32;
        let mut rows = Vec::new();
        for _ in 0..random.below(60) {
            let mut literal = words[random.below(words.len())].clone();
            match random.below(12) { 0 => literal.push(0), 1 => literal.push(0xff), _ => {} }
            rows.push(LexicalTokenRow { token, literal });
            token += 1 + random.below(3) as u32;
        }
        let complete = random.below(2) == 0;
        let names = TokenNames::from_rows(&rows, complete);
        for asked in 0..token + 2 { writeln!(out, "{turn} token {asked} | {}", said(names.name(asked), one_line)).unwrap(); }
        let pick = |random: &mut Random| String::from_utf8(words[random.below(words.len())].clone()).unwrap();
        let keys: [String; 4] = std::array::from_fn(|_| if rows.is_empty() || random.below(3) == 0 { pick(&mut random) } else { String::from_utf8_lossy(&rows[random.below(rows.len())].literal).to_ascii_uppercase() });
        let shown = |all: Vec<(u32, &str)>| all.iter().map(|(token, name)| format!("{token} {}", one_line(name))).collect::<Vec<_>>().join(", ");
        writeln!(out, "{turn} all tokens | {}", shown(names.iter().collect())).unwrap();
        writeln!(out, "{turn} matching tokens | {}", shown(names.iter_matching(&TokenKeys::new(&keys)).collect())).unwrap();
        for (key, found) in keys.iter().zip(names.tokens_of([&keys[0], &keys[1], &keys[2], &keys[3]])) { writeln!(out, "{turn} token of {} | {}", one_line(key), said(found, |found| option(found, |token| token.to_string()))).unwrap(); }
    }
}
/// What buildings give, with made-up numbers for the tokens. One name in so many is unknown or refused.
pub fn resources(out: &mut String, layers: &ResolvedLayers) {
    let defines = content_reader_defines::defines::read(layers).unwrap();
    writeln!(out, "bonuses | {}", said(state_resources::resource_bonuses(&defines), |both| format!("{both:?}"))).unwrap();
    let products = KeyNameProducts::read(layers, |layers| content_reader_defines::defines::read(layers)).unwrap();
    let buildings = products.buildings.as_ref().unwrap();
    for variant in 0..4_u64 {
        let token = |name: &[u8]| -> Result<Option<u32>, String> {
            let x = super::units::mixed(variant, 300, name.len() as u64, name.iter().map(|byte| u64::from(*byte)).sum()) % 1_000;
            if variant == 3 && x % 50 == 0 { Err(format!("{} is refused", String::from_utf8_lossy(name))) } else { Ok((variant == 0 || x % 5 != 0).then_some(x as u32)) }
        };
        writeln!(out, "grants {variant} | {}", said(state_resources::grant_lists(buildings, |resource| resource % 7 != 0, token), |lists| lists.iter().map(|(token, list)| format!("{token} {}", match list { Ok(list) => format!("{list:?} {}", option(state_resources::grant_of(list, 14), |amount| amount.to_string())), Err(why) => format!("!{why}") })).collect::<Vec<_>>().join("; "))).unwrap();
    }
}
