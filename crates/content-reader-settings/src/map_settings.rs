use dashboard_core::{
    map_settings::{Game, NO_GAME_FOLDER},
    protocol::{CampaignMapSettings, MapAudio, MapGraphics, MapGraphicsOverrides},
};
use std::io;

pub fn game_audio(keys: &crate::settings::SettingsKeys) -> MapAudio {
    let volume = |key: &str, fallback: f32| {
        keys.f32_at(&[key])
            .filter(|value| value.is_finite())
            .map_or(fallback, |value| value.clamp(0.0, 100.0))
    };
    let defaults = MapAudio::default();
    MapAudio {
        master: volume("master_volume", defaults.master),
        ambient: volume("ambient_volume", defaults.ambient),
        units: volume("sound_fx_volume", defaults.units),
        combat: volume("sound_fx_volume", defaults.combat),
        interface: volume("sound_fx_volume", defaults.interface),
        voice: volume("voice_volume", defaults.voice),
        music: defaults.music,
    }
}

pub fn game_dev_master(keys: &crate::settings::SettingsKeys) -> f32 {
    keys.f32_at(&["dev_master_volume"])
        .filter(|value| value.is_finite())
        .map_or(0.5, |value| value.clamp(0.0, 100.0) / 100.0)
}

pub fn read_game(user: &std::path::Path) -> io::Result<Game> {
    parse_game_keys(&crate::settings::read_keys(user)?)
}

pub fn read_installed(user: &std::path::Path, game: Option<&std::path::Path>, cache: &std::path::Path) -> io::Result<Game> {
    let game = game.ok_or_else(|| io::Error::other(NO_GAME_FOLDER))?;
    content_reader_layers::content::executable::with_installed_tables(game, cache, || read_game(user))
}
fn parse_game_keys(keys: &crate::settings::SettingsKeys) -> io::Result<Game> {
    if keys.is_absent() {
        return Ok(Game {
            graphics: MapGraphics {
                nato_counters: Some(dashboard_core::map_display::option_defaults::NATO_COUNTERS),
                ..MapGraphics::default()
            },
            audio: MapAudio::default(),
        });
    }
    if !keys.has(&["graphics"]) {
        return Err(dashboard_core::invalid("Missing graphics block in game settings"));
    }
    if !keys.has(&["maprenderingoptions"]) {
        return Err(dashboard_core::invalid(
            "Missing mapRenderingOptions in game settings",
        ));
    }
    let map = |key: &str, fallback: bool| {
        keys.bool_at(&["maprenderingoptions", key])
            .unwrap_or(fallback)
    };
    let mut result = MapGraphics::default();
    let (options, _) = crate::settings::MapOptions::read(keys);
    result.day_night = options.day_night;
    result.show_allied_plans = options.allied_plans;
    result.nato_counters = Some(options.nato_counters);
    result.full_resolution = map("draw_map_full_res", result.full_resolution);
    result.trees = map("draw_trees", result.trees);
    result.shadows = map("draw_shadows", result.shadows);
    result.rivers = map("draw_rivers", result.rivers);
    result.high_gfx_shaders = map("high_gfx_shaders", result.high_gfx_shaders);
    result.water_reflections = map("draw_water_reflections", result.water_reflections);
    result.sky = map("draw_sky", result.sky);
    result.buildings = map("draw_buildings", result.buildings);
    result.units = map("draw_units", result.units);
    result.city_sprawl = map("draw_citysprawl", result.city_sprawl);
    result.weather = map("draw_weather_effects", result.weather);
    if let Some(value) = keys.i32_at(&["graphics", "multi_sampling"]) {
        result.samples = u32::try_from(value)
            .map_err(|_| dashboard_core::invalid("Invalid game anti-aliasing"))?
            .max(1);
    }
    if let Some(value) = keys.i32_at(&["maprenderingoptions", "texture_quality"]) {
        result.texture_quality = value
            .try_into()
            .map_err(|_| dashboard_core::invalid("Invalid game texture quality"))?;
    }
    let audio = game_audio(keys);
    let game = Game {
        graphics: result,
        audio,
    };
    CampaignMapSettings {
        graphics: MapGraphicsOverrides {
            samples: Some(game.graphics.samples),
            texture_quality: Some(game.graphics.texture_quality),
            ..Default::default()
        },
        ..Default::default()
    }
    .validate()
    .map_err(dashboard_core::invalid)?;
    Ok(game)
}
