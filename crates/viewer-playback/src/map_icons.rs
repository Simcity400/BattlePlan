use content_reader_layers::ResolvedLayers;
use content_reader_gfx::gfx;
use content_reader_image::native::Decode;
use std::{collections::BTreeMap, io, sync::Arc};
use viewer_combat as combat;
use viewer_native_gui::native_windows::WindowCache;
use viewer_counters::counters::CounterAssets;
use viewer_gpu::textures::GuiSource;
use viewer_runtime::errors::invalid;
use viewer_native_gui::{lazy_icons::{DYNAMIC_BASE, LazyTextures}, sprites::Interface, text};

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

pub struct LoadedIcons {
    pub combat: combat::Assets,
    pub raids: viewer_raids::map::raids::RaidAssets,
    pub images: Vec<GuiSource>,
    pub fonts: text::Fonts,
    pub counters: CounterAssets,
    pub animated_text: viewer_map_text::animated_map_text::Assets,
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
    #[expect(clippy::too_many_arguments, reason = "The content stack plus the client's settings and prebuilt lazy flags.")]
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
        small_flags: impl FnOnce() -> io::Result<Option<Arc<viewer_native_gui::lazy_icons::LazyFlags>>> + Send,
    ) -> io::Result<LoadedCoreIcons> {
        std::thread::scope(|scope| {
            let mut images = Vec::new();
            let shared = Arc::new(layers.clone());
            let flags_shared = Arc::clone(&shared);
            let flags_lazy = Arc::clone(&lazy);
            let h_flags = content_reader_layers::parallel::spawn(scope, move || -> io::Result<_> {
                let prebuilt_small = small_flags()?;
                CounterAssets::load_flags(&flags_shared, graphics, &flags_lazy, prebuilt_small)
            });
            let h_combat_pre = content_reader_layers::parallel::spawn(scope, move || -> io::Result<_> {
                let _stage = viewer_runtime::load_record::stage("icons.combat_pre");
                let portraits = combat::load_direct_portraits(layers)?;
                let content = combat::CombatContent::read_with_products(
                    products, layers, graphics,
                )?;
                Ok((portraits, content))
            });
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
            let arrow_font = viewer_gpu::ribbon_content::arrow_text_font(layers)?;
            let windows = content_reader_layers::parallel::join(h_windows)?;
            let layouts = viewer_counter_kit::Layouts::read(&windows);
            let registry = content_reader_layers::parallel::join(h_registry)?;
            let sprites = match content_reader_layers::parallel::join(h_spriteset_cached) {
                Some(sprites) => sprites,
                None => {
                    let _stage = viewer_runtime::load_record::stage("icons.spriteset_build");
                    let built = if registry.files.is_empty() {
                        gfx::SpriteSet::new(
                            &content_reader_gui::gui::native::sprites::read_object_layers(layers)?,
                        )
                    } else {
                        gfx::SpriteSet::new(&registry.files)
                    };
                    save_cached_spriteset(layers, &built);
                    built
                }
            };
            let interface = Interface {
                sprites,
                registry: Arc::new(registry),
                decode,
            };
            let combat_windows = windows.clone();
            let combat_shared = Arc::clone(&shared);
            let combat_lazy = Arc::clone(&lazy);
            let interface_ref = &interface;
            let counter_font = layouts
                .land
                .as_ref()
                .ok()
                .and_then(|land| land.count.font.clone());
            let arrow_font_owned = arrow_font;
            let (fonts, font_warnings, mut counters, prepared_combat) =
                std::thread::scope(|inner| -> io::Result<_> {
                    let h_combat_prep =
                        content_reader_layers::parallel::spawn(inner, move || -> io::Result<_> {
                            let combat_pre = content_reader_layers::parallel::join(h_combat_pre)?;
                            let _stage = viewer_runtime::load_record::stage("icons.combat");
                            combat::Assets::prepare_preloaded(
                                &combat_shared,
                                regions,
                                graphics,
                                interface_ref,
                                (language, map_size, &combat_windows),
                                &combat_lazy,
                                combat_pre,
                            )
                        });
                    let sprites = &interface.sprites;
                    let (counters, (fonts, font_warnings)) = {
                        let _stage = viewer_runtime::load_record::stage("icons.counters");
                        CounterAssets::load_with_prebuilt_flags_alongside(
                            &shared,
                            (layouts, windows, window_cache),
                            graphics,
                            (sprites, &interface.registry),
                            (language, map_size, decode),
                            &mut images,
                            &lazy,
                            move || content_reader_layers::parallel::join(h_flags),
                            |images| {
                                let _stage = viewer_runtime::load_record::stage("icons.fonts");
                                let mut warnings = Vec::new();
                                let fonts = text::Fonts::load(
                                    layers,
                                    interface_ref,
                                    language,
                                    &text::DeclaredFonts {
                                        counter: counter_font.as_deref(),
                                        arrow: arrow_font_owned.as_deref(),
                                    },
                                    images,
                                    &mut warnings,
                                )?;
                                Ok((fonts, warnings))
                            },
                        )?
                    };
                    let prepared_combat = content_reader_layers::parallel::join(h_combat_prep)?;
                    Ok((fonts, font_warnings, counters, prepared_combat))
                })?;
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
            let combat = combat::Assets::finish_preloaded(
                prepared_combat,
                &shared,
                graphics,
                &counters.large_flags,
                &counters.windows,
                &mut images,
            )?;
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
        })
    }

    #[expect(clippy::too_many_arguments, reason = "The content stack plus the client's settings.")]
    pub fn load_with_products(
        products: Option<&map_content::loader::Loader>,
        layers: &ResolvedLayers,
        (defines, graphics): (
            &content_reader_defines::defines::Defines,
            &content_reader_defines::defines::Defines,
        ),
        map: &content_reader_map::map::MapData,
        regions: &BTreeMap<u32, content_reader_regions::regions::StrategicRegion>,
        language: &str,
        map_size: [u32; 2],
        gui_viewport: [u32; 2],
        decode: Decode,
    ) -> io::Result<LoadedIcons> {
        std::thread::scope(|scope| {
            let strict = content_reader_layers::content::is_strict();
            let raids = content_reader_layers::parallel::spawn(scope, move || {
                let _stage = viewer_runtime::load_record::stage("icons.raids");
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    content_reader_layers::content::observe_overlay_refusals_isolated(|| {
                        let load = || {
                            viewer_raids::map::raids::RaidAssets::load_content_with_products_and_regions(
                                products, layers, graphics, map, Some(regions),
                            )
                        };
                        if strict {
                            content_reader_layers::content::strict(load)
                        } else {
                            load()
                        }
                    })
                }))
            });
            let h_combat_pre = content_reader_layers::parallel::spawn(scope, move || -> io::Result<_> {
                let _stage = viewer_runtime::load_record::stage("icons.combat_pre");
                let portraits = combat::load_direct_portraits(layers)?;
                let content = combat::CombatContent::read_with_products(
                    products, layers, graphics,
                )?;
                Ok((portraits, content))
            });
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
            let arrow_font = viewer_gpu::ribbon_content::arrow_text_font(layers)?;
            let windows = content_reader_layers::parallel::join(h_windows)?;
            let layouts = viewer_counter_kit::Layouts::read(&windows);
            let mut font_warnings = Vec::new();
            let registry = content_reader_layers::parallel::join(h_registry)?;
            let sprites = match content_reader_layers::parallel::join(h_spriteset_cached) {
                Some(sprites) => sprites,
                None => {
                    let _stage = viewer_runtime::load_record::stage("icons.spriteset_build");
                    let built = if registry.files.is_empty() {
                        gfx::SpriteSet::new(
                            &content_reader_gui::gui::native::sprites::read_object_layers(layers)?,
                        )
                    } else {
                        gfx::SpriteSet::new(&registry.files)
                    };
                    save_cached_spriteset(layers, &built);
                    built
                }
            };
            let interface = Interface {
                sprites,
                registry: Arc::new(registry),
                decode,
            };
            let fonts = {
                let _stage = viewer_runtime::load_record::stage("icons.fonts");
                text::Fonts::load(
                    layers,
                    &interface,
                    language,
                    &text::DeclaredFonts {
                        counter: layouts
                            .land
                            .as_ref()
                            .ok()
                            .and_then(|land| land.count.font.as_deref()),
                        arrow: arrow_font.as_deref(),
                    },
                    &mut images,
                    &mut font_warnings,
                )?
            };
            let sprites = &interface.sprites;
            let lazy = LazyTextures::new();
            let mut counters = {
                let _stage = viewer_runtime::load_record::stage("icons.counters");
                CounterAssets::load(
                    &shared,
                    (layouts, windows, window_cache),
                    graphics,
                    (sprites, &interface.registry),
                    (language, map_size, decode),
                    &mut images,
                    &lazy,
                )?
            };
            counters.warnings.extend(font_warnings);
            let refused: Vec<String> = sprites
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
            let combat_pre = content_reader_layers::parallel::join(h_combat_pre)?;
            let combat = {
                let _stage = viewer_runtime::load_record::stage("icons.combat");
                combat::Assets::load_with_preloaded(
                    products,
                    &shared,
                    regions,
                    graphics,
                    &interface,
                    &counters.large_flags,
                    (language, map_size, &counters.windows),
                    &mut images,
                    &lazy,
                    Some(combat_pre),
                )?
            };
            let (raids, refusals) = content_reader_layers::parallel::join(raids)
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            content_reader_layers::content::credit_overlay_refusals(&refusals);
            let mut raids = raids?;
            raids.retain_glyphs(&interface.registry);
            raids.trigger_content.triggers = Arc::new(combat.tactics.trigger_names());
            raids.trigger_content.character_traits = combat.tactics.trait_databases();
            raids.transport_sub_units = combat.sub_units().cloned().map_err(str::to_owned);
            counters
                .gui
                .load(layers, &raids.gui_assets(), &mut images)?;
            let animated_text = viewer_map_text::animated_map_text::Assets::load_from_registry(
                layers,
                (defines, graphics),
                map_size,
                decode,
                &interface.registry,
            );
            counters
                .gui
                .load(layers, &animated_text.gui_assets(), &mut images)?;
            counters.gui.load(
                layers,
                &viewer_map_icons::resource_icons::gui_assets(),
                &mut images,
            )?;
            if images.len() >= DYNAMIC_BASE {
                return Err(invalid("more static icon pages than texture ids"));
            }
            Ok(LoadedIcons {
                combat,
                raids,
                images,
                fonts,
                counters,
                animated_text,
                lazy,
            })
        })
    }

    pub fn defer_window_art(
        combat: &mut combat::Assets,
        counters: &mut CounterAssets,
        textures: &Arc<LazyTextures>,
        layers: &ResolvedLayers,
        localisation: &content_reader_localisation::localisation::Localisation,
    ) -> Vec<String> {
        Self::defer_window_art_with_loc_assets(
            combat,
            counters,
            textures,
            layers,
            localisation,
            viewer_native_gui::native_gui::Assets::from_localisation(localisation),
            Default::default(),
        )
    }

    pub fn defer_window_art_with_loc_assets(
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
    let mut out = Vec::with_capacity(
        32 + sprite.texture.as_ref().map_or(0, String::len) + sprite.source_file.len() + facts.len(),
    );
    match &sprite.texture {
        Some(tex) => {
            out.push(1);
            out.extend_from_slice(&(tex.len() as u32).to_le_bytes());
            out.extend_from_slice(tex.as_bytes());
        }
        None => out.push(0),
    }
    out.extend_from_slice(&sprite.frames.to_le_bytes());
    out.extend_from_slice(&(sprite.source_file.len() as u32).to_le_bytes());
    out.extend_from_slice(sprite.source_file.as_bytes());
    out.extend_from_slice(&(facts.len() as u32).to_le_bytes());
    out.extend_from_slice(&facts);
    Ok(out)
}

