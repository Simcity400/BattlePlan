use super::*;
use content_reader_gui::{gui::native, pdxshader};
use content_reader_image::Rgba8Image;
use shader_pipeline::{
    Buffer, Compiled, ScalarKind, Shader, TextureKind, VertexInput, library::Effect,
};
use std::fs;
use viewer_gpu::test_support::gpu;
use viewer_native_gui::{
    native_effects::Blend,
    native_shader::draw,
    sprites::{Exact, IconTextures, Quad, SpritePass},
    test_support::gui as gui_fixture,
};

#[test]
fn game_window_cancellation_survives_early_delivery_and_retires_after_use() {
    let service = Arc::new(Service::default());
    service.cancel_request("early");
    let early = service.register_cancel("early".into());
    assert!(early.token().load(Ordering::SeqCst));
    drop(early);

    let current = service.register_cancel("current".into());
    assert!(!current.token().load(Ordering::SeqCst));
    service.cancel_request("current");
    assert!(current.token().load(Ordering::SeqCst));
    drop(current);
    service.cancel_request("current");
    service.forget_cancel("current");
    assert!(service.cache.lock().unwrap().early_cancels.is_empty());
    assert!(service.cache.lock().unwrap().cancels.is_empty());
}

const SYNTHETIC_BUTTON_SHADER: &str = r#"
VertexStruct In {
    float3 at : POSITION;
    float2 uv : TEXCOORD0;
};
VertexStruct Out {
    float4 at : SV_POSITION;
    float2 uv : TEXCOORD0;
};
ConstantBuffer(0, 0) {
    float4x4 world;
    float4 tint;
    float4 offset;
};
VertexShader = { MainCode V [[ Out main(In v) {
    Out o; o.at = mul(world, float4(v.at, 1)); o.uv = v.uv + offset.xy; return o;
} ]] }
PixelShader = {
    Samplers = {
        Base = {
            Index = 0
            MagFilter = Point
            MinFilter = Point
            MipFilter = Point
            AddressU = Clamp
            AddressV = Clamp
        }
    }
    MainCode P [[ float4 main(Out v) : SV_TARGET {
        return Base_Texture.Sample(Base_Sampler, v.uv) * tint;
    } ]]
}
BlendState Alpha {
    BlendEnable = yes
    SourceBlend = src_alpha
    DestBlend = inv_src_alpha
}
Effect Up { VertexShader = V PixelShader = P BlendState = Alpha }
Effect Down { VertexShader = V PixelShader = P BlendState = Alpha }
Effect Over { VertexShader = V PixelShader = P BlendState = Alpha }
Effect Disable { VertexShader = V PixelShader = P BlendState = Alpha }
"#;

const SYNTHETIC_OPAQUE_SHADER: &str = r#"
VertexStruct In {
    float3 at : POSITION;
    float2 uv : TEXCOORD0;
};
VertexStruct Out {
    float4 at : SV_POSITION;
    float2 uv : TEXCOORD0;
};
ConstantBuffer(0, 0) {
    float4x4 world;
    float4 tint;
    float4 offset;
};
VertexShader = { MainCode V [[ Out main(In v) {
    Out o; o.at = mul(world, float4(v.at, 1)); o.uv = v.uv + offset.xy; return o;
} ]] }
PixelShader = {
    Samplers = {
        Base = {
            Index = 0
            MagFilter = Point
            MinFilter = Point
            MipFilter = Point
            AddressU = Clamp
            AddressV = Clamp
        }
    }
    MainCode P [[ float4 main(Out v) : SV_TARGET {
        return Base_Texture.Sample(Base_Sampler, v.uv) * tint;
    } ]]
}
Effect Up { VertexShader = V PixelShader = P }
"#;

