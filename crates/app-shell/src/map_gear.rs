use app_state::app::{App, AppEvent, MapWrite};
use app_state::document::{SaveEvent, WriteStatus};
use app_state::map::MapSurface;
use app_state::map_settings::{counter_scope, Choice, Counters, MapChange, MapChoices, MapScope, Sound, Switch, Texture};
use app_state::session::NoteEdit;
use dashboard_core::protocol::{CounterFilter, ResolvedMapSettings};
use egui::{Align, Layout, Ui};
use scene_style::TypeRole;

use crate::components::{self as kit_ui, AnchorRect, Kind, Kit, PopoverAlign, PopoverConfig, Size};
use crate::icons::Icon;
use crate::chrome::Act;

pub const MAP_SETTINGS: &str = "Map settings";
pub const FOG_OF_WAR: &str = "Fog of war";
pub const CAMPAIGN_GRAPHICS: &str = "Campaign graphics";
pub const WIDGET_GRAPHICS: &str = "Widget graphics";
pub const ANTI_ALIASING: &str = "Anti-aliasing";
pub const TEXTURE_QUALITY: &str = "Texture quality";
pub const COUNTERS_SHOWN_FOR: &str = "Counters shown for";
pub const ADVANCED: &str = "Advanced";
pub const PARTS_NOTE: &str = "Each part shows only while its main switch is on.";
pub const SOUND: &str = "Sound";
pub const SOUND_NOTE: &str = "Only the map you’re using plays sound and music, at these volumes.";
pub const NOT_SAVED: &str = "Not saved";
pub const SOME_CHANGED: &str = "Some settings changed here";
pub const GAME_SETTINGS: &str = "Game settings";
pub const REVERT_TO_GAME: &str = "Revert to game settings";
pub const FOLLOWING_GAME: &str = "Following the game";
pub const REVERT_TITLE: &str = "Revert to your game settings?";
pub const REVERT: &str = "Revert";
pub const RESET: &str = "Reset";
pub const CANCEL: &str = "Cancel";
pub const GAME_UNREAD: &str = "Couldn’t read your game’s graphics settings.";
pub const NO_CAMPAIGN: &str = "Load a campaign to configure its map graphics and visual mods.";
pub const ALL_COUNTRIES: &str = "All countries";
pub const PLAYERS_ONLY: &str = "Players only";
pub const CHOSEN_COUNTRIES: &str = "Chosen countries";
pub const GAME_PARENT: &str = "the game settings";
pub const GLOBAL_PARENT: &str = "global defaults";
pub const CAMPAIGN_PARENT: &str = "campaign settings";

