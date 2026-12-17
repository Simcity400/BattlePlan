use content_reader_gfx::gfx;
use content_reader_image::native::Decode;
use content_reader_layers::ResolvedLayers;
use std::{collections::BTreeMap, io, sync::Arc};
use viewer_combat as combat;
use viewer_counters::counters::CounterAssets;
use viewer_gpu::textures::GuiSource;
use viewer_native_gui::{
    lazy_icons::{DYNAMIC_BASE, LazyTextures},
    native_windows::WindowCache,
    sprites::Interface,
    text,
};
use viewer_runtime::errors::invalid;

pub struct MapIcons {
    pub combat: Arc<combat::Assets>,
    pub fonts: text::Fonts,
    pub counters: Arc<CounterAssets>,
    pub raids: Arc<viewer_raids::map::raids::RaidAssets>,
    pub intel: Arc<viewer_raids::map::intel_icons::IntelAssets>,
    pub occupation: Result<viewer_map_icons::occupation_icons::Content, String>,
    pub animated_text: Arc<viewer_map_text::animated_map_text::Assets>,
    pub lazy: Arc<LazyTextures>,
}

pub struct LoadedCoreIcons {
    pub combat: combat::Assets,
    pub images: Vec<GuiSource>,
    pub fonts: text::Fonts,
    pub counters: CounterAssets,
    pub animated_text: viewer_map_text::animated_map_text::Assets,
    pub registry: Arc<content_reader_gui::gui::native::resources::Registry>,
    pub lazy: Arc<LazyTextures>,
}