fn make_tga_rgba8(width: u16, height: u16, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(18 + usize::from(width) * usize::from(height) * 4);
    out.extend_from_slice(&[
        0,
        0,
        2,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        (width & 0xff) as u8,
        (width >> 8) as u8,
        (height & 0xff) as u8,
        (height >> 8) as u8,
        32,
        0x28,
    ]);
    for px in rgba.chunks_exact(4) {
        out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    out
}

const SYNTHETIC_MAP_SIZE: [u32; 2] = [64, 32];

fn rgb_bitmap(width: u32, height: u32) -> Vec<u8> {
    let stride = (width * 3).div_ceil(4) * 4;
    let mut bitmap = vec![0; 54 + (stride * height) as usize];
    bitmap[..2].copy_from_slice(b"BM");
    for (at, value) in [(10, 54_u32), (14, 40), (18, width), (22, height)] {
        bitmap[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    bitmap[26..28].copy_from_slice(&1_u16.to_le_bytes());
    bitmap[28..30].copy_from_slice(&24_u16.to_le_bytes());
    bitmap
}

fn cache_key(
    source_id: &str,
    revision: &str,
    game_dir: &str,
    user_dir: &str,
    visual_revision: &str,
    language: &str,
    window: &str,
) -> WindowCacheKey {
    WindowCacheKey {
        source_id: source_id.into(),
        revision: revision.into(),
        game_dir: PathBuf::from(game_dir),
        user_dir: PathBuf::from(user_dir),
        visual_revision: visual_revision.into(),
        language: language.into(),
        force_pow2_textures: false,
        art_stack: [0; 32],
        window: window.into(),
    }
}

#[test]
fn cache_keys_vary_each_field_independently_and_evict_cleanly() {
    let mut cache: WindowCache<u32> = WindowCache::new(10);
    let base = cache_key("src-a", "rev-1", "game-1", "user-1", "vmod-1", "english", "ship");
    let diff_source = cache_key("src-b", "rev-1", "game-1", "user-1", "vmod-1", "english", "ship");
    let diff_rev = cache_key("src-a", "rev-2", "game-1", "user-1", "vmod-1", "english", "ship");
    let diff_game = cache_key("src-a", "rev-1", "game-2", "user-1", "vmod-1", "english", "ship");
    let diff_user = cache_key("src-a", "rev-1", "game-1", "user-2", "vmod-1", "english", "ship");
    let diff_visual = cache_key("src-a", "rev-1", "game-1", "user-1", "vmod-2", "english", "ship");
    let diff_lang = cache_key("src-a", "rev-1", "game-1", "user-1", "vmod-1", "german", "ship");
    let diff_window = cache_key("src-a", "rev-1", "game-1", "user-1", "vmod-1", "english", "tank");
    let mut diff_pow2 = base.clone();
    diff_pow2.force_pow2_textures = true;
    let mut diff_art = base.clone();
    diff_art.art_stack = [1; 32];

    for (idx, key) in [
        &base,
        &diff_source,
        &diff_rev,
        &diff_game,
        &diff_user,
        &diff_visual,
        &diff_lang,
        &diff_window,
        &diff_pow2,
        &diff_art,
    ]
    .into_iter()
    .enumerate()
    {
        cache.insert(key.clone(), idx as u32 + 1, 1);
    }
    assert_eq!(cache.len(), 10);
    assert_ne!(base.interface_key(), diff_art.interface_key());
    assert_eq!(cache.get_mut(&base).copied(), Some(1));
    assert_eq!(cache.get_mut(&diff_source).copied(), Some(2));
    assert_eq!(cache.get_mut(&diff_rev).copied(), Some(3));
    assert_eq!(cache.get_mut(&diff_game).copied(), Some(4));
    assert_eq!(cache.get_mut(&diff_user).copied(), Some(5));
    assert_eq!(cache.get_mut(&diff_visual).copied(), Some(6));
    assert_eq!(cache.get_mut(&diff_lang).copied(), Some(7));
    assert_eq!(cache.get_mut(&diff_window).copied(), Some(8));
    assert_eq!(cache.get_mut(&diff_pow2).copied(), Some(9));
    assert_eq!(cache.get_mut(&diff_art).copied(), Some(10));

    let evicted = cache.evict_source("src-a");
    assert_eq!(evicted.len(), 9);
    assert_eq!(cache.len(), 1);
    assert_eq!(cache.get_mut(&diff_source).copied(), Some(2));
    assert!(cache.get_mut(&base).is_none());

    let cleared = cache.clear();
    assert_eq!(cleared.len(), 1);
    assert!(cache.is_empty());

    let mut bounded: WindowCache<u32> = WindowCache::new(1);
    let mut interfaces = HashMap::from([
        (base.interface_key(), "base"),
        (diff_lang.interface_key(), "german"),
        (diff_art.interface_key(), "other art"),
    ]);
    bounded.insert(base.clone(), 1, 1);
    bounded.insert(diff_window.clone(), 2, 1);
    let mut dropped = bounded.drop_unused_interfaces(&mut interfaces, &diff_lang.interface_key());
    dropped.sort_unstable();
    assert_eq!(dropped, ["other art"], "an interface no cached window uses leaves with the windows");
    assert_eq!(interfaces.len(), 2, "the shared interface of a cached window and the one being loaded stay");
}

#[test]
fn regions_map_nested_backgrounds_disabled_fallback_close_and_skip_passthrough() {
    content_reader_script::test_game::enter();
    let gui = native::read_at(
        br#"guiTypes = {
            containerWindowType = {
                name = "synthetic_panel"
                position = { x = 10 y = 20 }
                size = { width = 120 height = 80 }
                background = {
                    name = "bg"
                    spriteType = "GFX_even"
                    pdx_tooltip = "BG_TIP"
                }
                buttonType = {
                    name = "close_button"
                    position = { x = 90 y = 4 }
                    spriteType = "GFX_even"
                    pdx_tooltip = "CLOSE_TIP"
                }
                buttonType = {
                    name = "action_button"
                    position = { x = 10 y = 30 }
                    spriteType = "GFX_even"
                    pdx_tooltip = "ACTION_TITLE"
                    pdx_tooltip_delayed = "ACTION_BODY"
                    pdx_disabled_tooltip = "ACTION_DISABLED"
                }
                iconType = {
                    name = "ghost_icon"
                    position = { x = 40 y = 30 }
                    spriteType = "GFX_even"
                    alwaystransparent = yes
                    pdx_tooltip = "GHOST_TIP"
                }
                buttonType = {
                    name = "ghost_close"
                    position = { x = 60 y = 30 }
                    spriteType = "GFX_even"
                    alwaystransparent = yes
                    pdx_tooltip = "CLOSE_TIP"
                }
                buttonType = {
                    name = "plain_tab"
                    position = { x = 10 y = 60 }
                    spriteType = "GFX_even"
                }
            }
        }"#,
        [400, 300],
    );
    let root = gui.template("synthetic_panel").unwrap();
    let resources = gui_fixture::fixture();
    let localisation: Localisation = [
        ("BG_TIP", "Panel background"),
        ("CLOSE_TIP", "§YClose§! window"),
        ("ACTION_TITLE", "Normal title"),
        ("ACTION_BODY", "Delayed §Gdetail§!"),
        ("ACTION_DISABLED", "§RDisabled§! in replay"),
        ("GHOST_TIP", "Should be skipped"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let mut instance = Instance::construct(root, [400, 300], &resources).unwrap();
    instance.gui_show(root, root).unwrap();
    let action = root.find(native::Kind::Button, "action_button").unwrap();
    instance.control(root, action).unwrap().enabled = Some(false);
    instance.tick(root, &resources, SETTLE_TICK).unwrap();
    instance.tick(root, &resources, STEADY_TICK).unwrap();
    let layout = instance
        .layout_with_regions(root, &resources, None, true)
        .unwrap()
        .unwrap();

    let regions = regions_from_layout(
        &[root],
        &layout.regions,
        [0.0, 0.0],
        &resources,
        &localisation,
        &RegionActions { close_paths: &["close_button", "ghost_close"], tooltips: &BTreeMap::new(), views: &BTreeMap::new(), labels: &BTreeMap::new() },
    );
    let tab = root.find(native::Kind::Button, "plain_tab").unwrap().path.clone();
    assert!(regions.iter().all(|region| region.path != tab), "a control with no tooltip and no action has no region");
    let views = BTreeMap::from([(tab.clone(), "history".to_owned())]);
    let with_view = regions_from_layout(
        &[root],
        &layout.regions,
        [0.0, 0.0],
        &resources,
        &localisation,
        &RegionActions { close_paths: &["close_button", "ghost_close"], tooltips: &BTreeMap::new(), views: &views, labels: &BTreeMap::new() },
    );
    let tab_region = with_view.iter().find(|region| region.path == tab).expect("a tab's action keeps its region without a tooltip");
    assert_eq!((tab_region.view.as_deref(), tab_region.tooltip.is_none()), (Some("history"), true));
    let close = regions.iter().find(|region| region.close).unwrap();
    assert_eq!(close.rect, [90.0, 4.0, 20.0, 10.0]);
    assert_eq!(
        close.tooltip.as_ref().map(|tip| strip_markup(&tip.title)).as_deref(),
        Some("Close window")
    );
    assert!(close.tooltip.as_ref().is_some_and(|tip| tip.title.contains("\u{11}YClose\u{11}!")), "a tooltip keeps the game's colour codes, as the game's text layout draws them");

    let disabled = regions
        .iter()
        .find(|region| region.path.ends_with("action_button"))
        .unwrap();
    assert!(disabled.disabled);
    assert!(!disabled.close);
    assert_eq!(disabled.rect, [10.0, 30.0, 20.0, 10.0]);
    let tip = disabled.tooltip.as_ref().unwrap();
    assert_eq!(strip_markup(&tip.title), "Disabled in replay");
    assert_eq!(tip.body.as_deref().map(strip_markup).as_deref(), Some("Delayed detail"));
    assert!(tip.title.contains("\u{11}RDisabled\u{11}!") && tip.body.as_deref().is_some_and(|body| body.contains("\u{11}Gdetail\u{11}!")));

    assert!(
        !regions.iter().any(|region| region.path.ends_with("ghost_icon")),
        "alwaystransparent regions must not steal hits"
    );
    assert!(
        !regions.iter().any(|region| region.path.ends_with("ghost_close")),
        "alwaystransparent close buttons must not become clickable"
    );
    let ghost_tips: BTreeMap<String, GameWindowTooltip> = layout
        .regions
        .iter()
        .filter(|region| region.path.ends_with("ghost_icon") || region.path.ends_with("ghost_close"))
        .map(|region| {
            (
                region.path.clone(),
                GameWindowTooltip {
                    title: "n/a".to_owned(),
                    body: None,
                    detail: None,
                    missing: Vec::new(),
                },
            )
        })
        .collect();
    assert_eq!(ghost_tips.len(), 2);
    let explained = regions_from_layout(
        &[root],
        &layout.regions,
        [0.0, 0.0],
        &resources,
        &localisation,
        &RegionActions { close_paths: &["close_button", "ghost_close"], tooltips: &ghost_tips, views: &BTreeMap::new(), labels: &BTreeMap::new() },
    );
    for name in ["ghost_icon", "ghost_close"] {
        let ghost = explained
            .iter()
            .find(|region| region.path.ends_with(name))
            .unwrap();
        assert!(ghost.passthrough, "{name} keeps its tooltip but lets clicks through");
        assert!(!ghost.close);
    }
    assert!(explained.iter().filter(|region| !region.passthrough).all(|region| !region.path.contains("ghost")));

    let alpha_gui = native::read_at(
        br#"guiTypes = {
            containerWindowType = {
                name = "alpha_panel"
                position = { x = 0 y = 0 }
                size = { width = 20 height = 10 }
                buttonType = {
                    name = "close_button"
                    position = { x = 0 y = 0 }
                    spriteType = "GFX_alpha_hole"
                    pdx_tooltip = "CLOSE_TIP"
                }
            }
        }"#,
        [400, 300],
    );
    let alpha_root = alpha_gui.template("alpha_panel").unwrap();
    let mut alpha_resources = gui_fixture::fixture();
    alpha_resources.physical = Some([400, 300]);
    alpha_resources.add_sprite("GFX_alpha_hole", [4, 2], 1);
    alpha_resources.sprites.get_mut("GFX_alpha_hole").unwrap().hit = Hit::Alpha;
    alpha_resources.alpha.insert(
        "GFX_alpha_hole",
        native_gui::AlphaMask {
            width: 4,
            transparent: Arc::from([1, 0, 0, 1, 0, 1, 1, 0]),
        },
    );
    let mut alpha_instance = Instance::construct(alpha_root, [400, 300], &alpha_resources).unwrap();
    alpha_instance.gui_show(alpha_root, alpha_root).unwrap();
    alpha_instance
        .tick(alpha_root, &alpha_resources, SETTLE_TICK)
        .unwrap();
    alpha_instance
        .tick(alpha_root, &alpha_resources, STEADY_TICK)
        .unwrap();
    let alpha_layout = alpha_instance
        .layout_with_regions(alpha_root, &alpha_resources, None, true)
        .unwrap()
        .unwrap();
    let alpha_regions = regions_from_layout(
        &[alpha_root],
        &alpha_layout.regions,
        [0.0, 0.0],
        &alpha_resources,
        &localisation,
        &RegionActions { close_paths: &["close_button"], tooltips: &BTreeMap::new(), views: &BTreeMap::new(), labels: &BTreeMap::new() },
    );
    let alpha_close = alpha_regions.iter().find(|region| region.close).unwrap();
    let mask = alpha_close.alpha_mask.as_ref().unwrap();
    assert_eq!([mask.width, mask.height], [4, 2]);
    assert_eq!(mask.bits_base64, encode_base64(&[0b1001_0110]));

    let icons = RegistryIcons {
        resources: &resources,
    };
    assert_eq!(icons.icon("even"), Some((1, 0)));
    assert_eq!(icons.icon("GFX_even"), Some((1, 0)));
    assert_eq!(icons.icon("even|2"), Some((1, 1)));
    assert!(element_by_path(root, &root.nested()[0].path).is_some());
}

#[test]
fn batch_bounds_covers_rotated_and_overhanging_quads() {
    let mut batch = Batch::default();
    batch.quads.push(Quad {
        texture: 0,
        rect: [10.0, 10.0, 20.0, 10.0],
        uv: [0.0, 0.0, 1.0, 1.0],
        color: [1.0; 4],
        rotation: Some(std::f32::consts::FRAC_PI_2),
        layer: 0,
        shade: 0.0,
        exact: None,
        anchor: None,
        present: None,
        zoom: None,
    });
    batch.quads.push(Quad {
        texture: 0,
        rect: [0.0, 0.0, 0.0, 0.0],
        uv: [0.0, 0.0, 1.0, 1.0],
        color: [1.0; 4],
        rotation: None,
        layer: 0,
        shade: 0.0,
        exact: Some(viewer_native_gui::sprites::Exact {
            native: None,
            corners: [[0.0, 0.0], [50.0, 0.0], [50.0, 30.0], [0.0, 30.0]],
            uv: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            scissor: Some([5, 5, 45, 25]),
            technique: 0,
            blend: viewer_native_gui::native_effects::Blend::Alpha,
            samplers: 0,
            lod_bias: [0.0; 3],
            second: None,
            masking: None,
            offsets: [0.0; 4],
            inputs: [0.0; 4],
            second_color: [0.0; 4],
        }),
        anchor: None,
        present: None,
        zoom: None,
    });
    let bounds = batch_bounds(&batch).unwrap();
    assert_eq!(bounds, [5, 5, 40, 20]);
}

#[test]
fn oversized_surface_is_refused_without_clamping() {
    let (_guard, device, queue) = gpu::device();
    let gpu = GpuContext::from_device(device, queue);
    let page = dds::Texture::from_rgba8(Rgba8Image {
        width: 1,
        height: 1,
        pixels: vec![255; 4],
    });
    let textures = IconTextures::new(gpu.device(), gpu.queue(), &[page]).unwrap();
    let lazy = LazyTextures::new();
    let mut pass =
        SpritePass::new(gpu.device(), gpu.queue(), &textures, &lazy, OUTPUT_FORMAT).unwrap();
    let err = render_batch_offscreen(&gpu, &mut pass, &Batch::default(), [3000, 1000], [0, 0], 2.0)
        .err()
        .unwrap();
    assert!(matches!(err, GameWindowError::Refused(_)));
    assert!(err.to_string().contains("4096"));
}

struct SyntheticModFixture {
    root_dir: PathBuf,
    layers: ResolvedLayers,
}

impl SyntheticModFixture {
    fn create(button_shader: &str) -> Self {
        content_reader_script::test_game::enter();
        let root_dir = std::env::temp_dir().join(format!(
            "battleplan-game-window-mod-test-{}",
            uuid::Uuid::new_v4()
        ));
        let base_dir = root_dir.join("base");
        let mod_dir = root_dir.join("mod");
        fs::create_dir_all(base_dir.join("gfx/FX")).unwrap();
        fs::create_dir_all(base_dir.join("gfx/ui")).unwrap();
        fs::create_dir_all(base_dir.join("map")).unwrap();
        fs::create_dir_all(mod_dir.join("gfx/ui")).unwrap();
        fs::create_dir_all(mod_dir.join("interface")).unwrap();
        fs::create_dir_all(mod_dir.join("localisation/english")).unwrap();
        fs::write(
            base_dir.join("map/default.map"),
            b"definitions=d.csv provinces=provinces.bmp terrain=t.bmp rivers=r.bmp heightmap=h.bmp tree_definition=tr.bmp",
        )
        .unwrap();
        fs::write(
            base_dir.join("map/provinces.bmp"),
            rgb_bitmap(SYNTHETIC_MAP_SIZE[0], SYNTHETIC_MAP_SIZE[1]),
        )
        .unwrap();
        fs::write(
            base_dir.join("gfx/ui/plate.tga"),
            make_tga_rgba8(24, 16, &[10, 200, 10, 255].repeat(24 * 16)),
        )
        .unwrap();

        fs::write(base_dir.join("gfx/FX/defines_hlsl_dx11.fxh"), b"").unwrap();
        for path in [
            "gfx/FX/buttonstate.shader",
            "gfx/FX/buttonstate.lua",
            "gfx/FX/text.shader",
            "gfx/FX/text.lua",
        ] {
            fs::write(base_dir.join(path), button_shader.as_bytes()).unwrap();
        }

        let tex_rgba = synthetic_plate_rgba();
        fs::write(
            mod_dir.join("gfx/ui/plate.tga"),
            make_tga_rgba8(24, 16, &tex_rgba),
        )
        .unwrap();

        fs::write(
            mod_dir.join("interface/mod_sprites.gfx"),
            br#"spriteTypes = {
                spriteType = {
                    name = "GFX_mod_plate"
                    texturefile = "gfx/ui/plate.tga"
                }
                spriteType = {
                    name = "GFX_mod_missing"
                    texturefile = "gfx/ui/does_not_exist.tga"
                }
            }"#,
        )
        .unwrap();
        fs::write(
            mod_dir.join("interface/mod_window.gui"),
            br#"guiTypes = {
                containerWindowType = {
                    name = "mod_only_panel"
                    position = { x = 10 y = 10 }
                    size = { width = 24 height = 16 }
                    buttonType = {
                        name = "close_button"
                        position = { x = 0 y = 0 }
                        spriteType = "GFX_mod_plate"
                        pdx_tooltip = "MOD_CLOSE"
                    }
                }
                containerWindowType = {
                    name = "mod_blank_panel"
                    position = { x = 0 y = 0 }
                    size = { width = 20 height = 20 }
                    iconType = {
                        name = "missing_art"
                        position = { x = 0 y = 0 }
                        spriteType = "GFX_mod_missing"
                    }
                }
            }"#,
        )
        .unwrap();
        fs::write(
            mod_dir.join("localisation/english/mod_l_english.yml"),
            "\u{feff}l_english:\n MOD_CLOSE:0 \"Close Mod Panel\"\n".as_bytes(),
        )
        .unwrap();

        let layers =
            ResolvedLayers::from_folders(&[(&base_dir, &[][..]), (&mod_dir, &[][..])]).unwrap();
        Self { root_dir, layers }
    }

    fn key(&self, window: &str) -> WindowCacheKey {
        let mut key = cache_key(
            "mod-src",
            "rev-1",
            &self.root_dir.to_string_lossy(),
            "",
            "",
            "english",
            window,
        );
        key.art_stack = self.layers.art_stack_key();
        key
    }
}

impl Drop for SyntheticModFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root_dir);
    }
}

