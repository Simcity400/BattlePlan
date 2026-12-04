use app_state::map::MapScopes;
use app_state::map_settings::{Counters, MapChoices, MapScope, Sound, Switch, Texture, VisualMod};
use dashboard_core::map_settings::Game;
use dashboard_core::protocol::{CampaignMapSettings, CounterFilter, MapAudio, MapAudioOverrides, MapGraphics, MapGraphicsOverrides, ResolvedMapSettings};

macro_rules! switch_fields {
    ($($variant:ident => $field:ident),* $(,)?) => {
        fn own(overrides: &mut MapGraphicsOverrides, switch: Switch) -> &mut Option<bool> {
            match switch {
                $(Switch::$variant => &mut overrides.$field,)*
                Switch::NatoCounters => &mut overrides.nato_counters,
            }
        }

        pub fn shown(graphics: &MapGraphics, switch: Switch) -> Option<bool> {
            match switch {
                $(Switch::$variant => Some(graphics.$field),)*
                Switch::NatoCounters => graphics.nato_counters,
            }
        }
    };
}

switch_fields!(
    FullResolution => full_resolution, HighGfxShaders => high_gfx_shaders, WaterReflections => water_reflections, Shadows => shadows, DayNight => day_night,
    Water => water, Borders => borders, LandBorders => land_borders, SeaBorders => sea_borders, DemilitarizedZones => demilitarized_zones, StraitCrossings => strait_crossings,
    Rivers => rivers, Trees => trees, Railways => railways, Rails => rails, RailwayBridges => railway_bridges, SupplyTrains => supply_trains,
    CitySprawl => city_sprawl, Buildings => buildings, MapTable => map_table, NuclearStrikes => nuclear_strikes, BombardmentExplosions => bombardment_explosions,
    MissileExplosions => missile_explosions, Weather => weather, Sky => sky,
    CountryNames => country_names, CityNames => city_names, MapText => map_text, TextFakeDivisions => text_fake_divisions, TextRailwayGuns => text_railway_guns,
    TextBombardments => text_bombardments, TextGenerals => text_generals, TextParadrops => text_paradrops, TextResistance => text_resistance, TextBuildings => text_buildings,
    Tooltips => tooltips,
    Units => units, UnitFigures => unit_figures, Aircraft => aircraft, Counters => counters, LandCounters => land_counters, RailwayGunCounters => railway_gun_counters,
    NavalCounters => naval_counters, PortCounters => port_counters, BaseIcons => base_icons, TheatrePins => theatre_pins, LandCombatMarkers => land_combat_markers,
    NavalMarkers => naval_markers, RaidIcons => raid_icons, MovementArrows => movement_arrows,
    BattlePlans => battle_plans, FrontLines => front_lines, OffensiveLines => offensive_lines, PlannedMovement => planned_movement, NavalInvasions => naval_invasions,
    Paradrops => paradrops, RaidPaths => raid_paths, PlanLabels => plan_labels, ShowAlliedPlans => show_allied_plans,
    AirPatrols => air_patrols, AirReconnaissance => air_reconnaissance, AirSupport => air_support, AirBombing => air_bombing, AirCombat => air_combat,
    AirKamikaze => air_kamikaze, AirSupply => air_supply, AirMissiles => air_missiles,
);

fn own_volume(overrides: &mut MapAudioOverrides, sound: Sound) -> &mut Option<f32> {
    match sound {
        Sound::Master => &mut overrides.master,
        Sound::Ambient => &mut overrides.ambient,
        Sound::Units => &mut overrides.units,
        Sound::Combat => &mut overrides.combat,
        Sound::Interface => &mut overrides.interface,
        Sound::Voice => &mut overrides.voice,
        Sound::Music => &mut overrides.music,
    }
}

pub fn volume(audio: &MapAudio, sound: Sound) -> f32 {
    match sound {
        Sound::Master => audio.master,
        Sound::Ambient => audio.ambient,
        Sound::Units => audio.units,
        Sound::Combat => audio.combat,
        Sound::Interface => audio.interface,
        Sound::Voice => audio.voice,
        Sound::Music => audio.music,
    }
}

pub fn texture_quality(texture: Texture) -> u8 {
    match texture {
        Texture::High => 0,
        Texture::Medium => 1,
        Texture::Low => 2,
    }
}

pub fn texture(quality: u8) -> Texture {
    match quality {
        0 => Texture::High,
        1 => Texture::Medium,
        _ => Texture::Low,
    }
}

pub fn filter(counters: &Counters) -> CounterFilter {
    match counters {
        Counters::All => CounterFilter::All,
        Counters::Players => CounterFilter::Players,
        Counters::Countries(tags) => CounterFilter::Countries { tags: tags.clone() },
    }
}