pub const QUALITY: &[(Switch, &str)] = &[
    (Switch::FullResolution, "Full map resolution"),
    (Switch::HighGfxShaders, "High-quality shaders"),
    (Switch::WaterReflections, "Water reflections"),
    (Switch::Shadows, "Shadows"),
    (Switch::DayNight, "Day/night cycle"),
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
        Item { switch: Switch::Borders, label: "Borders", parts: &[(Switch::LandBorders, "Land borders"), (Switch::SeaBorders, "Sea borders"), (Switch::DemilitarizedZones, "Demilitarised zones"), (Switch::StraitCrossings, "Strait crossings")] },
        item(Switch::Rivers, "Rivers"),
        item(Switch::Trees, "Trees"),
        Item { switch: Switch::Railways, label: "Railways", parts: &[(Switch::Rails, "Rails"), (Switch::RailwayBridges, "Railway bridges"), (Switch::SupplyTrains, "Supply trains")] },
        item(Switch::CitySprawl, "City sprawl"),
        item(Switch::Buildings, "3D buildings"),
        item(Switch::MapTable, "Map table"),
        item(Switch::NuclearStrikes, "Nuclear strikes"),
        item(Switch::BombardmentExplosions, "Bombardment explosions"),
        item(Switch::MissileExplosions, "Missile explosions"),
        item(Switch::Weather, "Weather effects"),
        item(Switch::Sky, "Sky"),
    ]),
    ("Labels and tooltips", &[
        item(Switch::CountryNames, "Country names"),
        item(Switch::CityNames, "City names"),
        Item {
            switch: Switch::MapText,
            label: "Floating map text",
            parts: &[
                (Switch::TextFakeDivisions, "Fake divisions revealed"),
                (Switch::TextRailwayGuns, "Railway guns overrun"),
                (Switch::TextBombardments, "Shore bombardments"),
                (Switch::TextGenerals, "Generals captured"),
                (Switch::TextParadrops, "Paradrop landings"),
                (Switch::TextResistance, "Resistance activity"),
                (Switch::TextBuildings, "Building damage"),
            ],
        },
        item(Switch::Tooltips, "Tooltips"),
    ]),
    ("Units", &[
        Item { switch: Switch::Units, label: "3D units", parts: &[(Switch::UnitFigures, "Unit figures"), (Switch::Aircraft, "Aircraft")] },
        Item {
            switch: Switch::Counters,
            label: "Counters and icons",
            parts: &[
                (Switch::LandCounters, "Division counters"),
                (Switch::RailwayGunCounters, "Railway-gun counters"),
                (Switch::NavalCounters, "Naval counters"),
                (Switch::PortCounters, "Ships in port"),
                (Switch::BaseIcons, "Base icons"),
                (Switch::TheatrePins, "Theatre pins"),
                (Switch::LandCombatMarkers, "Land combat markers"),
                (Switch::NavalMarkers, "Naval combat markers"),
                (Switch::RaidIcons, "Raid icons"),
            ],
        },
        item(Switch::NatoCounters, "NATO counters"),
        item(Switch::MovementArrows, "Selected unit arrows"),
    ]),
    ("Plans", &[
        Item {
            switch: Switch::BattlePlans,
            label: "Battle plans",
            parts: &[
                (Switch::FrontLines, "Front lines"),
                (Switch::OffensiveLines, "Offensive lines"),
                (Switch::PlannedMovement, "Planned movement"),
                (Switch::NavalInvasions, "Naval invasions"),
                (Switch::Paradrops, "Paradrops"),
                (Switch::RaidPaths, "Raid paths"),
                (Switch::PlanLabels, "Plan labels"),
            ],
        },
        item(Switch::ShowAlliedPlans, "Allied battle plans"),
    ]),
];

pub const AIR_MISSIONS_TITLE: &str = "Aircraft missions";
pub const AIR_MISSIONS: &[(Switch, &str)] = &[
    (Switch::AirPatrols, "Patrol flights"),
    (Switch::AirReconnaissance, "Reconnaissance flights"),
    (Switch::AirSupport, "Close air support flights"),
    (Switch::AirBombing, "Bombing flights"),
    (Switch::AirCombat, "Air combat"),
    (Switch::AirKamikaze, "Kamikaze strikes"),
    (Switch::AirSupply, "Air supply flights"),
    (Switch::AirMissiles, "Missiles"),
];

pub const SOUNDS: &[(Sound, &str)] = &[
    (Sound::Master, "Master volume"),
    (Sound::Ambient, "Ambient volume"),
    (Sound::Units, "Unit volume"),
    (Sound::Combat, "Combat volume"),
    (Sound::Interface, "Interface volume"),
    (Sound::Voice, "Voice volume"),
    (Sound::Music, "Music volume"),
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
    let mut chars = label.chars();
    match (chars.next(), chars.next()) {
        (Some(first), Some(second)) if first.is_uppercase() && second.is_lowercase() => first.to_lowercase().chain(label.chars().skip(1)).collect(),
        _ => label.to_owned(),
    }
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
    Some(match &write.why {
        Some(why) => format!("{text} {why}"),
        None => text,
    })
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

pub struct Inputs<'a> {
    pub game: &'a crate::map_settings::GameSettings,
    pub countries: &'a [crate::header::Country],
    pub mods: &'a crate::map_mods::Mods,
}