#[test]
fn game_windows_share_localisation_for_the_same_language_and_stack() {
    use content_reader_layers::content::LayerRole;

    let fixture = SyntheticModFixture::create(SYNTHETIC_BUTTON_SHADER);
    let base = fixture.root_dir.join("base");
    let mods = fixture.root_dir.join("mod");
    let dlc = fixture.root_dir.join("dlc");
    fs::create_dir_all(mods.join("localisation/german")).unwrap();
    fs::create_dir_all(dlc.join("localisation/english")).unwrap();
    fs::write(
        mods.join("localisation/german/mod_l_german.yml"),
        "\u{feff}l_german:\n MOD_CLOSE:0 \"Schliessen\"\n",
    )
    .unwrap();
    fs::write(
        dlc.join("localisation/english/dlc_l_english.yml"),
        "\u{feff}l_english:\n DLC_LABEL:0 \"DLC label\"\n",
    )
    .unwrap();

    let layers = ResolvedLayers::from_folders(&[(&base, &[]), (&mods, &[])]).unwrap();
    let _generation = layers.enter_generation();
    let without_mod = ResolvedLayers::from_test_layers(layers.layers[..1].to_vec()).unwrap();
    let mut with_dlc = ResolvedLayers::from_folders(&[(&base, &[]), (&mods, &[]), (&dlc, &[])]).unwrap();
    with_dlc.layers[2].role = LayerRole::Dlc;
    let with_dlc = ResolvedLayers::from_test_layers(with_dlc.layers).unwrap();

    let dashboard = localisation::read_shared(&layers, "english", localisation::read).unwrap();
    let same = SharedInterface::load(&layers, DEFAULT_VIEWPORT, Some("l_english")).unwrap();
    assert!(Arc::ptr_eq(&dashboard, &same.localisation));

    for (stack, language) in [(&layers, "german"), (&without_mod, "english"), (&with_dlc, "english")] {
        let changed = SharedInterface::load(stack, DEFAULT_VIEWPORT, Some(language)).unwrap();
        assert!(!Arc::ptr_eq(&dashboard, &changed.localisation));
    }
}

#[test]
fn service_loads_mod_only_window_and_refuses_missing_blank_or_cancelled() {
    let fixture = SyntheticModFixture::create(SYNTHETIC_BUTTON_SHADER);
    let service = Service::default();
    let cancel = AtomicBool::new(false);

    let shared = SharedInterface::load(&fixture.layers, DEFAULT_VIEWPORT, Some("english")).unwrap();
    assert!(shared.guis.template(b"mod_only_panel").is_some());
    assert!(shared.guis.template(b"unit_counter_navy").is_none());

    let empty_tips = BTreeMap::new();
    let missing_err = service
        .render_composed_from_layers(
            fixture.key("custom_mod_missing_window"),
            &fixture.layers,
            RenderParams {
                window_name: "custom_mod_missing_window",
                scale: 1.0,
                read_hour: Some(0),
                art_from_current_install: true,
                close_paths: &[],
                tooltip_overrides: &empty_tips,
                extra_warnings: Vec::new(),
                admitted_gen: None,
                scroll: &BTreeMap::new(),
            },
            &cancel,
            |_| Ok(Prepared::uncached(Assets::default(), ())),
            |_, _, _, _, _, _, _| {},
            |_, _, _, _, _, _, _| Ok(()),
        )
        .err()
        .unwrap();
    assert!(matches!(missing_err, GameWindowError::Refused(_)));
    assert!(missing_err.to_string().contains("custom_mod_missing_window"));

    let blank_err = service
        .render_composed_from_layers(
            fixture.key("mod_blank_panel"),
            &fixture.layers,
            RenderParams {
                window_name: "mod_blank_panel",
                scale: 1.0,
                read_hour: Some(0),
                art_from_current_install: true,
                close_paths: &[],
                tooltip_overrides: &empty_tips,
                extra_warnings: Vec::new(),
                admitted_gen: None,
                scroll: &BTreeMap::new(),
            },
            &cancel,
            |_| Ok(Prepared::uncached(Assets::default(), ())),
            |_, _, _, _, _, _, _| {},
            |_, _, _, _, _, _, _| Ok(()),
        )
        .err()
        .unwrap();
    assert!(matches!(blank_err, GameWindowError::Refused(_)));

    let cancelled = AtomicBool::new(true);
    let cancel_err = service
        .render_composed_from_layers(
            fixture.key("mod_only_panel"),
            &fixture.layers,
            RenderParams {
                window_name: "mod_only_panel",
                scale: 1.0,
                read_hour: Some(0),
                art_from_current_install: true,
                close_paths: &[],
                tooltip_overrides: &empty_tips,
                extra_warnings: Vec::new(),
                admitted_gen: None,
                scroll: &BTreeMap::new(),
            },
            &cancelled,
            |_| Ok(Prepared::uncached(Assets::default(), ())),
            |_, _, _, _, _, _, _| {},
            |_, _, _, _, _, _, _| Ok(()),
        )
        .err()
        .unwrap();
    assert_eq!(cancel_err, GameWindowError::Cancelled);
}

fn compiled_wgsl_effect(layers: &ResolvedLayers, path: &[u8]) -> Arc<Effect> {
    let program = pdxshader::program::read(layers, path).unwrap();
    let header =
        "struct Constants { m: mat4x4<f32>, color: vec4<f32>, offsets: vec4<f32>, clocks: vec4<f32> }";
    let shader = |wgsl: String| Shader {
        wgsl,
        independent_draws: false,
        buffers: vec![],
        textures: vec![],
        samplers: vec![],
        sampling_pairs: vec![],
        inputs: vec![],
        clock: Default::default(),
    };
    let mut vertex = shader(format!(
        "{header}\n{}",
        r#"
@group(0) @binding(0) var<uniform> c: Constants;
struct Input { @location(0) position: vec3<f32>, @location(1) uv: vec2<f32> }
struct Output { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }
@vertex fn main(v: Input) -> Output { var o: Output; o.position = c.m * vec4<f32>(v.position, 1.0); o.uv = v.uv; return o; }
"#
    ));
    vertex.buffers = vec![Buffer {
        binding: 0,
        size: 112,
        reads: std::iter::once(0..64).collect(),
    }];
    vertex.inputs = [("POSITION", 3), ("TEXCOORD0", 2)]
        .into_iter()
        .enumerate()
        .map(|(i, (semantic, components))| VertexInput {
            kind: ScalarKind::Float,
            location: i as u32,
            semantic: semantic.into(),
            components,
        })
        .collect();
    let mut pixel = shader(format!(
        "{header}\n{}",
        r#"
@group(0) @binding(1) var<uniform> c: Constants;
@group(1) @binding(1) var image: texture_2d<f32>;
@group(2) @binding(1) var image_sampler: sampler;
@fragment fn main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> { return textureSample(image, image_sampler, uv) * c.color; }
"#
    ));
    pixel.buffers = vec![Buffer {
        binding: 1,
        size: 112,
        reads: std::iter::once(64..80).collect(),
    }];
    pixel.textures = vec![(1, TextureKind::D2)];
    pixel.samplers = vec![1];
    pixel.sampling_pairs = vec![(1, 1)];
    let compiled = Arc::new(Compiled { vertex, pixel });
    let count = program.techniques.len();
    Effect::from_compiled(Arc::new(program), vec![], vec![Ok(compiled); count])
}

fn synthetic_plate_rgba() -> Vec<u8> {
    let tex_w: usize = 24;
    let tex_h: usize = 16;
    let mut tex_rgba = vec![0u8; tex_w * tex_h * 4];
    for y in 2..14 {
        for x in 2..22 {
            let idx = (y * tex_w + x) * 4;
            if x == 2 && y == 2 {
                tex_rgba[idx..idx + 4].copy_from_slice(&[0, 0, 0, 0]);
            } else if x == 2 || x == 21 || y == 2 || y == 13 {
                tex_rgba[idx..idx + 4].copy_from_slice(&[200, 100, 50, 128]);
            } else {
                tex_rgba[idx..idx + 4].copy_from_slice(&[220, 110, 40, 255]);
            }
        }
    }
    tex_rgba
}

fn plate_batch(effect: Arc<Effect>, width: f32, height: f32) -> Batch {
    let mut constants = vec![0.0_f32; 28];
    for i in [0, 5, 10, 15] {
        constants[i] = 1.0;
    }
    constants[16..20].fill(1.0);
    let vertices: [f32; 20] = [
        0.0, -height, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, width, -height, 0.0, 1.0, 1.0,
        width, 0.0, 0.0, 1.0, 0.0,
    ];
    let native = draw::Quad {
        path: "mod_only_panel/close_button".into(),
        effect: draw::Effect {
            asset: effect,
            technique: "Up".into(),
        },
        declaration: shader_pipeline::vertices::Declaration::Sprite,
        vertices: bytemuck::cast_slice(&vertices).to_vec(),
        stride: 20,
        source_draws: 1,
        constants,
        known: 112,
        pixel_constants: true,
        textures: vec![(0, Some(0))],
        extra_constants: vec![],
        font_viewport: None,
        topology: wgpu::PrimitiveTopology::TriangleStrip,
        default_blend: false,
        bake: None,
    };
    let mut batch = Batch::default();
    batch.quads.push(Quad {
        texture: 0,
        rect: [0.0, 0.0, width, height],
        uv: [0.0, 0.0, 1.0, 1.0],
        color: [1.0; 4],
        rotation: None,
        layer: 0,
        shade: 0.0,
        anchor: None,
        present: None,
        zoom: None,
        exact: Some(Exact {
            native: Some(Arc::new(native)),
            corners: [[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]],
            uv: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            scissor: None,
            technique: 0,
            blend: Blend::Off,
            samplers: 0,
            lod_bias: [0.0; 3],
            second: None,
            masking: None,
            offsets: [0.0; 4],
            inputs: [0.0; 4],
            second_color: [0.0; 4],
        }),
    });
    batch
}

#[test]
fn service_renders_straight_alpha_translucent_edges_and_trims_transparent_border() {
    let fixture = SyntheticModFixture::create(SYNTHETIC_BUTTON_SHADER);
    let (_guard, device, queue) = gpu::device();
    let gpu = GpuContext::from_device(device, queue);
    let plate = dds::Texture::from_rgba8(Rgba8Image {
        width: 24,
        height: 16,
        pixels: synthetic_plate_rgba(),
    });
    let textures = IconTextures::new(gpu.device(), gpu.queue(), &[plate]).unwrap();
    let lazy = LazyTextures::new();
    let mut pass =
        SpritePass::new(gpu.device(), gpu.queue(), &textures, &lazy, OUTPUT_FORMAT).unwrap();
    let effect = compiled_wgsl_effect(&fixture.layers, b"gfx/FX/buttonstate.shader");
    let batch = plate_batch(effect, 24.0, 16.0);

    let output = render_batch_offscreen(&gpu, &mut pass, &batch, [24, 16], [10, 10], 1.0).unwrap();
    assert_eq!(output.logical_size, [20.0, 12.0]);
    assert_eq!(output.pixel_size, [20, 12]);
    assert_eq!(output.origin, [12.0, 12.0]);

    assert_eq!(&output.png[..8], b"\x89PNG\r\n\x1a\n");
    let decoder = png::Decoder::new(std::io::Cursor::new(&output.png));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0u8; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!([info.width, info.height], [20, 12]);
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 20 + x) * 4;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    };

    assert_eq!(
        px(10, 6),
        [220, 110, 40, 255],
        "opaque interior must stay exact opaque RGBA"
    );
    assert_eq!(
        px(0, 0),
        [0, 0, 0, 0],
        "transparent cutout must stay exact alpha 0"
    );

    let edge = px(10, 0);
    assert!(
        edge[3].abs_diff(128) <= 1,
        "translucent alpha lost: {edge:?}"
    );
    assert!(
        edge[0].abs_diff(200) <= 2 && edge[1].abs_diff(100) <= 2 && edge[2].abs_diff(50) <= 2,
        "translucent edge must be unpremultiplied straight RGBA: {edge:?}"
    );

    let output_15 =
        render_batch_offscreen(&gpu, &mut pass, &batch, [24, 16], [10, 10], 1.5).unwrap();
    assert_eq!(output_15.logical_size, [20.0, 12.0]);
    assert_eq!(output_15.pixel_size, [30, 18]);
    assert_eq!(output_15.origin, [12.0, 12.0]);
}

