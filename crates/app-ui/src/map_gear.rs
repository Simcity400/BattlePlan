use app_state::app::{App, AppEvent, MapWrite};
use app_state::document::{SaveEvent, WriteStatus};
use app_state::map::MapSurface;
use app_state::map_settings::{counter_scope, Choice, Counters, MapChange, MapChoices, MapScope, Sound, Switch, Texture};
use app_state::session::NoteEdit;
use dashboard_core::protocol::{CounterFilter, ResolvedMapSettings};
use scene_style::TypeRole;
use taffy::prelude::*;

use crate::components::{self as kit_ui, AnchorRect, Kind, Kit, PopoverAlign, PopoverConfig, Size};
use crate::menu::{Menu, build};
use crate::icons::Icon;
use crate::chrome::Act;

pub const MAP_SETTINGS: &str = "Map Settings";
pub const FOG_OF_WAR: &str = "Fog Of War";
pub const CAMPAIGN_GRAPHICS: &str = "Campaign Graphics";
pub const WIDGET_GRAPHICS: &str = "Widget Graphics";
pub const ANTI_ALIASING: &str = "Anti-Aliasing";
pub const TEXTURE_QUALITY: &str = "Texture Quality";
pub const COUNTERS_SHOWN_FOR: &str = "Counters Shown For";
pub const ADVANCED: &str = "Advanced";
pub const PARTS_NOTE: &str = "Each part shows only while its main switch is on.";
pub const SOUND: &str = "Sound";
pub const SOUND_NOTE: &str = "Only the map you’re using plays sound and music, at these volumes.";
pub const NOT_SAVED: &str = "Not Saved";
pub const SOME_CHANGED: &str = "Some Settings Changed Here";
pub const GAME_SETTINGS: &str = "Game Settings";
pub const REVERT_TO_GAME: &str = "Revert To Game Settings";
pub const FOLLOWING_GAME: &str = "Following The Game";
pub const REVERT_TITLE: &str = "Revert to your game settings?";
pub const REVERT: &str = "Revert";
pub const RESET: &str = "Reset";
pub const CANCEL: &str = "Cancel";
pub const GAME_UNREAD: &str = "Couldn’t read your game’s graphics settings.";
pub const GAME_SETTINGS_UNREADABLE: &str = "Game Settings Unreadable";
pub const NO_CAMPAIGN: &str = "Load a campaign to configure its map graphics and visual mods.";
pub const ALL_COUNTRIES: &str = "All Countries";
pub const PLAYERS_ONLY: &str = "Players Only";
pub const CHOSEN_COUNTRIES: &str = "Chosen Countries";
pub const GAME_PARENT: &str = "the game settings";
pub const GLOBAL_PARENT: &str = "global defaults";
pub const CAMPAIGN_PARENT: &str = "campaign settings";

pub const QUALITY: &[(Switch, &str)] = &[
    (Switch::FullResolution, "Full Map Resolution"),
    (Switch::HighGfxShaders, "High-Quality Shaders"),
    (Switch::WaterReflections, "Water Reflections"),
    (Switch::Shadows, "Shadows"),
    (Switch::DayNight, "Day/Night Cycle"),
];

pub struct Item {
    pub switch: Switch,
    pub label: &'static str,
    pub parts: &'static [(Switch, &'static str)],
}

const fn item(switch: Switch, label: &'static str) -> Item {
    Item { switch, label, parts: &[] }
}