impl MapIcons {
    #[expect(clippy::too_many_arguments, reason = "The content stack plus the client's settings.")]
    pub fn load_core_with_products(
        products: Option<&map_content::loader::Loader>,
        layers: &ResolvedLayers,
        (defines, graphics): (
            &content_reader_defines::defines::Defines,
            &content_reader_defines::defines::Defines,
        ),
        regions: &BTreeMap<u32, content_reader_regions::regions::StrategicRegion>,
        language: &str,
        map_size: [u32; 2],
        gui_viewport: [u32; 2],
        decode: Decode,
        lazy: Arc<LazyTextures>,
    ) -> io::Result<LoadedCoreIcons> {
        std::thread::scope(|scope| {
            let mut images = Vec::new();
            let shared = Arc::new(layers.clone());
            let window_cache = Arc::new(WindowCache::new(Arc::clone(&shared)));
            let h_windows = {
                let cache = Arc::clone(&window_cache);
                content_reader_layers::parallel::spawn(scope, move || {
                    let _stage = viewer_runtime::load_record::stage("icons.windows");
                    cache.at(gui_viewport)
                })
            };
            let h_registry = content_reader_layers::parallel::spawn(scope, move || {
                let _stage = viewer_runtime::load_record::stage("icons.registry");
                content_reader_gui::gui::native::resources::Registry::load_object_layers_kept(layers)
            });
            let h_spriteset_cached = content_reader_layers::parallel::spawn(scope, move || {
                try_load_cached_spriteset(layers)
            });
            let combat_pre = std::sync::Mutex::new(Some(content_reader_layers::parallel::spawn(scope, move || {
                let _stage = viewer_runtime::load_record::stage("icons.combat_pre");
                combat::PreloadedCombat::load(products, layers, regions, graphics)
            })));
            let combat_pre = &combat_pre;
            let arrow_font = viewer_gpu::ribbon_content::arrow_text_font(layers);
            let windows = content_reader_layers::parallel::join(h_windows);
            let registry = content_reader_layers::parallel::join(h_registry);
            let cached = content_reader_layers::parallel::join(h_spriteset_cached);
            let loaded = (|| -> io::Result<LoadedCoreIcons> {
            let arrow_font = arrow_font?;
            let windows = windows?;
            let layouts = viewer_counter_kit::Layouts::read(&windows);
            let registry = registry?;
            let sprites = match cached {
                Some(sprites) => sprites,
                None => {
                    let _stage = viewer_runtime::load_record::stage("icons.spriteset_build");
                    let built = if registry.files.is_empty() {
                        gfx::SpriteSet::new(
                            &content_reader_gui::gui::native::sprites::read_object_layers(layers)?,
                        )
                    } else {
                        gfx::SpriteSet::new(&registry.files)
                    }
                    .following(layers);
                    save_cached_spriteset(layers, &built);
                    built
                }
            };
            let interface = Interface {
                sprites,
                registry: Arc::new(registry),
                decode,
            };
            let counter_font = layouts
                .land
                .as_ref()
                .ok()
                .and_then(|land| land.count.font.clone());
            let combat_windows = windows.clone();
            let (mut counters, ((fonts, font_warnings), combat_loaded)) = {
                let _stage = viewer_runtime::load_record::stage("icons.counters");
                let interface_ref = &interface;
                let shared_ref = &shared;
                let lazy_ref = &lazy;
                CounterAssets::load_alongside(
                    &shared,
                    (layouts, windows, window_cache),
                    graphics,
                    (&interface.sprites, &interface.registry),
                    (language, map_size, decode),
                    &mut images,
                    &lazy,
                    move |images, large_flags_rx| {
                        std::thread::scope(|s| -> io::Result<_> {
                            let h_fonts = content_reader_layers::parallel::spawn(s, move || -> io::Result<_> {
                                let _stage = viewer_runtime::load_record::stage("icons.fonts");
                                let mut warnings = Vec::new();
                                let fonts = text::Fonts::load(
                                    layers,
                                    interface_ref,
                                    language,
                                    &text::DeclaredFonts {
                                        counter: counter_font.as_deref(),
                                        arrow: arrow_font.as_deref(),
                                    },
                                    images,
                                    &mut warnings,
                                )?;
                                Ok((fonts, warnings))
                            });
                            let combat = {
                                let _stage = viewer_runtime::load_record::stage("icons.combat");
                                let mut combat_images = Vec::new();
                                let mut flags_cancelled = false;
                                let result = combat::Assets::load_with_products_and_preloaded_fn(
                                    products,
                                    shared_ref,
                                    graphics,
                                    interface_ref,
                                    || match large_flags_rx.recv() {
                                        Ok(flags) => Ok(flags),
                                        Err(_) => {
                                            flags_cancelled = true;
                                            Err(io::Error::new(
                                                io::ErrorKind::Interrupted,
                                                "counter flags loading failed",
                                            ))
                                        }
                                    },
                                    (language, map_size, &combat_windows),
                                    &mut combat_images,
                                    lazy_ref,
                                    || content_reader_layers::parallel::join(combat_pre.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take().expect("the preloaded combat assets are joined once")),
                                );
                                match result {
                                    Ok(combat) => Ok(Some((combat, combat_images))),
                                    Err(_) if flags_cancelled => Ok(None),
                                    Err(error) => Err(error),
                                }
                            };
                            let fonts_bundle = content_reader_layers::parallel::join(h_fonts);
                            Ok((fonts_bundle?, combat?))
                        })
                    },
                )?
            };
            counters.warnings.extend(font_warnings);
            let refused: Vec<String> = interface
                .sprites
                .refused
                .iter()
                .cloned()
                .chain(
                    interface
                        .registry
                        .fonts
                        .fonts()
                        .iter()
                        .flat_map(|font| &font.facts.refusals)
                        .map(|refusal| format!("font {refusal}")),
                )
                .collect();
            if !refused.is_empty() {
                counters.warnings.push(format!(
                    "Interface files: {} refusals of what the game does not define: {}.",
                    refused.len(),
                    refused.join("; ")
                ));
            }
            let (mut combat, combat_images) =
                combat_loaded.expect("combat flags arrived when CounterAssets::load_alongside succeeded");
            {
                let combat_offset = images.len();
                images.extend(combat_images);
                combat.gui.shift_texture_ids(combat_offset);
            }
            let animated_text = viewer_map_text::animated_map_text::Assets::load_from_registry(
                layers,
                (defines, graphics),
                map_size,
                decode,
                &interface.registry,
            );
            let mut extra_assets = animated_text.gui_assets();
            extra_assets.extend(viewer_map_icons::resource_icons::gui_assets());
            counters.gui.load(layers, &extra_assets, &mut images)?;
            if images.len() >= DYNAMIC_BASE {
                return Err(invalid("more static icon pages than texture ids"));
            }
            Ok(LoadedCoreIcons {
                combat,
                images,
                fonts,
                counters,
                animated_text,
                registry: Arc::clone(&interface.registry),
                lazy,
            })
            })();
            if let Some(unjoined) = combat_pre.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
                let _ = content_reader_layers::parallel::join(unjoined);
            }
            loaded
        })
    }

    pub fn defer_window_art(
        combat: &mut combat::Assets,
        counters: &mut CounterAssets,
        textures: &Arc<LazyTextures>,
        layers: &ResolvedLayers,
        localisation: &content_reader_localisation::localisation::Localisation,
        loc_assets: viewer_native_gui::native_gui::Assets,
        extra_counter_assets: viewer_native_gui::native_gui::Assets,
    ) -> Vec<String> {
        let (mut extra, mut warnings) = combat.localisation_assets_with(loc_assets);
        warnings.extend(combat.defer_window_art(layers, localisation, &extra, textures));
        extra.extend(extra_counter_assets);
        warnings.extend(counters.defer_window_art(layers, localisation, extra, textures));
        warnings
    }
}