pub struct Scoped {
    pub scope: MapScope,
    pub own: MapChoices,
    pub parent: ResolvedMapSettings,
    pub write: MapWrite,
    pub parent_label: &'static str,
    pub remembered: Vec<String>,
    pub on_plate: bool,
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
        Self { scope, own, parent, write, parent_label, remembered, on_plate: false }
    }

    fn set(&self, change: MapChange) -> Act {
        Act::app(AppEvent::MapChoice(self.scope.clone(), change))
    }

    fn unsaved(&self, choice: Choice) -> bool {
        self.write.status == WriteStatus::Failed && self.write.unsaved.contains(&choice)
    }

    fn label(&self, label: &str, choice: Choice) -> String {
        if self.unsaved(choice) { format!("{label} · {NOT_SAVED}") } else { label.to_owned() }
    }

    pub fn counters(&self) -> CounterFilter {
        self.own.counters.as_ref().map_or_else(|| self.parent.counters.clone(), crate::map_settings::filter)
    }
}

fn reset_button(ui: &mut Ui, kit: &Kit, scoped: &Scoped, label: &str) -> bool {
    let c = &kit.c;
    let text = format!("Reset {} to {}", sentence(label), scoped.parent_label);
    let response = crate::icons::button(ui, kit, Icon::Refresh, c.popover_action_size, c.popover_small_icon_size, &text, true);
    kit_ui::on_hover_tooltip(response, kit, &text, true).clicked()
}

pub fn switch_row(ui: &mut Ui, kit: &Kit, scoped: &Scoped, switch: Switch, label: &str, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let own = scoped.own.switches.get(&switch).copied();
    let value = own.or_else(|| crate::map_settings::shown(&scoped.parent.graphics, switch));
    ui.horizontal(|ui| {
        ui.label(kit.text(scoped.label(label, Choice::Switch(switch)), TypeRole::Body, c.overlay_ink));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            match value {
                Some(mut on) => {
                    if kit_ui::switch(ui, kit, &mut on, label).changed() {
                        acts.push(scoped.set(MapChange::Switch(switch, Some(on))));
                    }
                }
                None => {
                    let mut on = false;
                    ui.add_enabled_ui(false, |ui| kit_ui::switch(ui, kit, &mut on, label));
                }
            }
            if own.is_some() && reset_button(ui, kit, scoped, label) {
                acts.push(scoped.set(MapChange::Switch(switch, None)));
            }
        });
    });
}

fn tabs_row<T: PartialEq + Clone>(ui: &mut Ui, kit: &Kit, label: &str, current: &T, options: &[(T, String)], mut set: impl FnMut(T)) {
    let c = &kit.c;
    ui.horizontal_wrapped(|ui| {
        ui.label(kit.text(label, TypeRole::Body, c.overlay_ink));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            kit_ui::tabs(ui, kit, |ui| {
                for (value, name) in options.iter().rev() {
                    if kit_ui::tab(ui, kit, current == value, name).clicked() && current != value {
                        set(value.clone());
                    }
                }
            });
        });
    });
}

pub fn samples_row(ui: &mut Ui, kit: &Kit, scoped: &Scoped, supported: Option<&[u32]>, acts: &mut Vec<Act>) {
    let parent = format!("Default ({})", samples_label(scoped.parent.graphics.samples));
    let mut options = vec![(None, parent)];
    options.extend(app_state::map_settings::SAMPLE_COUNTS.iter().filter(|count| supported.is_none_or(|supported| supported.contains(&u32::from(**count)))).map(|count| (Some(*count), samples_label(u32::from(*count)))));
    let label = scoped.label(ANTI_ALIASING, Choice::Samples);
    tabs_row(ui, kit, &label, &scoped.own.samples, &options, |samples| acts.push(scoped.set(MapChange::Samples(samples))));
}

pub fn texture_row(ui: &mut Ui, kit: &Kit, scoped: &Scoped, acts: &mut Vec<Act>) {
    let shown = crate::map_settings::texture(scoped.parent.graphics.texture_quality);
    let parent = TEXTURES.iter().find(|(texture, _)| *texture == shown).map_or("", |(_, name)| name);
    let mut options = vec![(None, format!("Default ({parent})"))];
    options.extend(TEXTURES.iter().map(|(texture, name)| (Some(*texture), (*name).to_owned())));
    let label = scoped.label(TEXTURE_QUALITY, Choice::Texture);
    tabs_row(ui, kit, &label, &scoped.own.texture, &options, |texture| acts.push(scoped.set(MapChange::Texture(texture))));
}

#[derive(Clone, PartialEq)]
enum Shown {
    Inherit,
    All,
    Players,
    Chosen,
}