#[test]
fn trim_transparent_edges_crops_exact_device_pixels_at_fractional_dpr() {
    let width = 12usize;
    let height = 9usize;
    let mut rgba = vec![0u8; width * height * 4];
    for y in 1..8 {
        for x in 2..11 {
            let idx = (y * width + x) * 4;
            rgba[idx..idx + 4].copy_from_slice(&[200, 100, 50, 255]);
        }
    }
    let (cropped, logical, pixels, origin) =
        trim_transparent_edges(rgba, [width as u32, height as u32], [10, 20], 1.5).unwrap();
    assert_eq!(pixels, [9, 7]);
    assert!((logical[0] - 6.0).abs() < 1e-4);
    assert!((logical[1] - (7.0 / 1.5)).abs() < 1e-4);
    assert!((origin[0] - (10.0 + 2.0 / 1.5)).abs() < 1e-4);
    assert!((origin[1] - (20.0 + 1.0 / 1.5)).abs() < 1e-4);
    for px in cropped.chunks_exact(4) {
        assert_eq!(px[3], 255);
    }

    let mut rgba2 = vec![0u8; 10 * 6 * 4];
    for y in 1..5 {
        for x in 1..9 {
            let idx = (y * 10 + x) * 4;
            rgba2[idx..idx + 4].copy_from_slice(&[10, 20, 30, 255]);
        }
    }
    let (_, logical2, pixels2, origin2) =
        trim_transparent_edges(rgba2, [10, 6], [4, 8], 2.0).unwrap();
    assert_eq!(pixels2, [8, 4]);
    assert_eq!(logical2, [4.0, 2.0]);
    assert_eq!(origin2, [4.5, 8.5]);
}

#[test]
fn stale_generation_cancels_without_evicting_newer_cache_entry() {
    let fixture = SyntheticModFixture::create(SYNTHETIC_BUTTON_SHADER);
    let service = Service::default();
    let stale_gen = service.capture_generation("mod-src");
    service.evict_source("mod-src");
    let fresh_gen = service.capture_generation("mod-src");
    assert_ne!(stale_gen, fresh_gen);

    let key = fixture.key("mod_only_panel");
    let shared = Arc::new(SharedInterface::load(&fixture.layers, DEFAULT_VIEWPORT, Some("english")).unwrap());
    {
        let mut cache = service.cache.lock().unwrap();
        cache
            .interfaces
            .insert(key.interface_key(), Arc::clone(&shared));
    }

    let cancel = AtomicBool::new(false);
    let empty_tips = BTreeMap::new();
    let err = service
        .render_composed_from_layers(
            key.clone(),
            &fixture.layers,
            RenderParams {
                window_name: "mod_only_panel",
                scale: 1.0,
                read_hour: Some(0),
                art_from_current_install: true,
                close_paths: &["close_button"],
                tooltip_overrides: &empty_tips,
                extra_warnings: Vec::new(),
                admitted_gen: Some(stale_gen),
                scroll: &BTreeMap::new(),
            },
            &cancel,
            |_| Ok(Prepared::uncached(Assets::default(), ())),
            |_, _, _, _, _, _, _| {},
            |_, _, _, _, _, _, _| Ok(()),
        )
        .err()
        .unwrap();
    assert_eq!(err, GameWindowError::Cancelled);
    assert_eq!(service.capture_generation("mod-src"), fresh_gen);
    let cache = service.cache.lock().unwrap();
    assert!(cache.interfaces.contains_key(&key.interface_key()));
}

#[test]
fn a_render_admitted_before_its_source_is_released_is_cancelled_and_caches_nothing() {
    let fixture = SyntheticModFixture::create(SYNTHETIC_BUTTON_SHADER);
    let service = Service::default();
    let released_while_acquiring = service
        .admit("mod-src", || {
            service.evict_source("mod-src");
            Ok::<_, ()>(())
        })
        .unwrap();
    assert!(released_while_acquiring.is_none());

    let ((), admitted) = service.admit("mod-src", || Ok::<_, ()>(())).unwrap().unwrap();
    service.evict_source("mod-src");
    let cancel = AtomicBool::new(false);
    let empty_tips = BTreeMap::new();
    let err = service
        .render_composed_from_layers(
            fixture.key("mod_only_panel"),
            &fixture.layers,
            RenderParams {
                window_name: "mod_only_panel",
                scale: 1.0,
                read_hour: Some(0),
                art_from_current_install: true,
                close_paths: &["close_button"],
                tooltip_overrides: &empty_tips,
                extra_warnings: Vec::new(),
                admitted_gen: Some(admitted),
                scroll: &BTreeMap::new(),
            },
            &cancel,
            |_| {
                Ok(Prepared {
                    assets: Assets::default(),
                    state: (),
                    fingerprint: Some([7; 32]),
                })
            },
            |_, _, _, _, _, _, _| {},
            |_, _, _, _, _, _, _| Ok(()),
        )
        .err()
        .unwrap();
    assert_eq!(err, GameWindowError::Cancelled);
    let cache = service.cache.lock().unwrap();
    assert!(cache.interfaces.is_empty());
    assert!(cache.windows.is_empty());
    assert_eq!(cache.renders.len(), 0);
}

#[test]
fn a_cached_reply_is_cancelled_when_its_content_is_retired_during_preparation() {
    assert_retired_content_cancels_render(true);
}

#[test]
fn a_composed_reply_is_cancelled_when_its_content_is_retired_during_composition() {
    assert_retired_content_cancels_render(false);
}

fn assert_retired_content_cancels_render(cached: bool) {
    let fixture = SyntheticModFixture::create(SYNTHETIC_BUTTON_SHADER);
    let (_guard, device, queue) = gpu::device();
    let service = Service {
        gpu: Mutex::new(Some(GpuContext::from_device(device, queue))),
        ..Service::default()
    };
    let key = fixture.key("mod_only_panel");
    let (_, admitted) = service.admit(&key.source_id, || Ok::<_, ()>(())).unwrap().unwrap();
    let witness = fixture.root_dir.join("mount-witness");
    let retire_mount = || {
        assert!(fixture.layers.generation_is_current());
        let result = fixture.layers.with_file_witness(&witness, || fs::write(&witness, b"changed"));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert!(!fixture.layers.generation_is_current());
    };
    let render = |retire: bool| {
        service.render_composed_from_layers(
            key.clone(),
            &fixture.layers,
            RenderParams {
                window_name: "mod_only_panel",
                scale: 1.0,
                read_hour: Some(0),
                art_from_current_install: true,
                close_paths: &[],
                tooltip_overrides: &BTreeMap::new(),
                extra_warnings: Vec::new(),
                admitted_gen: Some(admitted),
                scroll: &BTreeMap::new(),
            },
            &AtomicBool::new(false),
            |_| {
                if retire && cached {
                    retire_mount();
                }
                Ok(Prepared {
                    assets: Assets::default(),
                    state: (),
                    fingerprint: Some([7; 32]),
                })
            },
            |_, _, _, _, _, _, _| {},
            |_, _, _, _, _, _, _| {
                if retire {
                    assert!(!cached, "the warmed frame should bypass composition");
                    retire_mount();
                }
                Ok(())
            },
        )
    };

    if cached {
        render(false).unwrap();
        assert_eq!(service.cached_render_count(), 1);
    }
    assert_eq!(render(true).err(), Some(GameWindowError::Cancelled));
    assert!(!fixture.layers.generation_is_current());
    assert_eq!(service.capture_generation(&key.source_id), admitted);
    assert_eq!(service.cached_render_count(), 0);
}

#[test]
fn rendered_frames_are_reused_by_fingerprint_bounded_and_dropped_with_their_source() {
    let render = |title: &str| GameWindowRender {
        title: Some(title.to_owned()),
        png_base64: String::new(),
        logical_size: [1.0, 1.0],
        pixel_size: [1, 1],
        scale: 1.0,
        read_hour: Some(0),
        art_from_current_install: true,
        art_label: None,
        regions: Vec::new(),
        warnings: Vec::new(),
        text: Vec::new(),
        placeholders: Vec::new(),
    };
    let frame = |source: &str, fingerprint: u8| RenderFrameKey {
        window: cache_key(source, "rev-1", "game", "user", "", "english", "ship"),
        scale_bits: 1.0_f32.to_bits(),
        fingerprint: [fingerprint; 32],
    };
    let mut cache = RenderFrameCache::new(2);
    cache.insert(frame("a", 1), render("one"));
    cache.insert(frame("a", 2), render("two"));
    assert_eq!(cache.get(&frame("a", 1)).and_then(|hit| hit.title).as_deref(), Some("one"));
    cache.insert(frame("b", 3), render("three"));
    assert_eq!(cache.len(), 2);
    assert!(cache.get(&frame("a", 2)).is_none(), "the least recently used frame is evicted");
    assert!(cache.get(&frame("a", 1)).is_some());
    cache.evict_source("a");
    assert_eq!(cache.len(), 1);
    assert!(cache.get(&frame("b", 3)).is_some());

    let window = [9; 32];
    let unscrolled = BTreeMap::new();
    let base = frame_fingerprint(window, Some(10), true, &[], &unscrolled);
    assert_ne!(base, frame_fingerprint(window, Some(11), true, &[], &unscrolled));
    assert_ne!(base, frame_fingerprint(window, Some(10), true, &["warned".to_owned()], &unscrolled));
    assert_ne!(base, frame_fingerprint([8; 32], Some(10), true, &[], &unscrolled));
    let scrolled = BTreeMap::from([("root/list".to_owned(), 30.0)]);
    assert_ne!(base, frame_fingerprint(window, Some(10), true, &[], &scrolled));
    assert_ne!(
        frame_fingerprint(window, Some(10), true, &[], &scrolled),
        frame_fingerprint(window, Some(10), true, &[], &BTreeMap::from([("root/list".to_owned(), 45.0)]))
    );
}

#[test]
fn a_decoded_hour_is_reused_for_the_same_source_revision_branch_hour_and_tables_only() {
    let key = |source: &str, revision: &str, branch: u64, hour: i32, tables: &[TableId]| DecodedFrameKey {
        source_id: source.to_owned(),
        revision: revision.to_owned(),
        branch,
        hour,
        tables: tables.to_vec(),
    };
    let tables = [TableId::VariantDefinitions, TableId::VariantModules];
    let at = key("a", "rev-1", 1, 100, &tables);
    let mut frames = DecodedFrames::new(2);
    frames.insert(at.clone(), Arc::new("hour 100"));
    assert_eq!(frames.get(&at).as_deref(), Some(&"hour 100"), "a scroll or tab render at one hour reads the decoded hour again");
    for other in [
        key("b", "rev-1", 1, 100, &tables),
        key("a", "rev-2", 1, 100, &tables),
        key("a", "rev-1", 2, 100, &tables),
        key("a", "rev-1", 1, 101, &tables),
        key("a", "rev-1", 1, 100, &tables[..1]),
    ] {
        assert!(frames.get(&other).is_none(), "{other:?} is another decoded hour");
    }
    frames.insert(key("a", "rev-1", 1, 101, &tables), Arc::new("hour 101"));
    assert!(frames.get(&at).is_some());
    frames.insert(key("b", "rev-1", 1, 100, &tables), Arc::new("other source"));
    assert!(frames.get(&key("a", "rev-1", 1, 101, &tables)).is_none(), "the least recently used hour is dropped");
    assert!(frames.get(&at).is_some());
    frames.evict_source("a");
    assert!(frames.get(&at).is_none(), "a source's decoded hours go with the source");
    assert!(frames.get(&key("b", "rev-1", 1, 100, &tables)).is_some());
    frames.clear();
    assert!(frames.get(&key("b", "rev-1", 1, 100, &tables)).is_none());
}

#[test]
fn sub_window_regions_take_their_place_in_paint_order() {
    let region = |path: &str| GameWindowRegion {
        label: None,
        path: path.to_owned(),
        rect: [0.0, 0.0, 1.0, 1.0],
        clip: None,
        disabled: false,
        close: false,
        passthrough: false,
        view: None,
        preview: None,
        modified_views: Vec::new(),
        tooltip: None,
        alpha_mask: None,
        scroll: None,
    };
    let parts = ["root", "root.backdrop", "root.slots", "root.close_button"];
    let ordered = paint_ordered_regions(
        &parts,
        vec![region("root.backdrop"), region("root.close_button")],
        vec![(2, vec![region("sub.slot")]), (9, vec![region("sub.top")])],
        &[],
    );
    let paths: Vec<&str> = ordered.iter().map(|region| region.path.as_str()).collect();
    assert_eq!(paths, ["root.backdrop", "sub.slot", "root.close_button", "sub.top"]);
    let covered = paint_ordered_regions(
        &parts,
        vec![region("root.backdrop"), region("root.close_button")],
        vec![(2, vec![region("sub.slot")]), (9, vec![region("sub.top")])],
        &[(3, [0.0, 0.0, 100.0, 100.0])],
    );
    let paths: Vec<&str> = covered.iter().map(|region| region.path.as_str()).collect();
    assert_eq!(paths, ["root.close_button", "sub.top"], "a window drawn over others takes the clicks and hovers of what it covers");
}