pub fn counters(filter: &CounterFilter) -> Counters {
    match filter {
        CounterFilter::All => Counters::All,
        CounterFilter::Players => Counters::Players,
        CounterFilter::Countries { tags } => Counters::Countries(tags.clone()),
    }
}

pub fn chosen_mods(mods: &[content_reader_layers::content::visual::Choice]) -> Vec<VisualMod> {
    mods.iter().map(|choice| VisualMod { id: choice.id.clone(), name: choice.name.clone() }).collect()
}

pub fn overrides(choices: &MapChoices) -> CampaignMapSettings {
    let mut graphics = MapGraphicsOverrides::default();
    for (switch, on) in &choices.switches {
        *own(&mut graphics, *switch) = Some(*on);
    }
    graphics.samples = choices.samples.map(u32::from);
    graphics.texture_quality = choices.texture.map(texture_quality);
    let mut audio = MapAudioOverrides::default();
    for (sound, level) in &choices.volumes {
        *own_volume(&mut audio, *sound) = Some(f32::from(*level));
    }
    CampaignMapSettings {
        graphics,
        audio,
        counters: choices.counters.as_ref().map(filter),
        visual_mods: choices.visual_mods.as_ref().map(|mods| {
            mods.iter().map(|chosen| content_reader_layers::content::visual::Choice { id: chosen.id.clone(), name: chosen.name.clone() }).collect()
        }),
    }
}

pub fn root(game: &Game) -> ResolvedMapSettings {
    ResolvedMapSettings { graphics: game.graphics, audio: game.audio, ..ResolvedMapSettings::default() }
}

fn settled(mut settings: ResolvedMapSettings) -> ResolvedMapSettings {
    let mut mods = settings.visual_mods.take().unwrap_or_default();
    mods.sort_by(|a, b| a.id.cmp(&b.id));
    mods.dedup_by(|a, b| a.id == b.id);
    settings.visual_mods = Some(mods);
    settings
}

pub fn resolve(game: &Game, scopes: MapScopes<'_>) -> ResolvedMapSettings {
    let global = root(game).child(&overrides(scopes.global));
    let campaign = scopes.campaign.map_or_else(|| global.clone(), |choices| global.child(&overrides(choices)));
    settled(scopes.tile.map_or(campaign.clone(), |choices| campaign.child(&overrides(choices))))
}

pub fn parent(game: &Game, scopes: MapScopes<'_>, scope: &MapScope) -> ResolvedMapSettings {
    let global = root(game);
    settled(match scope {
        MapScope::Global => global,
        MapScope::Campaign(_) => global.child(&overrides(scopes.global)),
        MapScope::Tile(_) => {
            let global = global.child(&overrides(scopes.global));
            scopes.campaign.map_or_else(|| global.clone(), |choices| global.child(&overrides(choices)))
        }
    })
}

pub fn own_choices<'a>(scopes: MapScopes<'a>, scope: &MapScope) -> Option<&'a MapChoices> {
    match scope {
        MapScope::Global => Some(scopes.global),
        MapScope::Campaign(_) => scopes.campaign,
        MapScope::Tile(_) => scopes.tile,
    }
}

pub fn flipped(change: &app_state::map::ViewerChange, shown: &ResolvedMapSettings) -> Option<app_state::map_settings::MapChange> {
    use app_state::map::{MapSetting, ViewerChange};
    let switch = match change {
        ViewerChange::Toggle(MapSetting::DayNight) => Switch::DayNight,
        ViewerChange::Toggle(MapSetting::AlliedPlans) => Switch::ShowAlliedPlans,
        _ => return None,
    };
    Some(app_state::map_settings::MapChange::Switch(switch, self::shown(&shown.graphics, switch).map(|on| !on)))
}

pub struct GameSettings {
    pub read: Option<std::path::PathBuf>,
    pub game: Game,
    pub why: Option<String>,
    pub map_scale: f32,
    pub map_scale_note: Option<String>,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self { read: None, game: Game::default(), why: None, map_scale: 1.0, map_scale_note: None }
    }
}

impl GameSettings {
    pub fn take(&mut self, user: std::path::PathBuf, result: Result<Game, String>, (map_scale, note): (f32, Option<String>)) {
        self.read = Some(user);
        self.map_scale = map_scale;
        self.map_scale_note = note;
        match result {
            Ok(game) => {
                self.game = game;
                self.why = None;
            }
            Err(why) => {
                self.game = Game::default();
                self.why = Some(why);
            }
        }
    }
}

#[cfg(test)]
mod tests;