pub fn counters_row(ui: &mut Ui, kit: &Kit, app: &App, scoped: &Scoped, acts: &mut Vec<Act>) {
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
    let label = scoped.label(COUNTERS_SHOWN_FOR, Choice::Counters);
    tabs_row(ui, kit, &label, &current, &options, |next| {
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
    });
}

pub fn chosen_countries(ui: &mut Ui, kit: &Kit, scoped: &Scoped, countries: &[crate::header::Country], acts: &mut Vec<Act>) {
    let c = &kit.c;
    let CounterFilter::Countries { tags } = scoped.counters() else { return };
    let count = tags.len();
    ui.label(kit.text(format!("{count} {}: add or remove", if count == 1 { "country" } else { "countries" }), TypeRole::Label, c.quiet_ink));
    egui::ScrollArea::vertical().id_salt(("chosen countries", format!("{:?}", scoped.scope))).max_height(c.popover_initial_extent).show(ui, |ui| {
        for country in countries {
            let chosen = tags.contains(&country.tag);
            let name = country.display_name().map_or_else(|| country.tag.clone(), |name| format!("{name} ({})", country.tag));
            if kit_ui::row(ui, kit, chosen, &name).clicked() {
                let next: Vec<String> = if chosen { tags.iter().filter(|tag| **tag != country.tag).cloned().collect() } else { tags.iter().cloned().chain(std::iter::once(country.tag.clone())).collect() };
                acts.push(scoped.set(MapChange::Counters(Some(Counters::Countries(next)))));
            }
        }
    });
}

pub fn volume_row(ui: &mut Ui, kit: &Kit, scoped: &Scoped, sound: Sound, label: &str, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let own = scoped.own.volumes.get(&sound).copied();
    let value = own.map_or_else(|| crate::map_settings::volume(&scoped.parent.audio, sound), f32::from);
    let id = egui::Id::new(("map volume", format!("{:?}", scoped.scope), sound));
    let mut moving = ui.data(|data| data.get_temp::<f32>(id)).unwrap_or(value);
    ui.horizontal(|ui| {
        ui.label(kit.text(scoped.label(label, Choice::Volume(sound)), TypeRole::Body, c.overlay_ink));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(kit.text(format!("{}", moving.round()), TypeRole::Data, c.overlay_ink));
            let response = ui.scope(|ui| {
                ui.spacing_mut().slider_width = c.settings_slider_width;
                ui.add(egui::Slider::new(&mut moving, 0.0..=f32::from(app_state::map_settings::LOUDEST)).integer().show_value(false))
            }).inner;
            response.widget_info(|| egui::WidgetInfo::slider(true, f64::from(moving), label));
            if response.dragged() {
                ui.data_mut(|data| data.insert_temp(id, moving));
            } else {
                ui.data_mut(|data| data.remove::<f32>(id));
            }
            let settled = response.drag_stopped() || (response.changed() && !response.dragged());
            if settled && moving.round() != value.round() {
                acts.push(scoped.set(MapChange::Volume(sound, Some(moving.round().clamp(0.0, f32::from(app_state::map_settings::LOUDEST)) as u8))));
            }
            if own.is_some() && reset_button(ui, kit, scoped, label) {
                acts.push(scoped.set(MapChange::Volume(sound, None)));
            }
        });
    });
}

pub fn panel_failure(ui: &mut Ui, kit: &Kit, text: &str) -> bool {
    kit_ui::notice(ui, kit, kit_ui::Severity::Error, text, Some(crate::chrome::TRY_AGAIN))
}

pub fn plate_failure(ui: &mut Ui, kit: &Kit, text: &str) -> bool {
    let c = &kit.c;
    let frame = egui::Frame::new().fill(kit.faded(c.error_band, c.notice_opacity)).corner_radius(kit.radius(c.control_radius)).inner_margin(Kit::margin(c.notice_pad_x, c.notice_pad_y));
    frame
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                crate::icons::draw(ui, kit.tokens.type_scale.get(TypeRole::Body).size, Icon::Alert, kit.ink(c.negative_ink));
                ui.vertical(|ui| {
                    let heading = ui.add(egui::Label::new(kit.text(text, TypeRole::Body, c.overlay_ink)).wrap());
                    ui.ctx().accesskit_node_builder(heading.id, |node| {
                        node.set_role(egui::accesskit::Role::Alert);
                        node.set_label(text);
                    });
                    kit_ui::button(ui, kit, Kind::Secondary, Size::Small, crate::chrome::TRY_AGAIN).clicked()
                })
                .inner
            })
            .inner
        })
        .inner
}