fn decode_sprite_type(name: &str, mut bytes: &[u8]) -> Result<gfx::SpriteType, String> {
    let read_u32 = |cur: &mut &[u8]| -> Result<u32, String> {
        let slice: [u8; 4] = cur
            .get(..4)
            .ok_or_else(|| "truncated sprite record".to_owned())?
            .try_into()
            .map_err(|_| "truncated sprite record".to_owned())?;
        *cur = &cur[4..];
        Ok(u32::from_le_bytes(slice))
    };
    let read_str = |cur: &mut &[u8]| -> Result<String, String> {
        let len = read_u32(cur)? as usize;
        let slice = cur
            .get(..len)
            .ok_or_else(|| "truncated sprite string".to_owned())?;
        *cur = &cur[len..];
        std::str::from_utf8(slice)
            .map(str::to_owned)
            .map_err(|_| "invalid UTF-8 in cached sprite".to_owned())
    };
    let has_tex = *bytes
        .first()
        .ok_or_else(|| "truncated sprite texture flag".to_owned())?;
    bytes = &bytes[1..];
    let texture = if has_tex != 0 {
        Some(read_str(&mut bytes)?)
    } else {
        None
    };
    let frames = read_u32(&mut bytes)?;
    let source_file: Arc<str> = Arc::from(read_str(&mut bytes)?);
    let facts_len = read_u32(&mut bytes)? as usize;
    let facts_slice = bytes
        .get(..facts_len)
        .ok_or_else(|| "truncated sprite facts".to_owned())?;
    let facts = content_reader_gui::gui::native::sprites::decode_facts(facts_slice)?;
    Ok(gfx::SpriteType {
        name: name.to_owned(),
        texture,
        frames,
        source_file,
        facts,
    })
}