fn spriteset_cache_key(layers: &ResolvedLayers) -> content_reader_layers::disk_cache::Digest {
    let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
    hasher.update_str("gui_spriteset/v1");
    hasher.update_fixed(&layers.context_digest());
    hasher.update_fixed(&layers.art_stack_key());
    hasher.finish()
}

fn encode_sprite_type(sprite: &gfx::SpriteType) -> Result<Vec<u8>, String> {
    let facts = content_reader_gui::gui::native::sprites::encode_facts(&sprite.facts)?;
    rmp_serde::to_vec(&(&sprite.texture, sprite.frames, sprite.source_file.as_ref(), facts))
        .map_err(|error| error.to_string())
}

fn decode_sprite_type(name: &str, bytes: &[u8]) -> Result<gfx::SpriteType, String> {
    let (texture, frames, source_file, facts_bytes): (Option<String>, u32, String, Vec<u8>) =
        rmp_serde::from_slice(bytes).map_err(|error| error.to_string())?;
    let facts = content_reader_gui::gui::native::sprites::decode_facts(&facts_bytes)?;
    Ok(gfx::SpriteType {
        name: name.to_owned(),
        texture,
        frames,
        source_file: Arc::from(source_file),
        facts,
    })
}

fn try_load_cached_spriteset(layers: &ResolvedLayers) -> Option<gfx::SpriteSet> {
    let key = spriteset_cache_key(layers);
    let cache_dir = layers.cache_dir()?;
    let path = content_reader_layers::disk_cache::entry_path(&cache_dir, "gui", "spriteset");
    let payload = content_reader_layers::disk_cache::read_verified(&path, 1, key)?;
    let bytes = Arc::new(payload);
    let (sprites, end) = gfx::SpriteSet::from_kept(&bytes, 0, decode_sprite_type).ok()?;
    if end != bytes.len() {
        return None;
    }
    Some(sprites)
}

fn save_cached_spriteset(layers: &ResolvedLayers, sprites: &gfx::SpriteSet) {
    let key = spriteset_cache_key(layers);
    let Some(cache_dir) = layers.cache_dir() else {
        return;
    };
    let path = content_reader_layers::disk_cache::entry_path(&cache_dir, "gui", "spriteset");
    let sprites = sprites.clone();
    let _ = std::thread::Builder::new()
        .name("spriteset cache encode".into())
        .spawn(move || {
            let mut payload = Vec::new();
            if sprites.keep(&mut payload, encode_sprite_type).is_ok() {
                let frame = content_reader_layers::disk_cache::encode_frame(1, key, &payload);
                content_reader_layers::disk_cache::write_async(path, frame);
            }
        });
}