pub fn failure(ui: &mut Ui, kit: &Kit, text: &str, on_plate: bool) -> bool {
    if on_plate { plate_failure(ui, kit, text) } else { panel_failure(ui, kit, text) }
}

pub fn failure_line(ui: &mut Ui, kit: &Kit, scoped: &Scoped, acts: &mut Vec<Act>) {
    if let Some(text) = failure_text(&scoped.write)
        && failure(ui, kit, &text, scoped.on_plate)
    {
        acts.push(Act::app(retry(&scoped.scope)));
    }
}

fn confirming_key(scope: &MapScope) -> egui::Id {
    egui::Id::new(("map settings reset", format!("{scope:?}")))
}

pub fn reset_scope(ui: &mut Ui, kit: &Kit, scoped: &Scoped, changed: &str, acts: &mut Vec<Act>) {
    let c = &kit.c;
    if !scoped.own.overrides() {
        return;
    }
    let key = confirming_key(&scoped.scope);
    let confirming = ui.data(|data| data.get_temp::<bool>(key)).unwrap_or(false);
    let (title, detail, action, opener) = match scoped.scope {
        MapScope::Global => (REVERT_TITLE.to_owned(), format!("{changed} you changed here follow your game settings again, and music returns to off. Campaign and map widget overrides and visual mods stay."), REVERT, REVERT_TO_GAME.to_owned()),
        _ => (format!("Use {} again?", scoped.parent_label), format!("{changed} you changed here follow {} again. Visual mods stay.", scoped.parent_label), RESET, format!("Use {}", scoped.parent_label)),
    };
    if !confirming {
        if kit_ui::button_with_icon(ui, kit, Kind::Secondary, Size::Small, Icon::Refresh, &opener).clicked() {
            ui.data_mut(|data| data.insert_temp(key, true));
        }
        return;
    }
    ui.label(kit.text(title, TypeRole::BodyStrong, c.overlay_ink));
    ui.add(egui::Label::new(kit.text(detail, TypeRole::Label, c.quiet_ink)).wrap());
    ui.horizontal(|ui| {
        if kit_ui::button(ui, kit, Kind::Primary, Size::Small, action).clicked() {
            acts.push(scoped.set(MapChange::Inherit));
            ui.data_mut(|data| data.remove::<bool>(key));
        }
        if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, CANCEL).clicked() || ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            ui.data_mut(|data| data.remove::<bool>(key));
        }
    });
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
    egui::Id::new(("map settings advanced", format!("{scope:?}")))
}

pub fn gear(ui: &mut Ui, kit: &Kit, app: &App, inputs: &Inputs<'_>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let id = egui::Id::new("map settings popover");
    let response = crate::icons::button(ui, kit, Icon::Settings, c.gear_size, c.gear_glyph_size, MAP_SETTINGS, true);
    let response = if kit_ui::popover_is_open(ui.ctx(), id) { response } else { kit_ui::on_hover_tooltip(response, kit, MAP_SETTINGS, true) };
    if response.clicked() {
        kit_ui::popover_toggle(ui.ctx(), id, Some(response.id));
    }
    if kit_ui::popover_is_open(ui.ctx(), id) {
        popover(ui.ctx(), kit, app, inputs, id, AnchorRect::of(response.rect), acts);
    }
}