#[test]
fn production_effect_compilation_and_gui_binding_renders_mod_window() {
    let fixture = SyntheticModFixture::create(SYNTHETIC_BUTTON_SHADER);
    let (_guard, device, queue) = gpu::device();
    let gpu = GpuContext::from_device(device, queue);
    let shared = SharedInterface::load(&fixture.layers, DEFAULT_VIEWPORT, Some("english")).unwrap();
    let mut cached = CachedWindow::load(
        &gpu,
        &fixture.layers,
        &shared,
        "mod_only_panel",
        &Assets::default(),
        Decode::default(),
    )
    .unwrap();
    let root = cached.guis.template(b"mod_only_panel").unwrap();
    let assets = cached.gui_assets(DEFAULT_VIEWPORT.map(|v| v as i32));
    let layout = layout_window(
        root,
        &assets,
        DEFAULT_VIEWPORT.map(|v| v as i32),
        |_| {},
    )
    .unwrap();
    let CachedWindow {
        guis,
        gui,
        localisation,
        pass,
        ..
    } = &mut cached;
    let draw_assets = WindowGuiAssets {
        gui,
        guis,
        localisation,
        physical_viewport: Some(DEFAULT_VIEWPORT.map(|v| v as i32)),
    };
    let output = match render_layout_offscreen(&gpu, pass, &layout, &draw_assets, 1.0) {
        Ok(rendered) => rendered,
        Err(GameWindowError::Failed(msg)) if msg.contains("DXC not found") => {
            let mut probe = Batch::default();
            native_gui::draw(&layout, [0, 0], &draw_assets, &mut probe).unwrap();
            let [min_x, min_y, width, height] = batch_bounds(&probe).unwrap();
            let mut batch = Batch::default();
            native_gui::draw(&layout, [-min_x, -min_y], &draw_assets, &mut batch).unwrap();
            assert!(
                !batch.quads.is_empty(),
                "CachedWindow + layout_window must emit bound quads"
            );
            let native_quad = batch.quads[0]
                .exact
                .as_ref()
                .and_then(|exact| exact.native.as_ref())
                .expect("production GuiResources must attach parsed native shader");
            assert_eq!(native_quad.effect.technique.as_str(), "Up");
            assert_eq!(
                native_quad.effect.asset.defines,
                shader_pipeline::library::globals(SYNTHETIC_MAP_SIZE, Decode::default())
            );
            let wgsl_effect = compiled_wgsl_effect(&fixture.layers, b"gfx/FX/buttonstate.shader");
            for quad in &mut batch.quads {
                if let Some(exact) = quad.exact.as_mut()
                    && let Some(native) = exact.native.as_mut()
                {
                    Arc::make_mut(native).effect.asset = Arc::clone(&wgsl_effect);
                }
            }
            render_batch_offscreen(
                &gpu,
                pass,
                &batch,
                [width as u32, height as u32],
                [min_x, min_y],
                1.0,
            )
            .unwrap()
        }
        Err(other) => panic!("unexpected render failure: {other}"),
    };
    assert_eq!(output.pixel_size, [20, 12]);
    assert_eq!(output.logical_size, [20.0, 12.0]);
    assert_eq!(output.origin, [2.0, 2.0]);
    let center = ((6 * 20 + 10) * 4) as usize;
    assert_eq!(&output.rgba[center..center + 4], &[220, 110, 40, 255]);
}

#[test]
fn service_refuses_non_blended_shader_in_layer_mode() {
    let fixture = SyntheticModFixture::create(SYNTHETIC_OPAQUE_SHADER);
    let (_guard, device, queue) = gpu::device();
    let gpu = GpuContext::from_device(device, queue);
    let plate = dds::Texture::from_rgba8(Rgba8Image {
        width: 24,
        height: 16,
        pixels: synthetic_plate_rgba(),
    });
    let textures = IconTextures::new(gpu.device(), gpu.queue(), &[plate]).unwrap();
    let lazy = LazyTextures::new();
    let mut pass =
        SpritePass::new(gpu.device(), gpu.queue(), &textures, &lazy, OUTPUT_FORMAT).unwrap();
    let effect = compiled_wgsl_effect(&fixture.layers, b"gfx/FX/buttonstate.shader");
    let batch = plate_batch(effect, 24.0, 16.0);

    let err = render_batch_offscreen(&gpu, &mut pass, &batch, [24, 16], [0, 0], 1.0)
        .err()
        .unwrap();
    assert!(matches!(err, GameWindowError::Failed(_)));
    assert!(
        err.to_string().contains("without blending"),
        "expected non-blended layer refusal, got: {err}"
    );
}

#[test]
fn a_list_box_scrolls_to_the_rows_below_its_visible_area() {
    content_reader_script::test_game::enter();
    let gui = native::read_at(
        br#"guiTypes = {
            scrollbarType = {
                name = "list_slider" size = { x = 10 y = 60 } minValue = 0 maxValue = 1
                slider = "slider" track = "track" leftButton = "down" rightButton = "up"
                buttonType = { name = "up" spriteType = "GFX_arrow" }
                buttonType = { name = "down" spriteType = "GFX_arrow" }
                guiButtonType = { name = "track" spriteType = "GFX_thumb" }
                guiButtonType = { name = "slider" spriteType = "GFX_thumb" }
            }
            containerWindowType = {
                name = "list_panel"
                size = { width = 200 height = 200 }
                smoothListboxType = {
                    name = "rows"
                    position = { x = 4 y = 6 }
                    size = { x = 30 y = 25 }
                    scrollbarType = "list_slider"
                }
                listboxType = {
                    name = "plain_rows"
                    position = { x = 100 y = 6 }
                    size = { x = 30 y = 25 }
                    scrollbarType = "list_slider"
                }
            }
        }"#,
        [400, 300],
    );
    let root = gui.template("list_panel").unwrap().clone();
    let mut resources = gui_fixture::fixture_with(gui);
    resources.add_sprite("GFX_arrow", [10, 10], 1);
    resources.add_sprite("GFX_thumb", [3, 2], 1);
    let list = root.find(native::Kind::SmoothListBox, "rows").unwrap();
    let layout = layout_window(&root, &resources, [400, 300], |_| {}).unwrap();
    let holder = layout.holders.iter().find(|holder| holder.path == list.path).unwrap();
    let rows = [[10, 10]; 5];
    let shown = |places: Vec<Option<[i32; 2]>>| places.iter().map(Option::is_some).collect::<Vec<_>>();

    let mut top = ComposedPlan::default();
    assert_eq!(
        shown(top.list_rows(list, holder, &rows, &resources).unwrap()),
        [true, true, true, false, false]
    );
    let own = |holder: &native_gui::Holder, x: i32| {
        [(holder.logical[0] + x) as f32, (holder.logical[1] + 6) as f32, 30.0, 25.0]
    };
    let region = &top.extra_regions[0];
    assert_eq!(region.path, list.path);
    assert!(region.passthrough);
    assert_eq!(region.rect, own(holder, 4), "the wheel target is the list's own rectangle");
    assert_eq!(
        region.scroll,
        Some(GameWindowScroll {
            list: list.path.clone(),
            vertical: true,
            position: 0.0,
            range: 25.0,
            step: 10.0,
            page: 25.0,
            control: GameWindowScrollControl::List,
        })
    );
    let controls: Vec<GameWindowScrollControl> = top.extra_regions[1..]
        .iter()
        .map(|region| {
            let scroll = region.scroll.as_ref().expect("a scrollbar part moves its list");
            assert_eq!((scroll.list.as_str(), region.passthrough), (list.path.as_str(), false));
            scroll.control
        })
        .collect();
    for wanted in [
        GameWindowScrollControl::Step { direction: -1 },
        GameWindowScrollControl::Step { direction: 1 },
        GameWindowScrollControl::Track,
    ] {
        assert!(controls.contains(&wanted), "{wanted:?} has an input region: {controls:?}");
    }
    assert!(
        controls.iter().any(|control| matches!(control, GameWindowScrollControl::Thumb { travel, thumb: 0 } if *travel > 0)),
        "the thumb drags along its track: {controls:?}"
    );
    assert_eq!(top.scrollbars.len(), 1);
    assert!(!top.scrollbars[0].parts.is_empty());

    let plain = root.find(native::Kind::ListBox, "plain_rows").unwrap();
    let plain_holder = layout.holders.iter().find(|holder| holder.path == plain.path).unwrap();
    let mut beside = ComposedPlan::default();
    assert_eq!(
        shown(beside.list_rows(plain, plain_holder, &rows, &resources).unwrap()),
        [true, true, false, false, false]
    );
    let plain_region = &beside.extra_regions[0];
    assert_eq!(plain_region.rect, own(plain_holder, 100), "a list beside another scrolls only itself");
    assert_eq!(
        plain_region.scroll.as_ref().map(|scroll| (scroll.range, scroll.step, scroll.page)),
        Some((3.0, 1.0, 2.0))
    );

    let mut end = ComposedPlan::scrolled(BTreeMap::from([(list.path.clone(), 400.0)]));
    assert_eq!(
        shown(end.list_rows(list, holder, &rows, &resources).unwrap()),
        [false, false, true, true, true]
    );
    assert_eq!(
        end.extra_regions[0].scroll.as_ref().map(|scroll| scroll.position),
        Some(25.0)
    );

    let mut short = ComposedPlan::default();
    assert_eq!(
        shown(short.list_rows(list, holder, &rows[..2], &resources).unwrap()),
        [true, true]
    );
    assert!(short.extra_regions.is_empty());
    assert!(short.scrollbars.is_empty());
}

#[test]
fn a_placeholder_takes_the_place_and_rectangle_of_the_art_it_stands_for() {
    content_reader_script::test_game::enter();
    let gui = native::read_at(
        br#"guiTypes = {
            containerWindowType = {
                name = "badge_panel"
                size = { width = 200 height = 100 }
                iconType = { name = "badge" spriteType = "GFX_badge" position = { x = 12 y = 8 } }
                iconType = { name = "frame" spriteType = "GFX_badge" position = { x = 80 y = 8 } }
            }
        }"#,
        [400, 300],
    );
    let root = gui.template("badge_panel").unwrap().clone();
    let mut resources = gui_fixture::fixture_with(gui);
    resources.add_sprite("GFX_badge", [20, 10], 1);
    let badge = root.find(native::Kind::Icon, "badge").unwrap();
    let mut layout = layout_window(&root, &resources, [400, 300], |_| {}).unwrap();
    let drawn = layout.regions.iter().find(|region| region.path == badge.path).unwrap().rect;

    let mut plan = ComposedPlan::default();
    plan.placeholder(&badge.path, None, "Badge", "the chosen badge", "not recorded");
    plan.placeholder("row:0", Some([1.0, 2.0, 3.0, 4.0]), "Marker", "the marker", "unknown");
    plan.placeholder("absent", None, "Ghost", "a sprite", "never drawn");
    let placed = plan.place_placeholders(&mut layout);

    assert_eq!(
        placed.iter().map(|placeholder| (placeholder.label.as_str(), placeholder.rect)).collect::<Vec<_>>(),
        [("Badge", drawn), ("Marker", [1.0, 2.0, 3.0, 4.0])]
    );
    assert!(!layout.parts.iter().any(|part| part.path == badge.path), "the art it stands for is not drawn");
    assert!(layout.parts.iter().any(|part| part.path.ends_with("frame")), "other art stays");
    let tips: Vec<_> = plan.extra_regions.iter().map(|region| (region.path.as_str(), region.rect, region.tooltip.clone())).collect();
    assert_eq!(tips[0], (badge.path.as_str(), drawn, Some(GameWindowTooltip {
        title: "Badge".to_owned(),
        body: None,
        detail: None,
        missing: Vec::new(),
    })), "its own region names the item, and its reason goes to the notes");
    assert!(plan.warnings.iter().any(|warning| warning == "Badge: the chosen badge: not recorded"), "{:?}", plan.warnings);
    assert_eq!(layout.regions.iter().filter(|region| region.path == badge.path).count(), 0, "the replaced art's own region and tooltip are gone");
    assert_eq!(
        plan.text.iter().map(|entry| (entry.label.as_str(), entry.value.clone(), entry.missing.clone())).collect::<Vec<_>>(),
        [
            ("Badge", None, Some("the chosen badge: not recorded".to_owned())),
            ("Marker", None, Some("the marker: unknown".to_owned())),
            ("Ghost", None, Some("a sprite: never drawn".to_owned())),
        ]
    );
    assert!(plan.warnings.iter().any(|warning| warning.contains("absent")), "{:?}", plan.warnings);
}