fn try_load_cached_spriteset(layers: &ResolvedLayers) -> Option<gfx::SpriteSet> {
    let key = spriteset_cache_key(layers);
    if let Some(cached) = layers.peek_retained_product::<gfx::SpriteSet>("gui-spriteset-v1", 1, &key.0) {
        return Some((*cached).clone());
    }
    let cache_dir = layers.cache_dir()?;
    let path = content_reader_layers::disk_cache::entry_path(
        &cache_dir,
        "gui-spriteset-v1",
        key,
        "spriteset",
    );
    let payload = content_reader_layers::disk_cache::read_verified(&path, 1, key)?;
    let bytes = Arc::new(payload);
    let (sprites, end) = gfx::SpriteSet::from_kept(&bytes, 0, decode_sprite_type).ok()?;
    if end != bytes.len() {
        return None;
    }
    let _ = layers.retained_product("gui-spriteset-v1", 1, &key.0, |_| {
        Ok::<_, io::Error>(sprites.clone())
    });
    Some(sprites)
}

fn save_cached_spriteset(layers: &ResolvedLayers, sprites: &gfx::SpriteSet) {
    let key = spriteset_cache_key(layers);
    let _ = layers.retained_product("gui-spriteset-v1", 1, &key.0, |_| {
        Ok::<_, io::Error>(sprites.clone())
    });
    let Some(cache_dir) = layers.cache_dir() else {
        return;
    };
    let path = content_reader_layers::disk_cache::entry_path(
        &cache_dir,
        "gui-spriteset-v1",
        key,
        "spriteset",
    );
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
