use app_state::app::{App, AppEvent, MapWrite};
use app_state::document::{SaveEvent, WriteStatus};
use app_state::map_settings::{Choice, MapChange, MapChoices, Sound, Switch, Texture};
use dashboard_core::protocol::ResolvedMapSettings;
use scene_style::TypeRole;
use taffy::prelude::*;

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Size};
use crate::icons::Icon;
use crate::menu::{Menu, build};

pub const ANTI_ALIASING: &str = "Anti-Aliasing";
pub const TEXTURE_QUALITY: &str = "Texture Quality";
pub const PARTS_NOTE: &str = "Each part shows only while its main switch is on.";
pub const SOUND: &str = "Sound";
pub const NOT_SAVED: &str = "Not Saved";
pub const GAME_SETTINGS: &str = "Game Settings";
pub const REVERT_TO_GAME: &str = "Revert To Game Settings";
pub const REVERT_TITLE: &str = "Revert to your game settings?";
pub const REVERT: &str = "Revert";
pub const CANCEL: &str = "Cancel";
pub const GAME_UNREAD: &str = "Couldn’t read your game’s graphics settings.";
pub const FOLLOWING_GAME: &str = "Following The Game";
pub use crate::map_gear::FOG_OF_WAR;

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
                (Switch::RailwayGunCounters, "Railway-Gun Counters"),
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
        Choice::VisualMods => crate::map_mods::VISUAL_MODS,
    }
}

