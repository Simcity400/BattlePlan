use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use app_state::app::App as State;
use app_state::layout::{PageId, Placement, PlacementId, Share, ViewRef};
use app_state::library::{EditsEvent, Job, Task};
use app_state::machine::{Ignored, Outcome};
use app_state::map_settings::{MapChange, SAMPLE_COUNTS, Sound, Switch, Texture};
use app_state::pages::{Edit, PageTask, PagesEvent, SaveAs, Shift};
use app_state::settings::{ANALYTICS_ICON, CustomDesign, ExportBackend, Icon, IconStyle, LIBRARY_ICON, MAP_ICON, Settings, page_icon, SIMULATOR_ICON};
use app_state::widget_defaults::Key;
use game_model::battle_link::BattleKind;

use super::*;
use crate::details::battle::Section;

const SWITCH: &[&str] = &["on", "off"];
const GAME: &str = "game";
const UNSET: &str = "default";
const FOLDERS: [&str; 3] = ["folders.game", "folders.user", "folders.recordings"];
const DOCUMENTS: [(&str, &str, &str); 4] = [
    ("sidebar_icons", "{}", r##"{"map|analytics|library|page:PAGE":{"colour":"#RRGGBB","icon":{"Named":"ICON"}}}"##),
    ("widget_icons", "{}", r##"{"KIND":{"colour":"#RRGGBB","icon":{"Named":"ICON"}}}, with KIND/VIEW as `app page --views` lists them"##),
    ("backdrops", "[]", "the images listed, some left out or with another label"),
    ("windows.designs", "[]", "the designs listed, some left out or with another name"),
];
const PLAIN: [(&str, &[&str]); 29] = [
    ("sidebar.shown", SWITCH),
    ("sidebar.width", &["200..400"]),
    ("catalogue.look", &["List", "Gallery"]),
    ("catalogue.columns", &["Two", "Three"]),
    ("windows.battle.land", &["Details", "Map"]),
    ("windows.battle.naval", &["Details", "Map"]),
    ("windows.battle.collapsed", SWITCH),
    ("windows.dossier_columns", &["One", "Two"]),
    ("appearance.scheme", &["System", "Light", "Dark"]),
    ("appearance.motion", &["System", "Full", "Reduced"]),
    ("appearance.transparency", &["System", "On", "Off"]),
    ("appearance.chart_motion", &["Snappy", "Smooth", "Cinematic"]),
    ("appearance.smooth_numbers", SWITCH),
    ("appearance.frame_rate", &["Thirty", "Sixty", "HundredTwenty", "Uncapped"]),
    ("appearance.country_colours", &["Fixed", "Raw"]),
    ("appearance.expanded_align", &["TopCentre", "TopLeft"]),
    ("appearance.colour_saturation", &["50..200"]),
    ("typography.size", &["12..20"]),
    ("typography.word_wrap", SWITCH),
    ("map.vsync", SWITCH),
    ("map.interface_scale", &["50..300"]),
    ("map.map_scale", &["50..300", UNSET]),
    ("map.frame_limit", &["1..1000", UNSET]),
    ("map.diagnostics", SWITCH),
    ("map.muted", SWITCH),
    ("channel", &["Stable", "Nightly"]),
    ("show_hidden", SWITCH),
    ("windows.designers_unlocked_only", SWITCH),
    ("review_folders", SWITCH),
];

struct Setting {
    name: String,
    value: String,
    choices: Vec<String>,
}

impl Setting {
    fn new(name: impl Into<String>, value: impl Into<String>, choices: &[&str]) -> Self {
        Setting { name: name.into(), value: value.into(), choices: choices.iter().map(|&choice| choice.to_owned()).collect() }
    }

    fn json(&self) -> Value {
        json!({ "name": self.name, "value": self.value, "choices": self.choices })
    }
}

fn bad(name: &str, text: &str, choices: &[impl AsRef<str>]) -> Failure {
    let choices: Vec<&str> = choices.iter().map(AsRef::as_ref).collect();
    Failure::usage("setting.value", format!("{name} can't be {text:?}: it takes {}.", choices.join(", "))).details(json!({ "choices": choices }))
}

fn token(value: impl serde::Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(text)) => text,
        Ok(Value::Bool(on)) => if on { "on" } else { "off" }.to_owned(),
        Ok(Value::Null) | Err(_) => UNSET.to_owned(),
        Ok(other) => other.to_string(),
    }
}