pub const GROUPS: &[(&str, &[Item])] = &[
    ("World", &[
        item(Switch::Water, "Water"),
        Item { switch: Switch::Borders, label: "Borders", parts: &[(Switch::LandBorders, "Land Borders"), (Switch::SeaBorders, "Sea Borders"), (Switch::DemilitarizedZones, "Demilitarised Zones"), (Switch::StraitCrossings, "Strait Crossings")] },
        item(Switch::Rivers, "Rivers"),
        item(Switch::Trees, "Trees"),
        Item { switch: Switch::Railways, label: "Railways", parts: &[(Switch::Rails, "Rails"), (Switch::RailwayBridges, "Railway Bridges"), (Switch::SupplyTrains, "Supply Trains")] },
        item(Switch::CitySprawl, "City Sprawl"),
        item(Switch::Buildings, "3D Buildings"),
        item(Switch::MapTable, "Map Table"),
        item(Switch::NuclearStrikes, "Nuclear Strikes"),
        item(Switch::BombardmentExplosions, "Bombardment Explosions"),
        item(Switch::MissileExplosions, "Missile Explosions"),
        item(Switch::Weather, "Weather Effects"),
        item(Switch::Sky, "Sky"),
    ]),
    ("Labels And Tooltips", &[
        item(Switch::CountryNames, "Country Names"),
        item(Switch::CityNames, "City Names"),
        Item {
            switch: Switch::MapText,
            label: "Floating Map Text",
            parts: &[
                (Switch::TextFakeDivisions, "Fake Divisions Revealed"),
                (Switch::TextRailwayGuns, "Railway Guns Overrun"),
                (Switch::TextBombardments, "Shore Bombardments"),
                (Switch::TextGenerals, "Generals Captured"),
                (Switch::TextParadrops, "Paradrop Landings"),
                (Switch::TextResistance, "Resistance Activity"),
                (Switch::TextBuildings, "Building Damage"),
            ],
        },
        item(Switch::Tooltips, "Tooltips"),
    ]),
    ("Units", &[
        Item { switch: Switch::Units, label: "3D Units", parts: &[(Switch::UnitFigures, "Unit Figures"), (Switch::Aircraft, "Aircraft")] },
        Item {
            switch: Switch::Counters,
            label: "Counters And Icons",
            parts: &[
                (Switch::LandCounters, "Division Counters"),
                (Switch::RailwayGunCounters, "Railway Gun Counters"),
                (Switch::NavalCounters, "Naval Counters"),
                (Switch::PortCounters, "Ships In Port"),
                (Switch::BaseIcons, "Base Icons"),
                (Switch::TheatrePins, "Theatre Pins"),
                (Switch::LandCombatMarkers, "Land Combat Markers"),
                (Switch::NavalMarkers, "Naval Combat Markers"),
                (Switch::RaidIcons, "Raid Icons"),
            ],
        },
        item(Switch::NatoCounters, "NATO Counters"),
        item(Switch::MovementArrows, "Selected Unit Arrows"),
    ]),
    ("Plans", &[
        Item {
            switch: Switch::BattlePlans,
            label: "Battle Plans",
            parts: &[
                (Switch::FrontLines, "Front Lines"),
                (Switch::OffensiveLines, "Offensive Lines"),
                (Switch::PlannedMovement, "Planned Movement"),
                (Switch::NavalInvasions, "Naval Invasions"),
                (Switch::Paradrops, "Paradrops"),
                (Switch::RaidPaths, "Raid Paths"),
                (Switch::PlanLabels, "Plan Labels"),
            ],
        },
        item(Switch::ShowAlliedPlans, "Allied Battle Plans"),
    ]),
];

pub const AIR_MISSIONS_TITLE: &str = "Aircraft Missions";
pub const AIR_MISSIONS: &[(Switch, &str)] = &[
    (Switch::AirPatrols, "Patrol Flights"),
    (Switch::AirReconnaissance, "Reconnaissance Flights"),
    (Switch::AirSupport, "Close Air Support Flights"),
    (Switch::AirBombing, "Bombing Flights"),
    (Switch::AirCombat, "Air Combat"),
    (Switch::AirKamikaze, "Kamikaze Strikes"),
    (Switch::AirSupply, "Air Supply Flights"),
    (Switch::AirMissiles, "Missiles"),
];

pub const SOUNDS: &[(Sound, &str)] = &[
    (Sound::Master, "Master Volume"),
    (Sound::Ambient, "Ambient Volume"),
    (Sound::Units, "Unit Volume"),
    (Sound::Combat, "Combat Volume"),
    (Sound::Interface, "Interface Volume"),
    (Sound::Voice, "Voice Volume"),
    (Sound::Music, "Music Volume"),
];

pub const TEXTURES: &[(Texture, &str)] = &[(Texture::High, "High"), (Texture::Medium, "Medium"), (Texture::Low, "Low")];