#[test]
fn a_window_withholds_each_typed_missing_reason_once_under_its_data_and_never_its_art() {
    let tip = |title: &str, body: Option<&str>, missing: &[&str]| GameWindowTooltip { title: title.to_owned(), body: body.map(str::to_owned), detail: None, missing: missing.iter().map(|why| (*why).to_owned()).collect() };
    let region = |path: &str, tooltip: GameWindowTooltip| GameWindowRegion { label: None, path: path.to_owned(), rect: [0.0; 4], clip: None, disabled: false, close: false, passthrough: false, view: None, preview: None, modified_views: Vec::new(), tooltip: Some(tooltip), alpha_mask: None, scroll: None };
    let regions = vec![
        region("funds", tip("Funds", Some("12"), &["funds are unavailable at this hour"])),
        region("trait", tip(BLANK_VALUE, None, &["the trait's visibility cannot be evaluated"])),
        region("again", tip("Funds", None, &["funds are unavailable at this hour"])),
        region("cost", tip("Cost", Some("40"), &[])),
    ];
    let text = |path: &str, label: &str, missing: Option<&str>| GameWindowText { path: path.to_owned(), label: label.to_owned(), value: None, missing: missing.map(str::to_owned) };
    let entries = [text("size", "Size", Some("the size threshold is unread")), text("badge", "Badge", Some("the badge art: never drawn")), text("name", "Name", None)];
    let art: BTreeSet<String> = ["badge".to_owned()].into();
    assert_eq!(
        withheld(&regions, &entries, &art, "Organisation"),
        [
            ("Funds".to_owned(), "funds are unavailable at this hour".to_owned()),
            ("Organisation".to_owned(), "the trait's visibility cannot be evaluated".to_owned()),
            ("Size".to_owned(), "the size threshold is unread".to_owned()),
        ]
    );
}

#[test]
fn ensure_assets_retries_upload_after_missing_deferred_texture_is_restored() {
    let (_guard, device, queue) = gpu::device();
    let gpu = GpuContext::from_device(device, queue);
    let fixture = SyntheticModFixture::create(SYNTHETIC_BUTTON_SHADER);
    let mod_extra = fixture.root_dir.join("mod/gfx/ui/extra.tga");
    fs::write(&mod_extra, make_tga_rgba8(8, 8, &[40, 80, 120, 255].repeat(64))).unwrap();
    let layers = ResolvedLayers::from_folders(&[
        (fixture.root_dir.join("base").as_path(), &[][..]),
        (fixture.root_dir.join("mod").as_path(), &[][..]),
    ])
    .unwrap();
    let shared = SharedInterface::load(&layers, DEFAULT_VIEWPORT, Some("english")).unwrap();
    let mut window = CachedWindow::load(
        &gpu,
        &layers,
        &shared,
        "mod_only_panel",
        &Assets::default(),
        Decode::default(),
    )
    .unwrap();
    let initial_pages = window.textures.page_count();
    assert!(initial_pages >= 1);

    let mod_plate = fixture.root_dir.join("mod/gfx/ui/plate.tga");
    let base_plate = fixture.root_dir.join("base/gfx/ui/plate.tga");
    let saved_mod = fs::read(&mod_plate).unwrap();
    let saved_base = fs::read(&base_plate).unwrap();
    fs::remove_file(&mod_plate).unwrap();
    fs::remove_file(&base_plate).unwrap();

    let extra = Assets {
        textures: std::collections::BTreeSet::from([b"gfx/ui/extra.tga".to_vec()]),
        ..Default::default()
    };
    let failed = window.ensure_assets(&gpu, &layers, &extra);
    assert!(failed.is_err());
    assert_eq!(window.textures.page_count(), initial_pages);

    fs::write(&base_plate, &saved_base).unwrap();
    fs::write(&mod_plate, &saved_mod).unwrap();
    window.ensure_assets(&gpu, &layers, &extra).unwrap();
    assert_eq!(window.textures.page_count(), initial_pages + 1);

    let extra2_path = fixture.root_dir.join("base/gfx/ui/a_extra2.tga");
    let locked_path = fixture.root_dir.join("base/gfx/ui/z_locked.tga");
    fs::write(
        &extra2_path,
        make_tga_rgba8(12, 12, &[60, 120, 180, 255].repeat(144)),
    )
    .unwrap();
    fs::write(
        &locked_path,
        make_tga_rgba8(12, 12, &[10, 20, 30, 255].repeat(144)),
    )
    .unwrap();
    let layers = ResolvedLayers::from_folders(&[
        (fixture.root_dir.join("base").as_path(), &[][..]),
        (fixture.root_dir.join("mod").as_path(), &[][..]),
    ])
    .unwrap();
    #[cfg(windows)]
    let locked = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new().read(true).share_mode(0).open(&locked_path).unwrap()
    };
    #[cfg(unix)]
    let locked = {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&locked_path, fs::Permissions::from_mode(0o000)).unwrap();
        locked_path
    };
    let partial = Assets {
        textures: std::collections::BTreeSet::from([
            b"gfx/ui/a_extra2.tga".to_vec(),
            b"gfx/ui/z_locked.tga".to_vec(),
        ]),
        ..Default::default()
    };
    assert!(window.ensure_assets(&gpu, &layers, &partial).is_err());
    assert_eq!(window.textures.page_count(), initial_pages + 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
    }
    drop(locked);
    let only_extra2 = Assets {
        textures: std::collections::BTreeSet::from([b"gfx/ui/a_extra2.tga".to_vec()]),
        ..Default::default()
    };
    window.ensure_assets(&gpu, &layers, &only_extra2).unwrap();
    assert_eq!(window.textures.page_count(), initial_pages + 2);
}


const PARITY: u8 = 2;

fn over(ground: [u8; 4], layer: &[u8]) -> [u8; 4] {
    let alpha = u32::from(layer[3]);
    let mut out = [0, 0, 0, u8::MAX];
    for channel in 0..3 {
        let under = (u32::from(ground[channel]) * (255 - alpha) + 127) / 255;
        out[channel] = (u32::from(layer[channel]) + under).min(255) as u8;
    }
    out
}

fn filled(device: &wgpu::Device, queue: &wgpu::Queue, size: [u32; 2], ground: [u8; 4]) -> wgpu::Texture {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("game window ground"),
        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let [r, g, b, a] = ground.map(|value| f64::from(value) / 255.0);
    let mut encoder = device.create_command_encoder(&Default::default());
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("game window ground"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }), store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    }));
    queue.submit([encoder.finish()]);
    texture
}

fn read_frame(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Vec<u8> {
    let mut bytes = read_texture(device, queue, texture, 4).unwrap();
    for pixel in bytes.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    bytes
}

fn pixel(frame: &[u8], width: u32, x: i32, y: i32) -> [u8; 4] {
    let at = ((y * width as i32 + x) * 4) as usize;
    [frame[at], frame[at + 1], frame[at + 2], frame[at + 3]]
}

#[test]
fn windows_are_admitted_by_bytes_and_the_oldest_leaves_first() {
    let key = |window: &str| cache_key("src", "rev-1", "game", "user", "", "english", window);
    let mut cache: WindowCache<&str> = WindowCache::new(100);
    assert!(cache.insert(key("a"), "a", 60).is_empty());
    assert!(cache.insert(key("b"), "b", 30).is_empty());
    assert_eq!(cache.bytes(), 90);
    assert_eq!(cache.insert(key("c"), "c", 50), ["a"], "the oldest window leaves to make room");
    assert_eq!(cache.bytes(), 80);
    assert_eq!(cache.reweigh(&key("b"), 70), ["c"], "a window that grew keeps its place and sheds the others");
    assert_eq!(cache.bytes(), 70);
    assert_eq!(cache.insert(key("d"), "d", 200), ["b"], "the cache never evicts the window it is admitting");
    assert_eq!(cache.bytes(), 200);
    assert_eq!(cache.remove(&key("d")), Some("d"));
    assert_eq!(cache.bytes(), 0);
    let refusal = over_budget("tank_designer", 200, 100);
    assert!(refusal.contains("tank_designer") && refusal.contains("200") && refusal.contains("100"), "{refusal}");
}

#[test]
fn a_native_effect_lays_over_the_ground_as_its_bitmap_through_a_panel_and_on_the_map() {
    let fixture = SyntheticModFixture::create(SYNTHETIC_BUTTON_SHADER);
    let (_guard, device, queue) = gpu::device();
    let gpu = GpuContext::from_device(device.clone(), queue.clone());
    let plate = dds::Texture::from_rgba8(Rgba8Image {
        width: 24,
        height: 16,
        pixels: synthetic_plate_rgba(),
    });
    let textures = IconTextures::new(gpu.device(), gpu.queue(), &[plate]).unwrap();
    let lazy = LazyTextures::new();
    let effect = compiled_wgsl_effect(&fixture.layers, b"gfx/FX/buttonstate.shader");
    let batch = plate_batch(Arc::clone(&effect), 24.0, 16.0);
    for scale in [1.2, 1.4] {
        let mut bitmap_pass = SpritePass::new(gpu.device(), gpu.queue(), &textures, &lazy, OUTPUT_FORMAT).unwrap();
        let (bitmap, pixels) = render_batch_pixels(&gpu, &mut bitmap_pass, &batch, [24, 16], scale).unwrap();
        let composition = Arc::new(Composition {
            batch: batch.clone(),
            logical_size: [24, 16],
            extent_origin: [0, 0],
            textures: textures.clone(),
            lazy: Arc::clone(&lazy),
            effects: vec![Arc::clone(&effect)],
            title: None,
            read_hour: None,
            art_from_current_install: true,
            art_label: None,
            regions: Vec::new(),
            warnings: Vec::new(),
            text: Vec::new(),
            placeholders: Vec::new(),
            withheld: Vec::new(),
            tooltip: Err("no tooltip art in this test".to_owned()),
            tooltip_defines: Err("no tooltip defines in this test".to_owned()),
        });
        let mut panel = Panel::new(&device, &queue, wgpu::TextureFormat::Bgra8Unorm, composition).unwrap();
        let ground = [200, 60, 30, 255];
        let target = [64, 48];
        let frame = filled(&device, &queue, target, ground);
        queue.submit(panel.prepare(&device, &queue, scale).unwrap());
        assert_eq!(panel.pixels(scale).unwrap(), pixels);
        let origin = [17, 9];
        let mut encoder = device.create_command_encoder(&Default::default());
        panel
            .render(&mut encoder, &frame.create_view(&Default::default()), origin, [0, 0, target[0], target[1]], target)
            .unwrap();
        queue.submit([encoder.finish()]);
        let drawn = read_frame(&device, &queue, &frame);
        let mut translucent = 0;
        for y in 0..target[1] as i32 {
            for x in 0..target[0] as i32 {
                let (lx, ly) = (x - origin[0], y - origin[1]);
                let inside = lx >= 0 && ly >= 0 && lx < pixels[0] as i32 && ly < pixels[1] as i32;
                let want = if inside {
                    let from = ((ly * pixels[0] as i32 + lx) * 4) as usize;
                    translucent += usize::from(bitmap[from + 3] > 0 && bitmap[from + 3] < 255);
                    over(ground, &bitmap[from..from + 4])
                } else {
                    ground
                };
                let got = pixel(&drawn, target[0], x, y);
                for channel in 0..3 {
                    assert!(
                        got[channel].abs_diff(want[channel]) <= PARITY,
                        "at {scale}x, pixel ({x}, {y}): drawn {got:?}, bitmap over ground {want:?}"
                    );
                }
            }
        }
        assert!(translucent > 0, "the plate's translucent edge is blended at {scale}x");
        assert!(panel.bytes().gpu > 0 && panel.bytes().cpu > 0);
    }

    let scale = 1.0;
    let ground = [200, 60, 30, 255];
    let target = [64, 48];
    let mut bitmap_pass = SpritePass::new(gpu.device(), gpu.queue(), &textures, &lazy, OUTPUT_FORMAT).unwrap();
    let (bitmap, pixels) = render_batch_pixels(&gpu, &mut bitmap_pass, &batch, [24, 16], scale).unwrap();

    let map = viewer_gpu::gpu_contract::Targets::new(&device, target, target, 1, viewer_gpu::gpu_contract::SeaBed::Half);
    let [r, g, b, a] = ground.map(|value| f64::from(value) / 255.0);
    let mut encoder = device.create_command_encoder(&Default::default());
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("map ground"),
        color_attachments: &[Some(map.output_attachment(wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a })))],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    }));
    queue.submit([encoder.finish()]);
    let mut map_pass = SpritePass::new(gpu.device(), gpu.queue(), &textures, &lazy, OUTPUT_FORMAT).unwrap();
    let arena = shader_pipeline::gpu::Arena::new(&device);
    arena.reset();
    map_pass.upload(&device, &queue, &arena, &batch, target, scale);
    arena.flush(&queue);
    let mut encoder = device.create_command_encoder(&Default::default());
    map_pass.draw(&mut encoder, &map);
    queue.submit([encoder.finish()]);
    let on_map = read_texture(&device, &queue, map.output(), 4).unwrap();
    for y in 0..target[1] as i32 {
        for x in 0..target[0] as i32 {
            let inside = x < pixels[0] as i32 && y < pixels[1] as i32;
            let want = if inside {
                let from = ((y * pixels[0] as i32 + x) * 4) as usize;
                over(ground, &bitmap[from..from + 4])
            } else {
                ground
            };
            let got = pixel(&on_map, target[0], x, y);
            for channel in 0..3 {
                assert!(
                    got[channel].abs_diff(want[channel]) <= PARITY,
                    "on the map at {scale}x, pixel ({x}, {y}): drawn {got:?}, bitmap over ground {want:?}"
                );
            }
            assert_eq!(got[3], u8::MAX, "on the map at {scale}x, pixel ({x}, {y}) leaves the frame opaque, as the game's backbuffer is");
        }
    }
}