fn within(name: &str, text: &str, choices: &[&str]) -> Result<Value, Failure> {
    if let Some(choice) = choices.iter().find(|choice| choice.eq_ignore_ascii_case(text)) {
        return Ok(match *choice {
            "on" => json!(true),
            "off" => json!(false),
            UNSET | GAME => Value::Null,
            choice => json!(choice),
        });
    }
    let held = |choice: &&str| -> Option<bool> {
        let (least, most) = choice.split_once("..")?;
        Some((least.parse::<u32>().ok()?..=most.parse().ok()?).contains(&text.parse().ok()?))
    };
    if choices.iter().any(|choice| held(choice) == Some(true)) { Ok(json!(text.parse::<u32>().unwrap_or_default())) } else { Err(bad(name, text, choices)) }
}

fn folder<'a>(settings: &'a mut Settings, name: &str) -> &'a mut Option<PathBuf> {
    match name {
        "folders.game" => &mut settings.folders.game,
        "folders.user" => &mut settings.folders.user,
        _ => &mut settings.folders.recordings,
    }
}

fn themes(settings: &Settings) -> Vec<(String, String)> {
    let built = app_state::look::built_ins().map(|theme| (theme.id.to_owned(), theme.name.to_owned()));
    built.chain(settings.themes.iter().map(|theme| (theme.id.clone(), theme.name.clone()))).collect()
}

fn map_names() -> impl Iterator<Item = (String, Switch)> {
    Switch::ALL.iter().map(|switch| (format!("map.{}", token(switch)), *switch))
}

fn volume_names() -> impl Iterator<Item = (String, Sound)> {
    Sound::ALL.iter().map(|sound| (format!("map.volume.{}", token(sound)), *sound))
}

fn battle_sections() -> impl Iterator<Item = (String, Section)> {
    [BattleKind::Land, BattleKind::Naval].into_iter().flat_map(|kind| Section::of(kind).iter().map(move |section| (section.saved_key(kind), *section)))
}

fn section_choices(section: Section) -> Vec<&'static str> {
    section.choices().iter().copied().chain([UNSET]).collect()
}

fn some_left_out<T>(asked: &[T], held: &[T], same: impl Fn(&T, &T) -> bool) -> bool {
    let mut held = held.iter();
    asked.iter().all(|asked| held.any(|held| same(asked, held)))
}

fn unread(asked: &Value, held: Option<&Value>) -> Option<String> {
    match (asked, held) {
        (Value::Object(asked), held) => asked.iter().filter(|(_, value)| !value.is_null()).find_map(|(key, value)| match held.and_then(|held| held.get(key)) {
            Some(held) => unread(value, Some(held)),
            None => Some(key.clone()),
        }),
        (Value::Array(asked), Some(Value::Array(held))) => asked.iter().zip(held).find_map(|(asked, held)| unread(asked, Some(held))),
        _ => None,
    }
}

fn icons_known(name: &str, asked: &BTreeMap<String, IconStyle>, held: &BTreeMap<String, IconStyle>, keys: &[String], settings: &Settings) -> Result<(), Failure> {
    let unknown = |what: &str, text: &str, all: &[&str]| {
        let near = app_agent::request::nearest(text, all.iter().copied());
        Failure::usage("setting.value", format!("{name}: {text:?} is not {what}.")).details(json!({ "nearest": near, "choices": all }))
    };
    for (key, style) in asked.iter().filter(|(key, style)| held.get(*key) != Some(style)) {
        if !keys.contains(key) {
            return Err(unknown("something with an icon", key, &keys.iter().map(String::as_str).collect::<Vec<_>>()));
        }
        match &style.icon {
            Some(Icon::Named(icon)) if widget_core::icons::Icon::from_name(icon).is_none() => {
                return Err(unknown("an icon", icon, &widget_core::icons::Icon::ALL.iter().map(|icon| icon.name()).collect::<Vec<_>>()));
            }
            Some(Icon::Image(image)) if !settings.uses_image(image) => {
                return Err(Failure::usage("setting.value", format!("{name}: {image:?} is not an image BattlePlan has stored.")).hint("Use An Image… in the icon's own menu stores one: `app click` it with --file."));
            }
            _ => {}
        }
    }
    Ok(())
}