pub fn parts() -> impl Iterator<Item = (&'static str, &'static [(Switch, &'static str)])> {
    GROUPS.iter().flat_map(|(_, items)| items.iter()).filter(|item| !item.parts.is_empty()).map(|item| (item.label, item.parts)).chain(std::iter::once((AIR_MISSIONS_TITLE, AIR_MISSIONS)))
}

pub fn switch_label(switch: Switch) -> &'static str {
    let groups = GROUPS.iter().flat_map(|(_, items)| items.iter()).flat_map(|item| std::iter::once((item.switch, item.label)).chain(item.parts.iter().copied()));
    QUALITY.iter().copied().chain(groups).chain(AIR_MISSIONS.iter().copied()).find(|(held, _)| *held == switch).map_or("", |(_, label)| label)
}

pub fn choice_label(choice: Choice) -> &'static str {
    match choice {
        Choice::Switch(switch) => switch_label(switch),
        Choice::Samples => ANTI_ALIASING,
        Choice::Texture => TEXTURE_QUALITY,
        Choice::Volume(sound) => SOUNDS.iter().find(|(held, _)| *held == sound).map_or("", |(_, label)| label),
        Choice::Counters => COUNTERS_SHOWN_FOR,
        Choice::VisualMods => crate::map_mods::VISUAL_MODS,
    }
}