#[test]
fn a_composed_window_keeps_its_regions_text_and_placeholders_on_the_art_it_draws() {
    let fixture = SyntheticModFixture::create(SYNTHETIC_BUTTON_SHADER);
    let (_guard, device, queue) = gpu::device();
    let service = Service::in_frame(device.clone(), queue.clone(), wgpu::TextureFormat::Bgra8Unorm);
    let cancel = AtomicBool::new(false);
    let tips = BTreeMap::new();
    let scroll = BTreeMap::new();
    let params = |scale: f32| RenderParams {
        window_name: "mod_only_panel",
        scale,
        read_hour: Some(7),
        art_from_current_install: true,
        close_paths: &["close_button"],
        tooltip_overrides: &tips,
        extra_warnings: Vec::new(),
        admitted_gen: None,
        scroll: &scroll,
    };
    let composed = |service: &Service, scale: f32| {
        service.compose_from_layers(
            fixture.key("mod_only_panel"),
            &fixture.layers,
            params(scale),
            &cancel,
            |_| Ok(Prepared::uncached(Assets::default(), "recorded value")),
            |root, _, _, _, instance, _, _| super::compose::disable_by_name(instance, root, "close_button"),
            |plan, _, _, _, _, _, value| {
                plan.text("mod_only_panel", "Value", Ok((*value).to_owned()));
                plan.placeholder("mod_only_panel/flag", Some([40.0, 10.0, 8.0, 6.0]), "Flag", "the target's flag", "not recorded");
                Ok(())
            },
        )
    };
    let composition = composed(&service, 1.5).unwrap();
    let close = composition.regions.iter().find(|region| region.path.ends_with("close_button")).unwrap().clone();
    assert_eq!(close.rect, [0.0, 0.0, 24.0, 16.0], "the region sits on the art at the panel's geometric origin");
    assert!(close.close && close.disabled, "{close:?}");
    let [ex, ey] = composition.extent_origin.map(|value| value as f32);
    let flag = composition.placeholders.iter().find(|placeholder| placeholder.label == "Flag").unwrap();
    assert_eq!(flag.rect, [40.0 - ex, 10.0 - ey, 8.0, 6.0], "a placeholder moves with the regions");
    assert!(composition.regions.iter().any(|region| region.path == "mod_only_panel/flag" && region.disabled && region.rect == flag.rect));
    let text: Vec<_> = composition.text.iter().map(|entry| (entry.label.as_str(), entry.value.as_deref(), entry.missing.as_deref())).collect();
    assert_eq!(text, [("Value", Some("recorded value"), None), ("Flag", None, Some("the target's flag: not recorded"))]);
    assert_eq!(composition.read_hour, Some(7));
    assert_eq!(composition.art_label.as_deref(), Some(ART_FROM_CURRENT_INSTALL));
    assert_eq!(service.census().windows, 1);
    assert!(service.census().window_bytes > 0);

    let mut panel = Panel::new(&device, &queue, wgpu::TextureFormat::Bgra8Unorm, Arc::new(composition)).unwrap();
    let ground = [12, 34, 56, 255];
    let target = [80, 60];
    let frame = filled(&device, &queue, target, ground);
    queue.submit(panel.prepare(&device, &queue, 1.5).unwrap());
    let origin = [6, 4];
    let mut encoder = device.create_command_encoder(&Default::default());
    panel
        .render(&mut encoder, &frame.create_view(&Default::default()), origin, [0, 0, target[0], target[1]], target)
        .unwrap();
    queue.submit([encoder.finish()]);
    let drawn = read_frame(&device, &queue, &frame);
    let centre = [origin[0] + (12.0 * 1.5) as i32, origin[1] + (8.0 * 1.5) as i32];
    assert_ne!(pixel(&drawn, target[0], centre[0], centre[1])[..3], ground[..3], "the close region's centre lands on the drawn button");
    assert_eq!(pixel(&drawn, target[0], origin[0] - 1, centre[1])[..3], ground[..3], "nothing is drawn left of the panel");

    let bitmap = Service {
        cache: Mutex::new(CacheState::default()),
        gpu: Mutex::new(Some(GpuContext::from_device(device.clone(), queue.clone()))),
    }
    .render_composed_from_layers(
            fixture.key("mod_only_panel"),
            &fixture.layers,
            params(1.5),
            &cancel,
            |_| Ok(Prepared::uncached(Assets::default(), "recorded value")),
            |root, _, _, _, instance, _, _| super::compose::disable_by_name(instance, root, "close_button"),
            |_, _, _, _, _, _, _| Ok(()),
        )
        .unwrap();
    let trimmed = bitmap.regions.iter().find(|region| region.path.ends_with("close_button")).unwrap();
    assert_eq!(trimmed.rect[2..], close.rect[2..]);
    assert!(trimmed.rect[0] <= close.rect[0] && trimmed.rect[1] <= close.rect[1], "the bitmap's trim moves its regions by the transparent edge it cut: {:?}", trimmed.rect);

    let tight = Service::in_frame(device.clone(), queue.clone(), wgpu::TextureFormat::Bgra8Unorm).budgeted(1);
    let refused = composed(&tight, 1.0).err().unwrap();
    assert!(matches!(&refused, GameWindowError::Refused(text) if text.contains("bytes of art")), "{refused:?}");
    assert_eq!(tight.census().windows, 0);
}

fn same_standing_and_keys(window: &str, table: TableId, hour: i32, view: &replay_frame::frame::TableView, today: &replay_frame::frame::TableView, old: &viewer_layer_core::playhead_host::mirror::Mirror) -> bool {
    use replay_columnar::manifest::Status;
    use replay_frame::frame::TableView;
    match old.status() {
        Some(Status::Complete) => match (today, view) {
            (TableView::Complete(_), TableView::Complete(rows)) => {
                assert_eq!(rows.len(), old.rows().count(), "{window}: {table:?} at hour {hour}: one row per live key");
                assert!(old.rows().all(|slot| old.key(slot).is_some_and(|key| rows.contains_key(key))), "{window}: {table:?} at hour {hour}: the same keys, absent keys absent");
                return true;
            }
            (TableView::Unavailable { .. }, TableView::Unavailable { .. }) => {}
            _ => panic!("{window}: {table:?} at hour {hour}: today's frame holds {today:?}, the reader's {view:?}"),
        },
        Some(Status::NotRecorded) => assert!(matches!(view, TableView::NotRecorded { .. }), "{window}: {table:?} at hour {hour} reads {view:?}"),
        Some(Status::Unavailable { .. }) => assert_eq!(view, &TableView::Unavailable { reason: old.reason().unwrap_or_default().to_owned() }, "{window}: {table:?} at hour {hour}"),
        other => panic!("{window}: {table:?} at hour {hour}: the campaign wrote no {other:?}"),
    }
    false
}

#[test]
fn each_game_window_reads_its_tables_through_the_reader_as_today_s_frame_at_random_hours() {
    use replay_frame::frame::TableView;
    use viewer_layer_core::playhead_host::views::view;
    use viewer_layer_core::test_support::dual::{Rng, campaign, plain, plain_campaign, state_tables};
    use viewer_playback_support::reader_frames::Frames;
    const HOURS: u32 = 120;
    let windows: [(&str, &[TableId]); 4] = [
        ("equipment designer", equipment_designer::REQUIRED_TABLES),
        ("organisation traits", industrial_organisation::SubView::Traits.required_tables()),
        ("organisation history", industrial_organisation::SubView::History.required_tables()),
        ("organisation policy", industrial_organisation::SubView::Policy.required_tables()),
    ];
    let recorded = state_tables();
    let (mut compared, mut with_rows) = ([0usize; 2], 0usize);
    for (seed, (window, wanted)) in windows.into_iter().enumerate() {
        let seed = 300 + seed as u64 * 10;
        let tables: Vec<TableId> = wanted.iter().copied().filter(|table| recorded.contains(table)).collect();
        assert!(!tables.is_empty(), "{window} reads recorded tables");
        let numbers: Vec<TableId> = tables.iter().copied().filter(|&table| plain(table)).collect();
        let campaigns = [(false, tables), (true, numbers)];
        for (exact, tables) in campaigns.into_iter().filter(|(_, tables)| !tables.is_empty()) {
            let written = if exact { plain_campaign(seed + 1, &tables, HOURS) } else { campaign(seed, &tables, HOURS) };
            let frames = Frames::new(&written.reader, Default::default());
            let mut rng = Rng::new(seed + 2);
            for _ in 0..30 {
                let hour = rng.below(u64::from(HOURS)) as i32;
                let asked = frames.asks();
                let frame = read_through(&frames, 0, hour, &tables).expect("an hour on the line is read");
                assert_eq!(frames.asks(), asked + 1, "{window} at hour {hour}: one lookup, no hour replayed");
                assert_eq!(frame.hour, hour);
                for &table in &tables {
                    let kinds = &written.kinds[table.index()];
                    let columns: Vec<usize> = (0..kinds.len()).collect();
                    let old = written.old_mirror(table, &columns, true, hour);
                    let view = &*frame.tables[table.index()];
                    let (today, _) = view::make(table, &old, (kinds.as_slice(), u64::MAX), false, &mut Vec::new());
                    with_rows += usize::from(same_standing_and_keys(window, table, hour, view, &today, &old));
                    if exact && let TableView::Complete(_) = view {
                        assert_eq!(view, &today, "{window}: {table:?} at hour {hour}: every cell as today's");
                    }
                    compared[usize::from(exact)] += 1;
                }
            }
            match read_through(&frames, 0, HOURS as i32 + 4, &tables) {
                Err(GameWindowError::Refused(why)) => assert!(why.contains("is not recorded on this branch"), "{why}"),
                other => panic!("{window}: an hour off the line is refused as today's gap, got {other:?}"),
            }
        }
    }
    assert!(compared[0] > 200 && compared[1] > 20 && with_rows > 100, "real tables compared: {compared:?}, with rows: {with_rows}");
}