fn listed(settings: &Settings) -> Vec<Setting> {
    let json = serde_json::to_value(settings).unwrap_or(Value::Null);
    let mut out: Vec<Setting> = PLAIN.iter().map(|(name, choices)| Setting::new(*name, token(json.pointer(&format!("/{}", name.replace('.', "/"))).unwrap_or(if *choices == SWITCH { &Value::Bool(false) } else { &Value::Null })), choices)).collect();
    out.extend(DOCUMENTS.iter().map(|(name, empty, shape)| {
        let held = json.pointer(&format!("/{}", name.replace('.', "/")));
        Setting::new(*name, held.map_or_else(|| (*empty).to_owned(), Value::to_string), &[*shape, UNSET])
    }));
    let ids: Vec<String> = themes(settings).into_iter().map(|(id, _)| id).collect();
    out.push(Setting { name: "appearance.theme".into(), value: settings.appearance.theme.clone(), choices: ids });
    let mut copy = settings.clone();
    out.extend(FOLDERS.map(|name| Setting::new(name, folder(&mut copy, name).as_ref().map_or("none".to_owned(), |path| path.display().to_string()), &["a full folder path", "none"])));
    let backend = match &settings.export_backend {
        ExportBackend::Auto => "Auto".to_owned(),
        ExportBackend::MediaFoundation => "MediaFoundation".to_owned(),
        ExportBackend::Ffmpeg(None) => "Ffmpeg".to_owned(),
        ExportBackend::Ffmpeg(Some(path)) => format!("Ffmpeg:{}", path.display()),
    };
    out.push(Setting::new("export_backend", backend, &["Auto", "MediaFoundation", "Ffmpeg", "Ffmpeg:PATH"]));
    out.extend(Key::EVERY.iter().map(|key| Setting { name: format!("widgets.{}", key.id()), value: settings.widgets.token(*key).to_owned(), choices: key.values().iter().map(|(token, _)| (*token).to_owned()).collect() }));
    let battle = &settings.windows.battle;
    out.extend(battle_sections().map(|(key, _)| Setting::new(format!("windows.battle.folds.{key}"), token(battle.folds.get(&key)), &["on", "off", UNSET])));
    out.extend(battle_sections().filter(|(_, section)| !section.choices().is_empty()).map(|(key, section)| {
        let held = battle.choices.get(&key).and_then(|at| section.choices().get(usize::from(*at)).or(section.choices().last()));
        Setting::new(format!("windows.battle.choices.{key}"), held.copied().unwrap_or(UNSET), &section_choices(section))
    }));
    let map = &settings.map;
    let game = |value: Option<String>| value.unwrap_or_else(|| GAME.to_owned());
    out.push(Setting::new("map.overlay", map.overlay.map_or_else(|| UNSET.to_owned(), |place| format!("{},{}", place.x, place.y)), &["X,Y from 0,0 to 10000,10000", UNSET]));
    out.push(Setting::new("map.visual_mods", game(map.choices.visual_mods.as_ref().and_then(|mods| serde_json::to_string(mods).ok())), &[r#"[{"id":"ID","name":"NAME"}]"#, GAME]));
    out.push(Setting::new("map.fog", token(map.fog), SWITCH));
    out.push(Setting::new("map.samples", game(map.choices.samples.map(token)), &["1", "2", "4", "8", GAME]));
    out.push(Setting::new("map.texture", game(map.choices.texture.map(token)), &["High", "Medium", "Low", GAME]));
    out.extend(volume_names().map(|(name, sound)| Setting::new(name, game(map.choices.volumes.get(&sound).map(token)), &["0..100", GAME])));
    out.extend(map_names().map(|(name, switch)| Setting::new(name, game(map.choices.switches.get(&switch).map(token)), &["on", "off", GAME])));
    out.extend(app_state::keys::ACTIONS.iter().map(|action| {
        let chords = settings.keys.get(action.id()).map(|chords| chords.iter().map(ToString::to_string).collect::<Vec<_>>().join(","));
        Setting::new(format!("keys.{}", action.id()), chords.unwrap_or_else(|| UNSET.to_owned()), &["up to two keys, as in Ctrl+K,F2", UNSET])
    }));
    out
}

fn changed(app: &State, asked: &[(String, String)]) -> Result<(Settings, Vec<MapChange>), Failure> {
    let current = app.settings().value();
    let mut json = serde_json::to_value(current).map_err(|error| Failure::internal(error.to_string()))?;
    for (name, text) in asked {
        let value = if let Some((_, choices)) = PLAIN.iter().find(|(known, _)| known == name) {
            within(name, text, choices)?
        } else if let Some((_, empty, shape)) = DOCUMENTS.iter().find(|(known, ..)| known == name) {
            let text = if text == UNSET { empty } else { text.as_str() };
            serde_json::from_str(text).map_err(|_| bad(name, text, &[*shape, UNSET]))?
        } else {
            continue;
        };
        let (section, field) = name.rsplit_once('.').unwrap_or(("", name));
        let held = if section.is_empty() { Some(&mut json) } else { json.pointer_mut(&format!("/{}", section.replace('.', "/"))) };
        held.ok_or_else(|| Failure::internal(format!("{name} is not in the settings")))?[field] = value;
    }
    let mut next: Settings = serde_json::from_value(json.clone()).map_err(|error| Failure::usage("setting.value", error.to_string()))?;
    let kept = serde_json::to_value(&next).map_err(|error| Failure::internal(error.to_string()))?;
    for (name, _, shape) in DOCUMENTS {
        let path = format!("/{}", name.replace('.', "/"));
        if let Some(stray) = json.pointer(&path).and_then(|asked| unread(asked, kept.pointer(&path))) {
            return Err(Failure::usage("setting.value", format!("{name} has no {stray:?}: it takes {shape}.")));
        }
    }
    let pages = app.pages();
    let places: Vec<String> = [MAP_ICON, SIMULATOR_ICON, ANALYTICS_ICON, LIBRARY_ICON].map(str::to_owned).into_iter().chain(pages.document().pages.iter().map(|page| page_icon(&page.id))).collect();
    let kinds: Vec<String> = pages.catalogue().views.iter().map(|entry| entry.view.kind.clone()).collect::<BTreeSet<_>>().into_iter().collect();
    icons_known("sidebar_icons", &next.sidebar_icons, &current.sidebar_icons, &places, current)?;
    icons_known("widget_icons", &next.widget_icons, &current.widget_icons, &kinds, current)?;
    let designs = some_left_out(&next.windows.designs, &current.windows.designs, |asked, held| CustomDesign { name: held.name.clone(), ..asked.clone() } == *held);
    let images = some_left_out(&next.backdrops, &current.backdrops, |asked, held| asked.name == held.name);
    if let Some((name, _, shape)) = DOCUMENTS.iter().find(|(name, ..)| (*name == "windows.designs" && !designs) || (*name == "backdrops" && !images)) {
        return Err(Failure::usage("setting.value", format!("{name} takes {shape}, in the same order.")));
    }
    next.folders = current.folders.clone();
    let mut maps = Vec::new();
    for (name, text) in asked.iter().filter(|(name, _)| !PLAIN.iter().any(|(known, _)| known == name) && !DOCUMENTS.iter().any(|(known, ..)| known == name)) {
        if name == "map.overlay" {
            let place = || {
                let (x, y) = text.split_once(',')?;
                Some(app_state::settings::OverlayPlace { x: x.trim().parse().ok()?, y: y.trim().parse().ok()? })
            };
            next.map.overlay = if text == UNSET { None } else { Some(place().ok_or_else(|| bad(name, text, &["X,Y from 0,0 to 10000,10000", UNSET]))?) };
        } else if name == "map.visual_mods" {
            let mods = (text != GAME).then(|| serde_json::from_str(text)).transpose().map_err(|_| bad(name, text, &[r#"[{"id":"ID","name":"NAME"}]"#, GAME]))?;
            maps.push(MapChange::VisualMods(mods));
        } else if FOLDERS.contains(&name.as_str()) {
            let path = (text != "none").then(|| PathBuf::from(text));
            if path.as_ref().is_some_and(|path| !path.is_dir()) {
                return Err(bad(name, text, &["a full path to a folder that exists", "none"]));
            }
            if name == "folders.game" && path.as_ref().is_some_and(|path| !crate::detect::game_installed(path)) {
                return Err(bad(name, text, &["the folder the game is installed in", "none"]));
            }
            *folder(&mut next, name) = path;
        } else if name == "appearance.theme" {
            let all = themes(current);
            let (id, _) = all.iter().find(|(id, label)| id == text || label.eq_ignore_ascii_case(text)).ok_or_else(|| bad(name, text, &all.iter().map(|(id, label)| format!("{id} ({label})")).collect::<Vec<_>>()))?;
            next.appearance.theme.clone_from(id);
        } else if name == "export_backend" {
            next.export_backend = match text.split_once(':') {
                None if text.eq_ignore_ascii_case("Auto") => ExportBackend::Auto,
                None if text.eq_ignore_ascii_case("MediaFoundation") => ExportBackend::MediaFoundation,
                None if text.eq_ignore_ascii_case("Ffmpeg") => ExportBackend::Ffmpeg(None),
                Some((kind, path)) if kind.eq_ignore_ascii_case("Ffmpeg") && std::path::Path::new(path).is_file() => ExportBackend::Ffmpeg(Some(path.into())),
                _ => return Err(bad(name, text, &["Auto", "MediaFoundation", "Ffmpeg", "Ffmpeg: and the path of ffmpeg.exe"])),
            };
        } else if let Some(key) = Key::EVERY.iter().find(|key| name.strip_prefix("widgets.") == Some(key.id())) {
            let tokens: Vec<&str> = key.values().iter().map(|(token, _)| *token).collect();
            let token = tokens.iter().find(|token| token.eq_ignore_ascii_case(text)).ok_or_else(|| bad(name, text, &tokens))?;
            next.widgets = next.widgets.with(*key, Some(token));
        } else if let Some((key, _)) = battle_sections().find(|(key, _)| name.strip_prefix("windows.battle.folds.") == Some(key)) {
            match within(name, text, &["on", "off", UNSET])?.as_bool() {
                Some(open) => next.windows.battle.folds.insert(key, open),
                None => next.windows.battle.folds.remove(&key),
            };
        } else if let Some((key, section)) = battle_sections().find(|(key, section)| !section.choices().is_empty() && name.strip_prefix("windows.battle.choices.") == Some(key)) {
            let chosen = within(name, text, &section_choices(section))?;
            match section.choices().iter().position(|choice| chosen == *choice).and_then(|at| u8::try_from(at).ok()) {
                Some(at) => next.windows.battle.choices.insert(key, at),
                None => next.windows.battle.choices.remove(&key),
            };
        } else if let Some(action) = app_state::keys::ACTIONS.iter().find(|action| name.strip_prefix("keys.") == Some(action.id())) {
            if text == UNSET {
                next.keys.remove(action.id());
            } else {
                let chords = text.split(',').filter(|chord| !chord.trim().is_empty()).map(app_state::keys::Chord::from_str).collect::<Result<Vec<_>, _>>();
                next.keys.insert(action.id().to_owned(), chords.map_err(|refusal| Failure::usage("setting.value", refusal.0))?);
            }
        } else if name == "map.fog" {
            maps.push(MapChange::Fog(within(name, text, SWITCH)? == json!(true)));
        } else if name == "map.samples" {
            let samples = (text != GAME).then(|| text.parse::<u8>().ok().filter(|samples| SAMPLE_COUNTS.contains(samples)).ok_or_else(|| bad(name, text, &["1", "2", "4", "8", GAME]))).transpose()?;
            maps.push(MapChange::Samples(samples));
        } else if name == "map.texture" {
            let texture: Option<Texture> = serde_json::from_value(within(name, text, &["High", "Medium", "Low", GAME])?).map_err(|error| Failure::internal(error.to_string()))?;
            maps.push(MapChange::Texture(texture));
        } else if let Some((_, sound)) = volume_names().find(|(known, _)| known == name) {
            maps.push(MapChange::Volume(sound, within(name, text, &["0..100", GAME])?.as_u64().and_then(|volume| u8::try_from(volume).ok())));
        } else if let Some((_, switch)) = map_names().find(|(known, _)| known == name) {
            maps.push(MapChange::Switch(switch, within(name, text, &["on", "off", GAME])?.as_bool()));
        } else {
            let names: Vec<String> = listed(current).into_iter().map(|setting| setting.name).collect();
            let near = app_agent::request::nearest(name, names.iter().map(String::as_str));
            return Err(Failure::usage("setting.unknown", format!("There is no setting {name:?}.")).hint("`app settings` lists them; --match narrows the list.").details(json!({ "nearest": near })));
        }
    }
    Ok((next, maps))
}

fn cell(placement: &Placement) -> String {
    let cell = placement.cell;
    let share = |share: Share| {
        let (n, d) = (share.numerator(), share.denominator());
        if d == 1 { n.to_string() } else { format!("{n}/{d}") }
    };
    format!("{},{},{},{}", share(cell.x), cell.y, share(cell.w), cell.h)
}

fn cell_of(text: &str) -> Option<(Share, u16, Share, u16)> {
    let share = |text: &str| {
        let (n, d) = text.split_once('/').unwrap_or((text, "1"));
        let (n, d) = (n.trim().parse::<u32>().ok()?, d.trim().parse::<u32>().ok()?);
        (d > 0 && n <= d).then(|| Share::new(n, d))
    };
    match text.split(',').collect::<Vec<_>>()[..] {
        [x, y, w, h] => Some((share(x)?, y.trim().parse().ok()?, share(w)?, h.trim().parse().ok()?)),
        _ => None,
    }
}

impl Operator<'_> {
    fn state_of(&self) -> &State {
        &self.frames.view().app
    }

    fn tried(&self, events: &[AppEvent]) -> Result<State, Failure> {
        let mut trial = self.state_of().clone();
        for event in events {
            let why = match trial.step(event.clone()) {
                Outcome::Refused(refusal) => refusal.0,
                Outcome::Ignored(Ignored::NotNow) => "BattlePlan can't do that at the moment.".to_owned(),
                _ => continue,
            };
            return Err(Failure::usage("app.refused", why));
        }
        Ok(trial)
    }

    pub(super) fn carry_out(&mut self, events: Vec<AppEvent>) -> Result<(), Failure> {
        self.tried(&events)?;
        for event in events {
            self.turn(0.0, vec![event], Vec::new())?;
        }
        Ok(())
    }

    pub(super) fn settings(&mut self, request: &Request) -> Result<Value, Failure> {
        let asked = request.pairs("set");
        let current = self.state_of().settings().value().clone();
        let (next, maps) = changed(self.state_of(), &asked)?;
        let folders = Settings { folders: next.folders.clone(), ..current.clone() };
        let mut events: Vec<AppEvent> = (next != current).then_some(AppEvent::Settings(next)).into_iter().collect();
        events.extend(maps.into_iter().map(AppEvent::MapChoice));
        let meant: HashMap<String, String> = listed(self.tried(&events)?.settings().value()).into_iter().map(|setting| (setting.name, setting.value)).collect();
        if folders != current {
            let stale = AppEvent::Notice(app_state::notice::NoticeEvent::Dismiss(app_state::notice::About::Fact(app_state::app::FOLDER_REFUSED.into())));
            self.turn(0.0, vec![stale], Vec::new())?;
            self.carry_out(vec![AppEvent::Settings(folders)])?;
            self.took(&asked, &meant, true)?;
        }
        self.carry_out(events)?;
        let mut out = if asked.is_empty() { Map::new() } else { self.observed(request, Map::new())?.as_object().cloned().unwrap_or_default() };
        self.took(&asked, &meant, false)?;
        let now = self.state_of().settings().value();
        let needle = request.str("match").map(str::to_lowercase);
        let shown = listed(now).into_iter().filter(|setting| {
            let named = asked.iter().any(|(name, _)| *name == setting.name);
            if asked.is_empty() { needle.as_ref().is_none_or(|needle| setting.name.to_lowercase().contains(needle)) } else { named }
        });
        out.insert("settings".into(), shown.map(|setting| setting.json()).collect());
        out.entry("settled").or_insert(json!(true));
        let pictured = self.pictured().0;
        out.entry("pictured").or_insert(json!(pictured));
        Ok(Value::Object(out))
    }

    fn took(&mut self, asked: &[(String, String)], meant: &HashMap<String, String>, folders: bool) -> Result<(), Failure> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let now = listed(self.state_of().settings().value());
            let kept = asked.iter().filter(|(name, _)| !folders || FOLDERS.contains(&name.as_str())).find_map(|(name, text)| {
                let setting = now.iter().find(|setting| setting.name == *name)?;
                let same = if FOLDERS.contains(&name.as_str()) { std::path::Path::new(&setting.value) == std::path::Path::new(text) } else { setting.value == *meant.get(name)? };
                (!same).then(|| format!("BattlePlan kept {name} at {}.", setting.value))
            });
            let Some(kept) = kept else { return Ok(()) };
            let refused = self.state_of().notices().about(&app_state::notice::About::Fact(app_state::app::FOLDER_REFUSED.into())).map(|notice| notice.text.clone());
            if refused.is_some() || Instant::now() >= deadline {
                return Err(Failure::usage("app.refused", refused.unwrap_or(kept)));
            }
            self.breathe();
            self.turn(0.0, Vec::new(), Vec::new())?;
        }
    }

    fn page_title(&self, id: &PageId) -> String {
        let snapshot = self.state_of().snapshot().json().unwrap_or(Value::Null);
        snapshot["pages"].as_array().into_iter().flatten().find(|entry| entry["id"] == json!(id.0)).and_then(|entry| entry["label"].as_str()).unwrap_or(&id.0).to_owned()
    }

    pub(super) fn page_named(&self, text: &str) -> Result<PageId, Failure> {
        let pages = self.state_of().snapshot().json().unwrap_or(Value::Null)["pages"].clone();
        let found = pages.as_array().into_iter().flatten().find(|entry| entry["id"] == json!(text) || entry["label"].as_str().is_some_and(|label| label.eq_ignore_ascii_case(text)));
        found.and_then(|entry| entry["id"].as_str()).map(|id| PageId(id.to_owned())).ok_or_else(|| Failure::usage("page.unknown", format!("No page is {text:?}.")).details(json!({ "pages": pages })))
    }

    pub(super) fn page(&mut self, request: &Request) -> Result<Value, Failure> {
        let pages = self.state_of().pages();
        let mut id = request.str("page").map_or_else(|| Ok(pages.shown().clone()), |text| self.page_named(text))?;
        let mut out = Map::new();
        if request.command.changes_the_app(&request.args) {
            if !matches!(pages.edit(&id), Edit::Viewing) || !matches!(pages.task(), PageTask::Idle) {
                return Err(Failure::busy("page.editing", "The page is being edited in the app, so it can't be changed until that is saved or discarded."));
            }
            let events = self.page_events(request, &id)?;
            self.carry_out(events.into_iter().map(AppEvent::Pages).collect())?;
            if request.str("new").or(request.str("duplicate")).is_some() || request.flag("delete") {
                id = self.state_of().pages().shown().clone();
            }
            out = self.observed(request, out)?.as_object().cloned().unwrap_or_default();
        }
        let pages = self.state_of().pages();
        let placements = pages.placements_of(&id).unwrap_or_default();
        let widgets: Vec<Value> = placements
            .iter()
            .map(|placement| json!({ "n": placement.id.0, "view": format!("{}/{}", placement.view.kind, placement.view.view), "place": cell(placement), "title": placement.title }))
            .collect();
        if request.flag("views") {
            let views: Vec<Value> = pages.catalogue().views.iter().map(|entry| json!({ "view": format!("{}/{}", entry.view.kind, entry.view.view), "title": entry.title, "category": entry.category })).collect();
            out.insert("views".into(), json!(views));
        }
        let position = pages.document().pages.iter().position(|page| page.id == id).map(|at| at + 1);
        out.insert("page".into(), json!({ "id": id.0, "title": self.page_title(&id) }));
        out.insert("position".into(), json!(position));
        out.insert("widgets".into(), json!(widgets));
        out.entry("settled").or_insert(json!(true));
        let pictured = self.pictured().0;
        out.entry("pictured").or_insert(json!(pictured));
        Ok(Value::Object(out))
    }

    fn page_events(&self, request: &Request, id: &PageId) -> Result<Vec<PagesEvent>, Failure> {
        let pages = self.state_of().pages();
        if let Some(title) = request.str("new") {
            return Ok(vec![PagesEvent::AddPage, PagesEvent::Name(title.to_owned()), PagesEvent::Confirm]);
        }
        if let Some(title) = request.str("rename") {
            return Ok(vec![PagesEvent::BeginRename(id.clone()), PagesEvent::Name(title.to_owned()), PagesEvent::Confirm]);
        }
        if let Some(title) = request.str("duplicate") {
            return Ok(vec![PagesEvent::Show(id.clone()), PagesEvent::Edit, PagesEvent::Save(SaveAs::New), PagesEvent::Name(title.to_owned()), PagesEvent::Confirm]);
        }
        if request.flag("delete") {
            return Ok(vec![PagesEvent::DeletePage(id.clone()), PagesEvent::Confirm]);
        }
        if request.flag("reset") {
            return Ok(vec![PagesEvent::Show(id.clone()), PagesEvent::Edit, PagesEvent::Reset, PagesEvent::Done]);
        }
        if let Some(position) = request.int("position") {
            return Ok(vec![PagesEvent::MovePage(id.clone(), Shift::To(usize::try_from(position - 1).unwrap_or(0)))]);
        }
        let mut events = vec![PagesEvent::Show(id.clone())];
        for text in request.list("add") {
            let view = text.split_once('/').map(|(kind, view)| ViewRef { kind: kind.to_owned(), view: view.to_owned() });
            let known = &pages.catalogue().views;
            let view = view.filter(|view| known.iter().any(|entry| entry.view == *view)).ok_or_else(|| {
                let names: Vec<String> = known.iter().map(|entry| format!("{}/{}", entry.view.kind, entry.view.view)).collect();
                let near = app_agent::request::nearest(&text, names.iter().map(String::as_str));
                Failure::usage("view.unknown", format!("No widget is {text:?}.")).hint("`app page --views` lists what can be added, as KIND/VIEW.").details(json!({ "nearest": near }))
            })?;
            events.push(PagesEvent::Add(view));
        }
        let placed = pages.placements_of(id).unwrap_or_default();
        let number = |text: &str| {
            let held = text.parse::<u32>().ok().map(PlacementId).filter(|number| placed.iter().any(|placement| placement.id == *number));
            held.ok_or_else(|| Failure::usage("widget.unknown", format!("The page has no widget {text}.")))
        };
        let mut arranged = Vec::new();
        for text in request.list("remove") {
            arranged.push(PagesEvent::Remove(number(&text)?));
        }
        for (text, place) in request.pairs("place") {
            let widget = number(&text)?;
            let (x, y, w, h) = cell_of(&place).ok_or_else(|| Failure::usage("args.invalid", format!("--place takes N=X,Y,W,H with X and W as parts of the page's width, such as 0 or 1/3, and Y and H in rows, not {place:?}.")))?;
            arranged.extend([PagesEvent::Resize(widget, w, h), PagesEvent::Move(widget, x, y)]);
        }
        if !arranged.is_empty() {
            events.push(PagesEvent::Edit);
            events.extend(arranged);
            events.push(PagesEvent::Done);
        }
        Ok(events)
    }

    pub(super) fn compare(&mut self, placement: PlacementId, path: &std::path::Path, deadline: Instant) -> Result<(), Failure> {
        use app_state::layout::Reads;
        use app_state::session::Campaign;
        self.carry_out(vec![AppEvent::Assign(placement, path.to_owned())])?;
        self.without_drawing(|this| loop {
            let app = this.state_of();
            let slot = app.campaigns().holding(&path.to_owned()).and_then(|role| Some((role, app.campaigns().slot(role)?)));
            match slot {
                Some((role, _)) if app.pages().placement(placement).is_some_and(|placed| placed.reads == Reads::Role(role)) => return Ok(()),
                Some((_, slot)) if let Campaign::Failed { why, .. } = slot.state() => return Err(data::open_failure(path, why, data::Unopened::of_file(path))),
                None => return Err(Failure::usage("app.refused", "BattlePlan didn't open that campaign beside this one.")),
                _ => {}
            }
            if Instant::now() >= deadline {
                return Err(Failure::timeout(format!("{} didn't open within the timeout.", path.display())));
            }
            this.turn(1.0 / 60.0, Vec::new(), Vec::new())?;
            this.breathe();
        })
    }

    pub(super) fn edit_recording(&mut self, request: &Request) -> Result<Value, Failure> {
        let path = data::recording_path(request.path("recording").unwrap_or_default())?;
        let recording = app_details::native::campaign(&path).map_err(|error| data::open_failure(&path, &error.to_string(), data::Unopened::of_file(&path)))?;
        let (mut jobs, original, mut now) = (Vec::new(), path.clone(), path.clone());
        if let Some(name) = request.str("name") {
            jobs.push(Job::Rename { recording: recording.clone(), path, name: name.to_owned() });
        }
        if let Some(tag) = request.str("flag") {
            jobs.push(Job::Flag { recording: recording.clone(), tag: (tag != "none").then(|| tag.to_uppercase()) });
        }
        for job in jobs {
            self.carry_out(vec![AppEvent::Edits(EditsEvent::Do(job))])?;
            let deadline = Instant::now() + Duration::from_secs(30);
            while matches!(self.state_of().edits().task(), Task::Running { .. }) {
                if Instant::now() >= deadline {
                    return Err(Failure::timeout("BattlePlan was still changing the recording after 30 seconds."));
                }
                self.breathe();
                self.turn(0.0, Vec::new(), Vec::new())?;
            }
            let ended = match self.state_of().edits().task() {
                Task::Failed { why, .. } if now != original => Err(Failure::failed("recording.notChanged", format!("{why} The file itself was renamed first and is now {}.", now.display())).details(json!({ "path": now }))),
                Task::Failed { why, .. } => Err(Failure::failed("recording.notChanged", why.clone())),
                Task::Warned { why } => Ok(Some(why.clone())),
                _ => Ok(None),
            };
            if !matches!(ended, Ok(None)) {
                self.turn(0.0, vec![AppEvent::Edits(EditsEvent::Dismiss)], Vec::new())?;
            }
            self.warnings.extend(ended?.map(|why| Warning::new("recording.changedPartly", why)));
            now = self.state_of().edits().renamed().cloned().unwrap_or(now);
        }
        Ok(json!({ "path": now, "name": now.file_stem().map(|stem| stem.to_string_lossy()), "flag": self.state_of().edits().flag(&recording) }))
    }
}