pub fn sentence(label: &str) -> String {
    label
        .split(' ')
        .map(|word| {
            let mut chars = word.chars();
            match (chars.next(), chars.next()) {
                (Some(first), Some(second)) if first.is_uppercase() && second.is_lowercase() => first.to_lowercase().chain(word.chars().skip(1)).collect(),
                _ => word.to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn named(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] if names.len() <= 3 => format!("{} and {last}", rest.join(", ")),
        [first, second, rest @ ..] => format!("{first}, {second} and {} others", rest.len()),
    }
}

pub fn failure_text(write: &MapWrite) -> Option<String> {
    if write.status != WriteStatus::Failed {
        return None;
    }
    let labels: Vec<String> = write.unsaved.iter().map(|choice| sentence(choice_label(*choice))).collect();
    let text = if labels.is_empty() || labels.len() > 3 {
        "Couldn’t save that change.".to_owned()
    } else {
        format!("Couldn’t save your {} to {}.", if labels.len() == 1 { "change" } else { "changes" }, named(&labels))
    };
    Some(text)
}

pub fn retry(scope: &MapScope) -> AppEvent {
    match scope {
        MapScope::Global => AppEvent::SettingsWrite(SaveEvent::Retry),
        MapScope::Campaign(_) => AppEvent::NotesWrite(SaveEvent::Retry),
        MapScope::Tile(_) => AppEvent::LayoutsWrite(SaveEvent::Retry),
    }
}

pub fn counters_label(filter: &CounterFilter) -> String {
    match filter {
        CounterFilter::All => ALL_COUNTRIES.to_owned(),
        CounterFilter::Players => PLAYERS_ONLY.to_owned(),
        CounterFilter::Countries { tags } => format!("{} chosen", tags.len()),
    }
}

pub fn samples_label(samples: u32) -> String {
    if samples <= 1 { "Off".to_owned() } else { format!("{samples}× MSAA") }
}

pub use app_base::ui_types::MapGearInputs as Inputs;

pub struct Scoped {
    pub scope: MapScope,
    pub own: MapChoices,
    pub parent: ResolvedMapSettings,
    pub write: MapWrite,
    pub parent_label: &'static str,
    pub remembered: Vec<String>,
}

impl Scoped {
    pub fn of(app: &App, inputs: &Inputs<'_>, scope: MapScope) -> Self {
        let surface = match scope {
            MapScope::Tile(id) => MapSurface::Widget(id),
            MapScope::Global | MapScope::Campaign(_) => MapSurface::Page,
        };
        let scopes = app.map_scopes(surface);
        let own = crate::map_settings::own_choices(scopes, &scope).cloned().unwrap_or_default();
        let parent = crate::map_settings::parent(&inputs.game.game, scopes, &scope);
        let parent_label = match scope {
            MapScope::Global => GAME_PARENT,
            MapScope::Campaign(_) => GLOBAL_PARENT,
            MapScope::Tile(_) => CAMPAIGN_PARENT,
        };
        let remembered = match (&scope, counter_scope(&scope), app.campaigns().shown()) {
            (MapScope::Campaign(_) | MapScope::Tile(_), Some(key), Some((recording, _))) => app.notes().value().of(&recording.id).and_then(|notes| notes.counter_countries.get(&key)).cloned().unwrap_or_default(),
            _ => Vec::new(),
        };
        let write = app.map_write(&scope);
        Self { scope, own, parent, write, parent_label, remembered }
    }

    pub fn set(&self, change: MapChange) -> Act {
        Act::app(AppEvent::MapChoice(self.scope.clone(), change))
    }

    fn unsaved(&self, choice: Choice) -> bool {
        self.write.status == WriteStatus::Failed && self.write.unsaved.contains(&choice)
    }

    pub fn label(&self, label: &str, choice: Choice) -> String {
        if self.unsaved(choice) { format!("{label} · {NOT_SAVED}") } else { label.to_owned() }
    }

    pub fn counters(&self) -> CounterFilter {
        self.own.counters.as_ref().map_or_else(|| self.parent.counters.clone(), crate::map_settings::filter)
    }
}

fn scope_key(scope: &MapScope) -> String {
    format!("{scope:?}")
}

fn reset_button(m: &mut Menu<'_>, scoped: &Scoped, label: &str) -> bool {
    let c = m.kit.c;
    let text = format!("Reset {} to {}", sentence(label), scoped.parent_label);
    let id = egui::Id::new(("map reset", scope_key(&scoped.scope), label.to_owned()));
    m.ghost(id, Icon::Refresh, &text, false, c.popover_action_size, c.popover_small_icon_size).clicked()
}

pub fn line<R>(m: &mut Menu<'_>, label: &str, role: TypeRole, trailing: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let c = m.kit.c;
    m.boxed(Style { min_size: taffy::Size { width: auto(), height: length(c.widget_settings_row_height) }, ..build::row(c.menu_row_gap) }, |m| {
        m.label(label, role, c.overlay_ink, false);
        m.row(c.button_gap, trailing)
    })
}

pub fn switch_value(scoped: &Scoped, switch: Switch) -> Option<bool> {
    scoped.own.switches.get(&switch).copied().or_else(|| crate::map_settings::shown(&scoped.parent.graphics, switch))
}

pub fn switch_control(m: &mut Menu<'_>, scoped: &Scoped, switch: Switch, label: &str, acts: &mut Vec<Act>) -> egui::Response {
    let own = scoped.own.switches.get(&switch).copied();
    let id = egui::Id::new(("map switch", scope_key(&scoped.scope), switch));
    if own.is_some() && reset_button(m, scoped, label) {
        acts.push(scoped.set(MapChange::Switch(switch, None)));
    }
    match switch_value(scoped, switch) {
        Some(mut on) => {
            let response = m.switch(id, &mut on, label);
            if response.changed() {
                acts.push(scoped.set(MapChange::Switch(switch, Some(on))));
            }
            response
        }
        None => m.switch_held(id, label),
    }
}

pub fn switch_row(m: &mut Menu<'_>, scoped: &Scoped, switch: Switch, label: &str, acts: &mut Vec<Act>) {
    line(m, &scoped.label(label, Choice::Switch(switch)), TypeRole::Body, |m| {
        switch_control(m, scoped, switch, label, acts);
    });
}

fn tabs_row<T: PartialEq + Clone>(m: &mut Menu<'_>, id: egui::Id, label: &str, current: &T, options: &[(T, String)], mut set: impl FnMut(T)) {
    let c = m.kit.c;
    let style = Style { flex_wrap: FlexWrap::Wrap, gap: taffy::Size { width: length(c.menu_row_gap), height: length(c.popover_compact_pad) }, min_size: taffy::Size { width: auto(), height: length(c.widget_settings_row_height) }, ..build::row(c.menu_row_gap) };
    m.boxed(style, |m| {
        m.text(label, TypeRole::Body, c.overlay_ink);
        m.filler();
        let labels: Vec<&str> = options.iter().map(|(_, name)| name.as_str()).collect();
        let selected = options.iter().position(|(value, _)| value == current);
        if let Some(at) = m.segments(id, &labels, &[], selected, false)
            && let Some((value, _)) = options.get(at)
            && value != current
        {
            set(value.clone());
        }
    });
}

pub fn samples_options(scoped: &Scoped, supported: Option<&[u32]>) -> Vec<(Option<u8>, String)> {
    let parent = format!("Default ({})", samples_label(scoped.parent.graphics.samples));
    let mut options = vec![(None, parent)];
    options.extend(app_state::map_settings::SAMPLE_COUNTS.iter().filter(|count| supported.is_none_or(|supported| supported.contains(&u32::from(**count)))).map(|count| (Some(*count), samples_label(u32::from(*count)))));
    options
}

pub fn texture_options(scoped: &Scoped) -> Vec<(Option<Texture>, String)> {
    let shown = crate::map_settings::texture(scoped.parent.graphics.texture_quality);
    let parent = TEXTURES.iter().find(|(texture, _)| *texture == shown).map_or("", |(_, name)| name);
    let mut options = vec![(None, format!("Default ({parent})"))];
    options.extend(TEXTURES.iter().map(|(texture, name)| (Some(*texture), (*name).to_owned())));
    options
}

pub fn samples_row(m: &mut Menu<'_>, scoped: &Scoped, supported: Option<&[u32]>, acts: &mut Vec<Act>) {
    let options = samples_options(scoped, supported);
    let label = scoped.label(ANTI_ALIASING, Choice::Samples);
    tabs_row(m, egui::Id::new(("map samples", scope_key(&scoped.scope))), &label, &scoped.own.samples, &options, |samples| acts.push(scoped.set(MapChange::Samples(samples))));
}

pub fn texture_row(m: &mut Menu<'_>, scoped: &Scoped, acts: &mut Vec<Act>) {
    let options = texture_options(scoped);
    let label = scoped.label(TEXTURE_QUALITY, Choice::Texture);
    tabs_row(m, egui::Id::new(("map texture", scope_key(&scoped.scope))), &label, &scoped.own.texture, &options, |texture| acts.push(scoped.set(MapChange::Texture(texture))));
}

#[derive(Clone, PartialEq)]
enum Shown {
    Inherit,
    All,
    Players,
    Chosen,
}

fn counters_options(scoped: &Scoped) -> (Shown, Vec<(Shown, String)>) {
    let current = match &scoped.own.counters {
        None => Shown::Inherit,
        Some(Counters::All) => Shown::All,
        Some(Counters::Players) => Shown::Players,
        Some(Counters::Countries(_)) => Shown::Chosen,
    };
    let mut options = vec![(Shown::Inherit, format!("Default ({})", counters_label(&scoped.parent.counters))), (Shown::All, ALL_COUNTRIES.to_owned()), (Shown::Players, PLAYERS_ONLY.to_owned())];
    if scoped.scope != MapScope::Global {
        options.push((Shown::Chosen, CHOSEN_COUNTRIES.to_owned()));
    }
    (current, options)
}

fn counters_chosen(app: &App, scoped: &Scoped, next: Shown, acts: &mut Vec<Act>) {
    if let (Some(Counters::Countries(tags)), Some(key), Some((recording, _))) = (&scoped.own.counters, counter_scope(&scoped.scope), app.campaigns().shown()) {
        acts.push(Act::app(AppEvent::Note(NoteEdit::Counter(recording.id.clone(), key, tags.clone()))));
    }
    let chosen = match scoped.counters() {
        CounterFilter::Countries { tags } => tags,
        _ => scoped.remembered.clone(),
    };
    acts.push(scoped.set(MapChange::Counters(match next {
        Shown::Inherit => None,
        Shown::All => Some(Counters::All),
        Shown::Players => Some(Counters::Players),
        Shown::Chosen => Some(Counters::Countries(chosen)),
    })));
}

pub fn counters_row(m: &mut Menu<'_>, app: &App, scoped: &Scoped, acts: &mut Vec<Act>) {
    let (current, options) = counters_options(scoped);
    let label = scoped.label(COUNTERS_SHOWN_FOR, Choice::Counters);
    tabs_row(m, egui::Id::new(("map counters", scope_key(&scoped.scope))), &label, &current, &options, |next| counters_chosen(app, scoped, next, acts));
}

pub fn counters_segments(m: &mut Menu<'_>, app: &App, scoped: &Scoped, acts: &mut Vec<Act>) {
    let (current, options) = counters_options(scoped);
    let labels: Vec<&str> = options.iter().map(|(_, name)| name.as_str()).collect();
    let selected = options.iter().position(|(value, _)| *value == current);
    if let Some(at) = m.segments(egui::Id::new(("map counters", scope_key(&scoped.scope))), &labels, &[], selected, true)
        && let Some((value, _)) = options.get(at)
        && *value != current
    {
        counters_chosen(app, scoped, value.clone(), acts);
    }
}

pub fn chosen_countries(m: &mut Menu<'_>, scoped: &Scoped, countries: &[crate::header::Country], acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let CounterFilter::Countries { tags } = scoped.counters() else { return };
    let count = tags.len();
    m.note(&format!("{count} {}: add or remove", if count == 1 { "country" } else { "countries" }));
    let id = egui::Id::new(("chosen countries", scope_key(&scoped.scope)));
    m.list(id, countries.len(), c.menu_row_min_height, c.popover_initial_extent, |m, at| {
        let country = &countries[at];
        let chosen = tags.contains(&country.tag);
        let name = country.display_name().map_or_else(|| country.tag.clone(), |name| format!("{name} ({})", country.tag));
        if m.choice(id.with(&country.tag), &name, chosen).clicked() {
            let next: Vec<String> = if chosen { tags.iter().filter(|tag| **tag != country.tag).cloned().collect() } else { tags.iter().cloned().chain(std::iter::once(country.tag.clone())).collect() };
            acts.push(scoped.set(MapChange::Counters(Some(Counters::Countries(next)))));
        }
    });
}

pub fn volume_control(m: &mut Menu<'_>, scoped: &Scoped, sound: Sound, label: &str, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let own = scoped.own.volumes.get(&sound).copied();
    let value = own.map_or_else(|| crate::map_settings::volume(&scoped.parent.audio, sound), f32::from);
    let id = egui::Id::new(("map volume", scope_key(&scoped.scope), sound));
    let ctx = m.ctx();
    let mut moving = f64::from(ctx.data(|data| data.get_temp::<f32>(id)).unwrap_or(value));
    if own.is_some() && reset_button(m, scoped, label) {
        acts.push(scoped.set(MapChange::Volume(sound, None)));
    }
    let loudest = f64::from(app_state::map_settings::LOUDEST);
    let response = m.slider(id.with("slider"), &mut moving, 0.0..=loudest, 1.0, c.settings_slider_width, label);
    crate::settings_page::readout(m, &crate::settings_page::percent_readout(moving / loudest * 100.0));
    if response.dragged() {
        ctx.data_mut(|data| data.insert_temp(id, moving as f32));
    } else {
        ctx.data_mut(|data| data.remove::<f32>(id));
    }
    let settled = response.drag_stopped() || (response.changed() && !response.dragged());
    if settled && (moving.round() as f32 - value.round()).abs() > f32::EPSILON {
        acts.push(scoped.set(MapChange::Volume(sound, Some(moving.round().clamp(0.0, loudest) as u8))));
    }
}

pub fn volume_row(m: &mut Menu<'_>, scoped: &Scoped, sound: Sound, label: &str, acts: &mut Vec<Act>) {
    line(m, &scoped.label(label, Choice::Volume(sound)), TypeRole::Body, |m| volume_control(m, scoped, sound, label, acts));
}

pub const MAP_SETTINGS_NOT_SAVED: &str = "Map Settings Not Saved";
pub const MODS_UNAVAILABLE: &str = "Mods Unavailable";
pub const FOLDERS_UNSET: &str = "Folders Not Set";

pub fn failure(m: &mut Menu<'_>, id: egui::Id, shown: &kit_ui::Status<'_>, recover: Act, acts: &mut Vec<Act>) {
    let press = m.status(id, shown);
    acts.extend(kit_ui::status_act(press, shown, || Some(recover)));
}

pub fn unsaved_status<'a>(write: &'a MapWrite, reason: &'a str) -> kit_ui::Status<'a> {
    kit_ui::Status::failed(MAP_SETTINGS_NOT_SAVED).action(crate::chrome::TRY_AGAIN).reason(reason).details(write.why.as_deref().unwrap_or_default())
}

pub fn mods_failed(m: &mut Menu<'_>, why: &str, acts: &mut Vec<Act>) {
    failure(m, egui::Id::new("visual mods failed"), &chrome_controls::status::failure(MODS_UNAVAILABLE, crate::chrome::TRY_AGAIN, why), Act::RefreshVisualMods, acts);
}

pub fn folders_unset(m: &mut Menu<'_>, acts: &mut Vec<Act>) {
    let shown = kit_ui::Status::new(kit_ui::StatusTone::Warning, FOLDERS_UNSET).action(crate::chrome::OPEN_FOLDER_SETTINGS).reason(crate::map_mods::NO_FOLDERS);
    failure(m, egui::Id::new("visual mods folders unset"), &shown, Act::app(AppEvent::Go(app_state::app::Location::Settings(app_state::app::Section::Folders))), acts);
}

pub fn failure_line(m: &mut Menu<'_>, scoped: &Scoped, acts: &mut Vec<Act>) {
    if let Some(reason) = failure_text(&scoped.write) {
        failure(m, egui::Id::new("map settings not saved"), &unsaved_status(&scoped.write, &reason), Act::app(retry(&scoped.scope)), acts);
    }
}

fn confirming_key(scope: &MapScope) -> egui::Id {
    egui::Id::new(("map settings reset", scope_key(scope)))
}

pub struct Ask<'a> {
    pub title: &'a str,
    pub detail: &'a str,
    pub action: &'a str,
}

pub enum Asked {
    Pressed,
    Confirmed,
}

pub fn ask(m: &mut Menu<'_>, key: egui::Id, opener: &str, icon: Option<Icon>, asked: Option<Ask<'_>>) -> Option<Asked> {
    let c = m.kit.c;
    let ctx = m.ctx();
    let confirming = asked.is_some() && ctx.data(|data| data.get_temp::<bool>(key)).unwrap_or(false);
    let Some(Ask { title, detail, action }) = asked.filter(|_| confirming) else {
        let pressed = m.boxed(Style { align_self: Some(AlignSelf::FLEX_START), ..build::row(0.0) }, |m| m.button_as(key.with("open"), Kind::Secondary, Size::Small, icon, opener, true).clicked());
        if pressed {
            ctx.data_mut(|data| data.insert_temp(key, true));
        }
        return pressed.then_some(Asked::Pressed);
    };
    let mut chosen = None;
    m.column(c.popover_compact_pad, |m| {
        m.wrapped(title, TypeRole::BodyStrong, c.overlay_ink);
        m.note(detail);
        m.row(c.button_gap, |m| {
            if m.button_as(key.with("confirm"), Kind::Primary, Size::Small, None, action, true).clicked() {
                chosen = Some(Asked::Confirmed);
                ctx.data_mut(|data| data.remove::<bool>(key));
            }
            let escaped = ctx.input(|input| input.key_pressed(egui::Key::Escape));
            if escaped {
                m.scope.consume_escape();
            }
            if m.button_as(key.with("cancel"), Kind::Secondary, Size::Small, None, CANCEL, true).clicked() || escaped {
                ctx.data_mut(|data| data.remove::<bool>(key));
            }
        });
    });
    chosen
}

pub fn reset_scope(m: &mut Menu<'_>, scoped: &Scoped, changed: &str, acts: &mut Vec<Act>) {
    if !scoped.own.overrides() {
        return;
    }
    let (title, detail, action, opener) = match scoped.scope {
        MapScope::Global => (REVERT_TITLE.to_owned(), format!("{changed} you changed here follow your game settings again, and music returns to off. Campaign and map widget overrides and visual mods stay."), REVERT, REVERT_TO_GAME.to_owned()),
        _ => (format!("Use {} again?", scoped.parent_label), format!("{changed} you changed here follow {} again. Visual mods stay.", scoped.parent_label), RESET, format!("Use {}", scoped.parent_label)),
    };
    if let Some(Asked::Confirmed) = ask(m, confirming_key(&scoped.scope), &opener, Some(Icon::Refresh), Some(Ask { title: &title, detail: &detail, action })) {
        acts.push(scoped.set(MapChange::Inherit));
    }
}

pub fn changed_groups(own: &MapChoices) -> String {
    let groups: Vec<&str> = [
        (!own.switches.is_empty() || own.samples.is_some() || own.texture.is_some(), "map graphics"),
        (!own.volumes.is_empty(), "sound volumes"),
        (own.counters.is_some(), "the counter filter"),
    ]
    .into_iter()
    .filter_map(|(on, name)| on.then_some(name))
    .collect();
    let list = match groups.as_slice() {
        [] => "settings".to_owned(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    let mut chars = list.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

fn advanced_open_key(scope: &MapScope) -> egui::Id {
    egui::Id::new(("map settings advanced", scope_key(scope)))
}

pub fn popover_id() -> egui::Id {
    egui::Id::new("map settings popover")
}

pub fn popover(ctx: &egui::Context, kit: &Kit, app: &App, inputs: &Inputs<'_>, id: egui::Id, anchor: AnchorRect, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let height = (ctx.content_rect().height() - anchor.rect.bottom() - c.popover_edge - c.popover_edge).max(c.popover_min_size);
    let config = PopoverConfig::new(id, anchor, MAP_SETTINGS).align(PopoverAlign::End).width(c.popover_width).max_height(height).opener(kit_ui::popover_opener(ctx, id));
    let out = crate::menu::popover(ctx, kit, config, |m| {
        m.caption(MAP_SETTINGS);
        let c = m.kit.c;
        m.boxed(Style { padding: build::pad(c.menu_row_pad_x, 0.0), ..build::column(c.popover_gap) }, |m| {
            let Some(scope) = app.map_scope(MapSurface::Page) else {
                m.note(NO_CAMPAIGN);
                return;
            };
            let scoped = Scoped::of(app, inputs, scope);
            fog_row(m, app, &scoped, acts);
            body(m, app, inputs, &scoped, acts);
            crate::map_mods::section(m, inputs, &scoped, acts);
        });
    });
    if out.closed {
        kit_ui::popover_close(ctx, id, false);
    }
}

fn fog_row(m: &mut Menu<'_>, app: &App, scoped: &Scoped, acts: &mut Vec<Act>) {
    let own = match (&scoped.scope, app.campaigns().shown()) {
        (MapScope::Campaign(_), Some((recording, _))) => app.notes().value().of(&recording.id).and_then(|notes| notes.map.fog),
        _ => None,
    };
    let mut on = app.map_toggles(MapSurface::Page).fog;
    line(m, FOG_OF_WAR, TypeRole::BodyStrong, |m| {
        if own.is_some() && reset_button(m, scoped, FOG_OF_WAR) {
            acts.push(scoped.set(MapChange::Fog(None)));
        }
        if m.switch(egui::Id::new(("map fog", scope_key(&scoped.scope))), &mut on, FOG_OF_WAR).changed() {
            acts.push(scoped.set(MapChange::Fog(Some(on))));
        }
    });
}

pub fn body(m: &mut Menu<'_>, app: &App, inputs: &Inputs<'_>, scoped: &Scoped, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let title = if matches!(scoped.scope, MapScope::Tile(_)) { WIDGET_GRAPHICS } else { CAMPAIGN_GRAPHICS };
    m.row(c.menu_row_gap, |m| {
        m.text(title, TypeRole::BodyStrong, c.overlay_ink);
        let pill = if scoped.own.overrides() { SOME_CHANGED.to_owned() } else { format!("Using {}", scoped.parent_label) };
        m.label(&pill, TypeRole::Label, c.quiet_ink, false);
    });
    failure_line(m, scoped, acts);
    samples_row(m, scoped, dashboard_core::map_settings::sample_counts().as_deref(), acts);
    texture_row(m, scoped, acts);
    for (switch, label) in QUALITY {
        switch_row(m, scoped, *switch, label, acts);
    }
    for (group, items) in GROUPS {
        m.group(group);
        for item in *items {
            switch_row(m, scoped, item.switch, item.label, acts);
        }
    }
    counters_row(m, app, scoped, acts);
    chosen_countries(m, scoped, inputs.countries, acts);
    let key = advanced_open_key(&scoped.scope);
    let ctx = m.ctx();
    let open = ctx.data(|data| data.get_temp::<bool>(key)).unwrap_or(false);
    if m.row_choice(key.with("row"), open, ADVANCED).clicked() {
        ctx.data_mut(|data| data.insert_temp(key, !open));
    }
    if open {
        m.note(PARTS_NOTE);
        for (title, rows) in parts() {
            m.group(title);
            for (switch, label) in rows {
                switch_row(m, scoped, *switch, label, acts);
            }
        }
    }
    m.group(SOUND);
    m.note(SOUND_NOTE);
    for (sound, label) in SOUNDS {
        volume_row(m, scoped, *sound, label, acts);
    }
    reset_scope(m, scoped, &changed_groups(&scoped.own), acts);
}