#[test]
fn a_game_window_opened_at_an_hour_never_visited_asks_the_reader_once_and_then_reads_its_kept_frame() {
    use viewer_layer_core::test_support::dual::campaign;
    use viewer_playback_support::reader_frames::Frames;
    let tables = equipment_designer::REQUIRED_TABLES.iter().copied().filter(|table| viewer_layer_core::test_support::dual::state_tables().contains(table)).collect::<Vec<_>>();
    let written = campaign(331, &tables, 120);
    let frames = Frames::new(&written.reader, Default::default());
    let service = Service::default();
    let request = GameWindowRequest {
        source_id: "a campaign".into(),
        revision: "one".into(),
        branch_id: "0".into(),
        hour: 97,
        kind: "equipment designer".into(),
        target: serde_json::Value::Null,
        scale: 1.0,
        sub_view: None,
        scroll: BTreeMap::new(),
    };
    let admitted = service.capture_generation(&request.source_id);
    let first = service.frame_through(&frames, &request, admitted, 0, &tables).expect("hour 97 is read");
    assert_eq!(frames.asks(), 1, "the first picture costs one lookup and replays no hour");
    let again = service.frame_through(&frames, &request, admitted, 0, &tables).expect("hour 97 again");
    assert!(Arc::ptr_eq(&first, &again), "the window's kept frame is used again");
    assert_eq!(frames.asks(), 1);
    assert_eq!(first.hour, 97);
}
#[test]
fn each_game_window_composed_through_the_reader_asks_it_once_and_withdraws_its_interest_when_closed() {
    use viewer_layer_core::test_support::dual::{campaign, state_tables};
    use viewer_playback_support::reader_frames::Frames;
    let recorded = state_tables();
    let mut tables: Vec<TableId> = equipment_designer::REQUIRED_TABLES
        .iter()
        .chain(industrial_organisation::SubView::Traits.required_tables())
        .copied()
        .filter(|table| recorded.contains(table))
        .collect();
    tables.sort_unstable();
    tables.dedup();
    let written = campaign(341, &tables, 120);
    let fixture = SyntheticModFixture::create(SYNTHETIC_BUTTON_SHADER);
    let content = Arc::new(content_reader_layers::content::ResolvedContent { layers: fixture.layers.clone(), stats: Default::default(), changed: Vec::new(), notes: Vec::new() });
    let resolve = content_reader_layers::ResolveOptions { game_dir: fixture.root_dir.join("base"), user_dir: fixture.root_dir.join("user"), cache_dir: fixture.root_dir.join("cache") };
    let art = facts::Art::resolve(facts::Recorded { source_id: "a campaign", revision: "one", content, resolve, mods: &[], language: "english".to_owned() }, &[], &AtomicBool::new(false)).unwrap();
    let service = Service::default();
    let windows: [(&str, &dyn facts::Window, String); 2] = [
        ("equipment designer", &equipment_designer::DESIGNER, format!("{}7", equipment_designer::SUBJECT)),
        ("military industrial organisation", &industrial_organisation::ORGANISATION, format!("{}3", industrial_organisation::SUBJECT)),
    ];
    for (hour, (name, window, subject)) in [90, 60].into_iter().zip(windows) {
        let frames = Arc::new(Frames::new(&written.reader, Default::default()));
        let asked = facts::Asked { kind: name.to_owned(), subject, recording: "a campaign".to_owned(), revision: "one".to_owned(), branch: 0, hour };
        let facts = facts::Facts::new(asked, None, facts::Reads(Arc::clone(&frames)), Vec::new());
        let view = facts::View { scale: 1.0, ..facts::View::default() };
        let first = window.compose(&service, &art, &facts, &view, &AtomicBool::new(false));
        assert!(!matches!(first, Err(GameWindowError::Cancelled)), "{name}: the first picture is not left waiting");
        if let Err(why) = &first {
            assert!(!why.to_string().is_empty(), "{name}: a picture it cannot draw is refused by name");
        }
        assert_eq!(frames.asks(), 1, "{name}: the first picture asks the reader once and replays no hour");
        assert!(!written.reader.interest_held().is_empty(), "{name}: the open window's tables are its interest");
        let again = window.compose(&service, &art, &facts, &view, &AtomicBool::new(false));
        assert_eq!(again.is_ok(), first.is_ok(), "{name}: the same hour composes the same way");
        assert_eq!(frames.asks(), 1, "{name}: the same hour again reads the kept frame");
        drop(facts);
        drop(frames);
        assert!(written.reader.interest_held().is_empty(), "{name}: a closed window withdraws its interest");
    }
}

#[test]
fn the_event_window_draws_the_recorded_mod_stacks_own_layout_and_refuses_a_stack_without_one() {
    let fixture = SyntheticModFixture::create(SYNTHETIC_BUTTON_SHADER);
    let (base, mods) = (fixture.root_dir.join("base"), fixture.root_dir.join("mod"));
    fs::write(
        mods.join("interface/mod_event.gui"),
        br#"guiTypes = {
            containerWindowType = {
                name = "EventWindow"
                position = { x = 0 y = 0 }
                size = { width = 400 height = 300 }
                containerWindowType = {
                    name = "top_Window"
                    position = { x = 0 y = 0 }
                    size = { width = 400 height = 60 }
                    instantTextBoxType = { name = "Title" position = { x = 10 y = 10 } font = "fixture_font" maxWidth = 380 maxHeight = 30 text = "Title" }
                }
                containerWindowType = {
                    name = "midsection"
                    position = { x = 0 y = 60 }
                    size = { width = 400 height = 80 }
                    instantTextBoxType = { name = "Description" position = { x = 10 y = 0 } font = "fixture_font" maxWidth = 380 maxHeight = 200 text = "Text" }
                }
                containerWindowType = {
                    name = "bottom_Window"
                    position = { x = 0 y = 140 }
                    size = { width = 400 height = 160 }
                    iconType = { name = "event_picture" position = { x = 5 y = 5 } spriteType = "GFX_mod_plate" }
                    gridBoxType = { name = "options_grid" position = { x = 150 y = 0 } size = { width = 200 height = 30 } slotsize = { width = 200 height = 30 } max_slots_horizontal = 1 format = "UPPER_LEFT" }
                }
            }
            containerWindowType = {
                name = "event_option_entry"
                size = { width = 200 height = 30 }
                background = { name = "event_option_background" spriteType = "GFX_mod_plate" }
                instantTextBoxType = { name = "Name" position = { x = 5 y = 0 } font = "fixture_font" maxWidth = 190 maxHeight = 28 }
            }
        }"#,
    )
    .unwrap();
    fs::create_dir_all(mods.join("gfx/fonts")).unwrap();
    fs::write(mods.join("interface/mod_fonts.gfx"), br#"bitmapfonts = { bitmapfont = { name = "fixture_font" path = "gfx/fonts/fixture" } }"#).unwrap();
    fs::write(mods.join("gfx/fonts/fixture.tga"), make_tga_rgba8(2, 2, &[255; 16])).unwrap();
    fs::create_dir_all(mods.join("localisation/english")).unwrap();
    fs::write(mods.join("localisation/english/mod_event_l_english.yml"), "\u{feff}l_english:\n BUTTON_OK:0 \"Understood\"\n".as_bytes()).unwrap();
    fs::write(mods.join("gfx/fonts/fixture.fnt"), b"info face=\"fixture\" size=4
common lineHeight=4 base=3 scaleW=2 scaleH=2 pages=1
page id=0 file=\"fixture.tga\"
chars count=1
char id=65 x=0 y=0 width=1 height=1 xoffset=0 yoffset=0 xadvance=1 page=0 chnl=15
").unwrap();
    let modded = ResolvedLayers::from_folders(&[(&base, &[][..]), (&mods, &[][..])]).unwrap();
    let vanilla = ResolvedLayers::from_folders(&[(&base, &[][..])]).unwrap();
    let shown = event_window::Shown {
        news: false,
        offered: true,
        title: Ok("Front of Steel".to_owned()),
        description: Err("The window's description was not recorded".to_owned()),
        picture: Ok("GFX_mod_plate".to_owned()),
        stand_in: "GFX_mod_missing".to_owned(),
        options: vec![(Ok("Hold the line".to_owned()), false), (Ok("Fall back".to_owned()), true)],
        options_note: None,
        seen: Vec::new(),
    };
    let service = Service::default();
    let compose = |layers: &ResolvedLayers, shown: &event_window::Shown| {
        let content = Arc::new(content_reader_layers::content::ResolvedContent { layers: layers.clone(), stats: Default::default(), changed: Vec::new(), notes: Vec::new() });
        let resolve = content_reader_layers::ResolveOptions { game_dir: base.clone(), user_dir: fixture.root_dir.join("user"), cache_dir: fixture.root_dir.join("cache") };
        let art = facts::Art::resolve(facts::Recorded { source_id: "a campaign", revision: "one", content, resolve, mods: &[], language: "english".to_owned() }, &[], &AtomicBool::new(false)).unwrap();
        let asked = facts::Asked { kind: "event".to_owned(), subject: "event".to_owned(), recording: "a campaign".to_owned(), revision: "one".to_owned(), branch: 0, hour: 0 };
        let facts = facts::Facts::new(asked, None, shown.clone(), Vec::new());
        facts::Window::compose(&event_window::EVENT, &service, &art, &facts, &facts::View { scale: 1.0, ..facts::View::default() }, &AtomicBool::new(false))
    };
    let drawn = compose(&modded, &shown).expect("the mod's own event window composes");
    let said = |path: &str| drawn.text.iter().find(|text| text.path == path).map(|text| (text.value.clone(), text.missing.clone()));
    assert_eq!(said("top_Window/Title"), Some((Some("Front of Steel".to_owned()), None)));
    assert_eq!(said("midsection/Description"), Some((None, Some("The window's description was not recorded".to_owned()))), "a part the recording lacks is named, never guessed");
    assert_eq!(drawn.text.iter().filter(|text| text.path.starts_with("option:")).count(), 2, "every recorded option is laid into the mod's option grid");
    assert!(drawn.text.iter().any(|text| text.label == "Chosen option" && text.value.as_deref() == Some("Fall back")), "the chosen option is marked");
    assert_eq!(drawn.regions.iter().filter(|region| region.close && region.path.starts_with("option:")).count(), 2, "every option closes the window, as choosing one does in the game");
    let refused = compose(&vanilla, &shown).err().expect("a stack without an event window is refused");
    assert!(matches!(&refused, GameWindowError::Refused(_)) && refused.to_string().contains(event_window::COUNTRY_WINDOW), "{refused}");
    let unrecorded = event_window::Shown { options: Vec::new(), options_note: None, ..shown };
    let fallback = compose(&modded, &unrecorded).expect("an event with no recorded option composes");
    let closes: Vec<_> = fallback.regions.iter().filter(|region| region.close && region.path.starts_with("option:")).collect();
    assert_eq!(closes.len(), 1, "the game gives an event with no option its one fallback option button, which closes the window");
    assert!(fallback.text.iter().any(|text| text.path == "option:0" && text.value.as_deref() == Some("Understood")), "the fallback option reads BUTTON_OK through the recorded stack: {:?}", fallback.text);
    assert!(
        fallback.text.iter().any(|text| text.label == "Options" && text.missing.as_deref() == Some(event_window::NO_OPTIONS)),
        "that no option is recorded is still named"
    );
    assert!(
        fallback.regions.iter().any(|region| region.path.starts_with("option:0/") && region.tooltip.as_ref().is_some_and(|tip| tip.missing == [event_window::NO_OPTIONS])),
        "hovering the fallback option names why it stands in"
    );
}

#[test]
fn a_game_window_tooltip_keeps_the_games_screen_margins_on_the_whole_screen_not_its_window() {
    let tip = Tip { batch: Batch::default(), size: [100, 40] };
    let screen = [1000.0, 800.0];
    let margins = [10, 20, 30, 40];
    assert_eq!(tip.placed(screen, Some([200.0, 100.0]), [0.0; 4], margins), [221.0, 124.0], "a hovered tooltip sits at the game's pointer offset");
    assert_eq!(tip.placed(screen, Some([860.0, 100.0]), [0.0; 4], margins), [740.0, 124.0], "past the right margin it flips by its width and the game's gap");
    assert_eq!(tip.placed(screen, Some([-50.0, -30.0]), [0.0; 4], margins), [10.0, 20.0], "it never starts inside the left and top margins");
    assert_eq!(tip.placed(screen, None, [300.0, 710.0, 50.0, 20.0], margins), [300.0, 670.0], "a focused tooltip under its region lifts above it past the bottom margin");
    assert_eq!(tip.placed([2000.0, 1600.0], Some([860.0, 100.0]), [0.0; 4], margins), [881.0, 124.0], "on a larger screen the same pointer keeps the pointer offset");
}