fn popover(ctx: &egui::Context, kit: &Kit, app: &App, inputs: &Inputs<'_>, id: egui::Id, anchor: AnchorRect, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let height = (ctx.content_rect().height() - anchor.rect.bottom() - c.popover_edge - c.popover_edge).max(c.popover_min_size);
    let config = PopoverConfig::new(id, anchor, MAP_SETTINGS).align(PopoverAlign::End).width(c.popover_width).max_height(height).opener(kit_ui::popover_opener(ctx, id));
    let out = kit_ui::popover(ctx, kit, config, |ui, _scope, kit| {
        kit_ui::group(ui, kit, MAP_SETTINGS);
        ui.add_space(c.popover_gap);
        let Some(scope) = app.map_scope(MapSurface::Page) else {
            ui.add(egui::Label::new(kit.text(NO_CAMPAIGN, TypeRole::Label, c.quiet_ink)).wrap());
            return;
        };
        let scoped = Scoped { on_plate: true, ..Scoped::of(app, inputs, scope) };
        egui::ScrollArea::vertical().id_salt("map settings body").max_height(height).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = c.popover_gap;
            fog_row(ui, kit, app, &scoped, acts);
            body(ui, kit, app, inputs, &scoped, acts);
            crate::map_mods::section(ui, kit, app, inputs, &scoped, acts);
        });
    });
    if out.closed {
        kit_ui::popover_close(ctx, id, false);
    }
}

fn fog_row(ui: &mut Ui, kit: &Kit, app: &App, scoped: &Scoped, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let own = match (&scoped.scope, app.campaigns().shown()) {
        (MapScope::Campaign(_), Some((recording, _))) => app.notes().value().of(&recording.id).and_then(|notes| notes.map.fog),
        _ => None,
    };
    let mut on = app.map_toggles(MapSurface::Page).fog;
    ui.horizontal(|ui| {
        ui.label(kit.text(FOG_OF_WAR, TypeRole::BodyStrong, c.overlay_ink));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if kit_ui::switch(ui, kit, &mut on, FOG_OF_WAR).changed() {
                acts.push(scoped.set(MapChange::Fog(Some(on))));
            }
            if own.is_some() && reset_button(ui, kit, scoped, FOG_OF_WAR) {
                acts.push(scoped.set(MapChange::Fog(None)));
            }
        });
    });
}

pub fn body(ui: &mut Ui, kit: &Kit, app: &App, inputs: &Inputs<'_>, scoped: &Scoped, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let title = if matches!(scoped.scope, MapScope::Tile(_)) { WIDGET_GRAPHICS } else { CAMPAIGN_GRAPHICS };
    ui.horizontal(|ui| {
        ui.label(kit.text(title, TypeRole::BodyStrong, c.overlay_ink));
        let pill = if scoped.own.overrides() { SOME_CHANGED.to_owned() } else { format!("Using {}", scoped.parent_label) };
        ui.label(kit.text(pill, TypeRole::Label, c.quiet_ink));
    });
    failure_line(ui, kit, scoped, acts);
    samples_row(ui, kit, scoped, dashboard_core::map_settings::sample_counts().as_deref(), acts);
    texture_row(ui, kit, scoped, acts);
    for (switch, label) in QUALITY {
        switch_row(ui, kit, scoped, *switch, label, acts);
    }
    for (group, items) in GROUPS {
        kit_ui::group(ui, kit, group);
        for item in *items {
            switch_row(ui, kit, scoped, item.switch, item.label, acts);
        }
    }
    counters_row(ui, kit, app, scoped, acts);
    chosen_countries(ui, kit, scoped, inputs.countries, acts);
    let key = advanced_open_key(&scoped.scope);
    let open = ui.data(|data| data.get_temp::<bool>(key)).unwrap_or(false);
    if kit_ui::row(ui, kit, open, ADVANCED).clicked() {
        ui.data_mut(|data| data.insert_temp(key, !open));
    }
    if open {
        ui.add(egui::Label::new(kit.text(PARTS_NOTE, TypeRole::Label, c.quiet_ink)).wrap());
        for (title, rows) in parts() {
            kit_ui::group(ui, kit, title);
            for (switch, label) in rows {
                switch_row(ui, kit, scoped, *switch, label, acts);
            }
        }
    }
    kit_ui::group(ui, kit, SOUND);
    ui.add(egui::Label::new(kit.text(SOUND_NOTE, TypeRole::Label, c.quiet_ink)).wrap());
    for (sound, label) in SOUNDS {
        volume_row(ui, kit, scoped, *sound, label, acts);
    }
    reset_scope(ui, kit, scoped, &changed_groups(&scoped.own), acts);
}