pub fn sentence(label: &str) -> String {
    let mut words = label.split(' ').map(|word| {
        let mut chars = word.chars();
        match (chars.next(), chars.next()) {
            (Some(first), Some(second)) if first.is_uppercase() && second.is_lowercase() => first.to_lowercase().chain(word.chars().skip(1)).collect(),
            _ => word.to_owned(),
        }
    });
    let first = words.next().unwrap_or_default();
    std::iter::once(first).chain(words).collect::<Vec<_>>().join(" ")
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

pub fn samples_label(samples: u32) -> String {
    if samples <= 1 { "Off".to_owned() } else { format!("{samples}× MSAA") }
}

pub use app_base::ui_types::MapGearInputs as Inputs;

pub struct Global {
    pub own: MapChoices,
    pub parent: ResolvedMapSettings,
    pub write: MapWrite,
}

impl Global {
    pub fn of(app: &App, inputs: &Inputs<'_>) -> Self {
        Self { own: app.settings().value().map.choices.clone(), parent: crate::map_settings::root(&inputs.game.game), write: app.map_write() }
    }

    pub fn shown(&self, switch: Switch) -> Option<bool> {
        self.own.switches.get(&switch).copied().or_else(|| crate::map_settings::shown(&self.parent.graphics, switch))
    }

    fn unsaved(&self, choice: Choice) -> bool {
        self.write.status == WriteStatus::Failed && self.write.unsaved.contains(&choice)
    }

    pub fn label(&self, label: &str, choice: Choice) -> String {
        if self.unsaved(choice) { format!("{label} · {NOT_SAVED}") } else { label.to_owned() }
    }
}

pub fn set(change: MapChange) -> Act {
    Act::app(AppEvent::MapChoice(change))
}

pub fn retry() -> AppEvent {
    AppEvent::SettingsWrite(SaveEvent::Retry)
}

pub fn switch_value(global: &Global, switch: Switch) -> Option<bool> {
    global.shown(switch)
}

fn reset_button(m: &mut Menu<'_>, label: &str) -> bool {
    let c = m.kit.c;
    let text = format!("Reset {} To Game Settings", label);
    m.ghost(egui::Id::new(("map reset", label.to_owned())), Icon::Refresh, &text, false, c.popover_action_size, c.popover_small_icon_size).clicked()
}

pub fn switch_control(m: &mut Menu<'_>, global: &Global, switch: Switch, label: &str, acts: &mut Vec<Act>) -> egui::Response {
    let id = egui::Id::new(("map switch", switch));
    if global.own.switches.contains_key(&switch) && reset_button(m, label) {
        acts.push(set(MapChange::Switch(switch, None)));
    }
    match global.shown(switch) {
        Some(mut on) => {
            let response = m.switch(id, &mut on, label);
            if response.changed() {
                acts.push(set(MapChange::Switch(switch, Some(on))));
            }
            response
        }
        None => {
            let held = m.switch_held(id, label);
            kit_ui::on_hover_tooltip(held, &m.kit, GAME_UNREAD, false)
        }
    }
}

pub fn samples_options(global: &Global, supported: Option<&[u32]>) -> Vec<(Option<u8>, String)> {
    let mut options = vec![(None, format!("Default ({})", samples_label(global.parent.graphics.samples)))];
    options.extend(app_state::map_settings::SAMPLE_COUNTS.iter().filter(|count| supported.is_none_or(|supported| supported.contains(&u32::from(**count)))).map(|count| (Some(*count), samples_label(u32::from(*count)))));
    options
}

pub fn texture_options(global: &Global) -> Vec<(Option<Texture>, String)> {
    let shown = crate::map_settings::texture(global.parent.graphics.texture_quality);
    let parent = TEXTURES.iter().find(|(texture, _)| *texture == shown).map_or("", |(_, name)| name);
    let mut options = vec![(None, format!("Default ({parent})"))];
    options.extend(TEXTURES.iter().map(|(texture, name)| (Some(*texture), (*name).to_owned())));
    options
}

pub fn volume_control(m: &mut Menu<'_>, global: &Global, sound: Sound, label: &str, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let value = global.own.volumes.get(&sound).copied().map_or_else(|| crate::map_settings::volume(&global.parent.audio, sound), f32::from);
    let id = egui::Id::new(("map volume", sound));
    let ctx = m.ctx();
    let mut moving = f64::from(ctx.data(|data| data.get_temp::<f32>(id)).unwrap_or(value));
    if global.own.volumes.contains_key(&sound) && reset_button(m, label) {
        acts.push(set(MapChange::Volume(sound, None)));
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
        acts.push(set(MapChange::Volume(sound, Some(moving.round().clamp(0.0, loudest) as u8))));
    }
}

pub fn line<R>(m: &mut Menu<'_>, label: &str, role: TypeRole, trailing: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let c = m.kit.c;
    m.boxed(Style { min_size: taffy::Size { width: auto(), height: length(c.widget_settings_row_height) }, ..build::row(c.menu_row_gap) }, |m| {
        m.label(label, role, c.overlay_ink, false);
        m.row(c.button_gap, trailing)
    })
}

pub fn switch_row_as(m: &mut Menu<'_>, global: &Global, switch: Switch, label: &str, id: egui::Id, acts: &mut Vec<Act>) {
    line(m, &global.label(label, Choice::Switch(switch)), TypeRole::Body, |m| match global.shown(switch) {
        Some(mut on) => {
            if m.switch(id, &mut on, label).changed() {
                acts.push(set(MapChange::Switch(switch, Some(on))));
            }
        }
        None => {
            let held = m.switch_held(id, label);
            let _ = kit_ui::on_hover_tooltip(held, &m.kit, GAME_UNREAD, false);
        }
    });
}

pub const MAP_SETTINGS_NOT_SAVED: &str = "Map Settings Not Saved";
pub const MODS_UNAVAILABLE: &str = "Mods Unavailable";
pub const FOLDERS_UNSET: &str = "Folders Not Set";
pub const GAME_SETTINGS_UNREADABLE: &str = "Game Settings Unreadable";

pub fn failure(m: &mut Menu<'_>, id: egui::Id, shown: &kit_ui::Status<'_>, recover: Act, acts: &mut Vec<Act>) {
    let press = m.status(id, shown);
    acts.extend(kit_ui::status_act(press, shown, || Some(recover)));
}

pub fn unsaved_status<'a>(write: &'a MapWrite, reason: &'a str) -> kit_ui::Status<'a> {
    kit_ui::Status::failed(MAP_SETTINGS_NOT_SAVED).action(crate::chrome::TRY_AGAIN).reason(reason).details(write.why.as_deref().unwrap_or_default())
}

pub fn unsaved_line(m: &mut Menu<'_>, write: &MapWrite, acts: &mut Vec<Act>) {
    if let Some(reason) = failure_text(write) {
        failure(m, egui::Id::new("map settings not saved"), &unsaved_status(write, &reason), Act::app(retry()), acts);
    }
}

pub fn mods_failed(m: &mut Menu<'_>, why: &str, acts: &mut Vec<Act>) {
    failure(m, egui::Id::new("visual mods failed"), &chrome_controls::status::failure(MODS_UNAVAILABLE, crate::chrome::TRY_AGAIN, why), Act::RefreshVisualMods, acts);
}

pub fn folders_unset(m: &mut Menu<'_>, acts: &mut Vec<Act>) {
    let shown = kit_ui::Status::new(kit_ui::StatusTone::Warning, FOLDERS_UNSET).action(crate::chrome::OPEN_FOLDER_SETTINGS).reason(crate::map_mods::NO_FOLDERS);
    failure(m, egui::Id::new("visual mods folders unset"), &shown, Act::app(AppEvent::Go(app_state::app::Location::Settings(app_state::app::Section::Folders))), acts);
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

