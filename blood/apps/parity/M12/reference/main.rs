mod late;
mod moves;
mod pace;
mod pictures;
mod sight;
mod tell;
mod views;

use content_reader_gui::{flags::FlagSet, gui::native::{self, resources, sprites::SpriteKind as Declared}};
use content_reader_layers::{self as layers, ResolvedLayers};
use content_reader_localisation::localisation::{self, Localisation};
use engine_executable::executable_tables;
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, fmt::Write as _, fs, io, path::Path, sync::Arc};
use tell::{Line, Teller, word};
use viewer_gpu::textures::GuiSource;
use viewer_native_gui::{
    gui_resources::GuiAssets,
    lazy_icons::{self, LazyTextures},
    native_flags::{self, FlagRecord, FlagSource},
    native_gui::{self, Assets, Geometry, InlineSource, Part, PartKind, Shading, SpriteKind, lifecycle::{Instance, Tick}, text_sprites::{Background, TextBake}},
    native_resources::GuiResources,
    native_shader::draw,
    sprites::Batch,
    text,
};

pub const VIEW: [i32; 2] = [1280, 720];

pub struct Dice(pub u64);
impl Dice {
    pub fn next(&mut self) -> u64 { self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407); self.0 >> 33 }
    pub fn below(&mut self, most: u64) -> u64 { self.next() % most }
    pub fn unit(&mut self) -> f32 { self.below(4096) as f32 / 4096.0 }
    pub fn between(&mut self, low: f32, high: f32) -> f32 { low + (high - low) * self.unit() }
}

pub struct Read { pub mounted: ResolvedLayers, pub layers: ResolvedLayers, pub registry: Arc<resources::Registry>, pub recorded: Option<Arc<resources::Registry>>, pub guis: native::Guis, pub texts: Localisation, pub language: String, pub size: [u32; 2], pub decode: content_reader_image::native::Decode }

fn read(game: &str, user: &str, cache: &str) -> io::Result<Read> {
    let options = layers::GatherOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache.into(), dlc_order: None };
    let mut layers = layers::gather(&options)?.layers;
    if let Ok(chosen) = std::env::var("M12_VISUAL") {
        use layers::content::visual;
        let choices: Vec<_> = chosen.split(',').map(|id| visual::Choice { id: id.into(), name: id.into() }).collect();
        let options = layers::ResolveOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache.into() };
        let plan = visual::apply(&mut layers, &options, &choices, &[], &false.into())?;
        if plan.order.len() != choices.len() { return Err(io::Error::other(format!("not shown: {}", plan.warnings.join(" ")))) }
    }
    let decode = content_reader_settings::settings::read_keys(Path::new(user))?.texture_decode();
    let size = shader_pipeline::artwork::map_size(&layers).map_err(io::Error::other)?;
    let shown = layers.presentation().clone();
    let registry = Arc::new(resources::Registry::load(&shown)?);
    let recorded = shown.without_overlays().filter(|_| std::env::var_os("M12_ALONE").is_none()).map(|own| resources::Registry::load(&own).map(Arc::new)).transpose()?;
    let guis = native::read_layers(&shown)?;
    let texts = localisation::read(&layers, "english")?;
    Ok(Read { mounted: layers, layers: shown, registry, recorded, guis, texts, language: "l_english".into(), size, decode })
}

pub fn digest(bytes: &[u8]) -> String { Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect() }

impl Read {
    pub fn names(&self) -> Vec<Vec<u8>> {
        let all: BTreeSet<Vec<u8>> = self.registry.files.iter().flat_map(|file| &file.1.sprites).map(|own| own.name.clone()).collect();
        all.into_iter().collect()
    }
    pub fn gui(&self) -> GuiResources {
        let gui = GuiResources::new(Arc::clone(&self.registry), self.language.as_bytes(), self.size, self.decode);
        match &self.recorded { Some(own) => gui.with_recorded_registry(Arc::clone(own)), None => gui }
    }
    pub fn load(&self, assets: &Assets) -> io::Result<(GuiResources, Vec<GuiSource>)> {
        let (mut gui, mut images) = (self.gui(), Vec::new());
        gui.load(&self.layers, assets, &mut images)?;
        // Letters are joined only once their shader is known.
        for effect in gui.effects() { effect.warm() }
        Ok((gui, images))
    }
    pub fn assets<'a>(&'a self, gui: &'a GuiResources) -> GuiAssets<'a> {
        GuiAssets { gui, guis: &self.guis, localisation: &self.texts, flags: None, physical_viewport: Some(VIEW), portrait_textures: None }
    }
}

/// Lays a window out as it stands at a time.
pub fn lay(root: &native::Element, assets: &GuiAssets<'_>, time: f32) -> Result<native_gui::Layout, String> {
    let mut own = Instance::construct(root, VIEW, assets)?;
    let _ = own.gui_show(root, root);
    own.settle_transitions();
    for step in [0.0, time] { own.tick(root, assets, Tick { time: 3.0 + step, dt: step.min(0.1) })? }
    match own.layout(root, assets, None) {
        Ok(Some(layout)) => Ok(layout),
        Ok(None) => Err("draws nothing".into()),
        Err(why) => Err(why.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")),
    }
}

/// The windows that are compared: every one of `step`, so that all have a turn with step 1.
pub fn windows(read: &Read, step: usize) -> Vec<&native::Element> {
    let mut names = BTreeSet::new();
    for path in read.layers.paths().unwrap().filter(|path| path.starts_with(b"interface/") && path.ends_with(b".gui")) { if let Ok(bytes) = read.layers.read_path(path) { for own in native::read_at(&bytes, VIEW).templates() { names.insert(own.name_bytes().to_vec()); } } }
    names.iter().filter_map(|name| read.guis.template(name)).filter(|own| own.container().is_some() || own.kind == native::Kind::Window).step_by(step).collect()
}

pub fn of_windows(read: &Read, roots: &[&native::Element]) -> Assets {
    let mut all = Assets::default();
    for root in roots { all.extend(native_gui::assets_in(root, &|name| read.guis.template(name), &read.texts)) }
    all
}

fn quads(read: &Read, part: &str, out: &mut Vec<String>) -> io::Result<()> {
    let (at, of) = part.split_once('/').unwrap();
    let (at, of): (usize, usize) = (at.parse().unwrap(), of.parse().unwrap());
    let roots: Vec<_> = windows(read, 1).into_iter().skip(at).step_by(of).collect();
    for roots in roots.chunks(60) {
        let (gui, images) = read.load(&of_windows(read, roots))?;
        let assets = read.assets(&gui);
        let teller = Teller { images: &images, shift: 0 };
        for root in roots {
            let time = 0.35 + (out.len() % 7) as f32 * 0.21;
            let layout = match lay(root, &assets, time) { Ok(layout) => layout, Err(why) => { eprintln!("{}: {why}", root.path); continue } };
            let origin = [(out.len() % 90) as i32 - 30, (out.len() % 41) as i32];
            one(&teller, &word(root.path.as_bytes()), origin, &layout.parts, &assets, out);
        }
    }
    Ok(())
}

pub fn one(teller: &Teller<'_>, name: &str, origin: [i32; 2], parts: &[Part], assets: &GuiAssets<'_>, out: &mut Vec<String>) {
    out.push(format!("window {name} {} {}", origin[0], origin[1]));
    out.extend(parts.iter().map(|part| teller.part(part)));
    out.push("drawn".into());
    let mut batch = Batch::default();
    batch.at_layer(viewer_native_gui::sprites::layer(3, 7, 2));
    for part in parts { if let Err(why) = draw::emit(part, origin, assets, &mut batch) { out.push(format!("refused {}", word(why.to_string().as_bytes()))) } }
    out.extend(teller.batch(&batch));
}

/// Parts of a sprite as a window would draw it, some turned, scaled, cut and tinted.
pub fn made_parts(name: &[u8], assets: &GuiAssets<'_>, dice: &mut Dice) -> Vec<Part> {
    let Some(info) = assets.gui.sprite(name) else { return Vec::new() };
    let Ok(effect) = info.effect.clone() else { return Vec::new() };
    let Some(asset) = effect.compiled else { return Vec::new() };
    let mut out = Vec::new();
    let extent = info.extent();
    let [w, h] = extent.map(|side| (side as f32).clamp(1.0, 700.0));
    let (x, y) = (dice.between(0.0, 500.0).trunc(), dice.between(0.0, 300.0).trunc());
    let geometry = |rotation: f32, local: [f32; 2]| Geometry { rect: [x, y, w, h], rotation, pivot: [x + w * 0.5, y + h * 0.5], local: [local[0], local[1], w, h] };
    let shading = |technique: &str, time: f32| Shading { compiled: Some(draw::Effect { asset: Arc::clone(&asset), technique: technique.into() }), fixture: None, since: 0.0, animation: time, time: time * 1.7, clocked: true };
    let part = |kind: PartKind, shading: Shading| Part { path: format!("made/{}", String::from_utf8_lossy(name)), child: None, background_index: None, kind, clip: None, color: [1.0; 4], shading, native: None };
    let techniques = ["Up", "Down", "Over", "Disable", "TextUp", "Color"];
    let technique = techniques[dice.below(6) as usize];
    let time = dice.between(0.0, 4.0);
    let step = 1.0 / info.frames.max(1) as f32;
    let uv = if info.vertical { [0.0, 0.0, 1.0, step] } else { [0.0, 0.0, step, 1.0] };
    match &info.kind {
        SpriteKind::Progress { size, colors, textured, .. } => {
            let g = Geometry { rect: [x, y, size[0] as f32, size[1] as f32], rotation: 0.0, pivot: [0.0; 2], local: [0.0, 0.0, size[0] as f32, size[1] as f32] };
            for technique in ["Color", "Texture", "Up"] { out.push(part(PartKind::Progress { sprite: name.to_vec(), geometry: g, uv: [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]], state: dice.unit(), colors: *colors, textured: *textured }, shading(technique, time))) }
        }
        SpriteKind::CircularProgress { size, rotation, .. } => for technique in ["CircularProgressBar", "Up", "Color"] {
            let own = PartKind::Fan { sprite: name.to_vec(), centre: [x + *size as f32 * 0.5, y + *size as f32 * 0.5], radius: [*size as f32 * 0.5; 2], rotation: *rotation, weights: [dice.below(101) as i32, 30] };
            out.push(part(own, shading(technique, time)));
        },
        SpriteKind::MaskedShield { mask, .. } => {
            let own = PartKind::MaskedFlag { sprite: name.to_vec(), flag: assets.gui.loaded_sheet(name).map_or(usize::MAX, |sheet| sheet.texture), flag_coords: [0.1, 0.2, 0.5, 0.6], rect: [x, y, mask[0] as f32, mask[1] as f32], native_origin: [x - 3.0, y + 9.0] };
            for technique in ["Up", "Over", "Down"] { out.push(part(own.clone(), shading(technique, time))) }
        }
        SpriteKind::CorneredTile { .. } | SpriteKind::Tile { .. } => for cornered in [true, false] {
            let quads = (0..5).map(|at| ([x + at as f32 * w, y, w, h * 0.5], [0.1 * at as f32, 0.0, 0.1 * at as f32 + 0.1, 0.5])).collect();
            let mut own = part(PartKind::Tiles { sprite: name.to_vec(), quads, native_origin: [x, y + h], cornered }, shading(technique, time));
            own.shading.clocked = dice.below(2) == 0;
            out.push(own);
        },
        _ => {
            let kind = PartKind::Sprite { sprite: name.to_vec(), geometry: geometry(if dice.below(3) == 0 { dice.between(-3.0, 3.0) } else { 0.0 }, [0.0, if dice.below(4) == 0 { 2.0 } else { 0.0 }]), uv, offsets: [dice.unit(), dice.unit(), dice.unit(), dice.unit()], masked: info.masked };
            out.push(part(kind, shading(technique, time)));
        }
    }
    if info.animated && let Some(records) = assets.gui.sprite_animations(name) {
        for count in 1..=records.len().min(2) {
            let records = records.iter().take(count).map(|own| native_gui::animation::AnimationDraw {
                mask: own.mask, texture: own.texture, typed: dice.below(2) == 0,
                constants: [[0.8, -0.6, 0.6, 0.8], [1.0, 1.0, w / own.texture_size[0].max(1) as f32, h / own.texture_size[1].max(1) as f32], [0.0, 0.0, own.data.texture_scale[0], own.data.texture_scale[1]], [dice.unit(), 1.0, own.data.kind as f32, own.data.blend_mode as f32], [1.0, 0.0, 0.0, 0.0]],
            }).collect();
            let own = native_gui::Animated { sprite: name.to_vec(), geometry: geometry(0.0, [0.0; 2]), uv, offsets: [0.0; 4], effect: String::new(), technique: ["Up", "Down", "Over", "Disable"][dice.below(4) as usize], records, masked: info.masked };
            out.push(part(PartKind::Animated(Box::new(own)), shading("Up", time)));
        }
    }
    for own in &mut out {
        if dice.below(4) == 0 { own.clip = Some([(x + 3.0) as i32, (y + 2.0) as i32, (x + w * 0.7) as i32, (y + h * 0.8) as i32]) }
        if dice.below(4) == 0 { own.color = [dice.unit(), dice.unit(), dice.unit(), dice.unit()] }
        if dice.below(5) == 0 { draw::transform(own, dice.between(0.4, 1.6), [dice.between(-20.0, 60.0), dice.between(-20.0, 60.0)]) }
    }
    out
}

/// Texts of a font: letters by hand, a picture between them, and one baked behind a sprite.
pub fn made_texts(font: &[u8], assets: &GuiAssets<'_>, icon: Option<&[u8]>, back: Option<&[u8]>, dice: &mut Dice) -> Vec<Part> {
    let Some(own) = assets.gui.font(font) else { return Vec::new() };
    let Ok(effect) = assets.gui.text_effect() else { return Vec::new() };
    let Some(asset) = effect.compiled else { return Vec::new() };
    let shading = Shading { compiled: Some(draw::Effect { asset, technique: "Text".into() }), fixture: None, since: 0.0, animation: 0.0, time: 0.0, clocked: false };
    let part = |kind: PartKind, shading: Shading| Part { path: format!("text/{}", String::from_utf8_lossy(font)), child: None, background_index: None, kind, clip: None, color: [1.0; 4], shading, native: None };
    let mut out = Vec::new();
    let glyphs = |dice: &mut Dice, at: [f32; 2]| {
        let mut pen = at;
        let mut glyphs = Vec::new();
        for ch in "Hearts of Iron 1936, Ägypten & Łódź".chars() {
            let Some(quad) = own.quad(ch) else { continue };
            glyphs.push(native_gui::DrawnGlyph { ch, at: pen, color: [dice.unit(), dice.unit(), dice.unit(), 1.0], texture: quad.page.texture, size: quad.size, uv: quad.uv });
            pen[0] += quad.size[0] as f32 + 1.0;
        }
        glyphs
    };
    let at = [dice.between(5.0, 400.0).trunc(), dice.between(5.0, 500.0).trunc()];
    for technique in ["Text", "TextDown", "Up"] {
        let mut shading = shading.clone();
        shading.compiled.as_mut().unwrap().technique = technique.into();
        out.push(part(PartKind::Text { font: font.to_vec(), glyphs: glyphs(dice, at), scale: 1.0, modulate: [1.0, 1.0, 1.0, 0.8], border_color: own.facts.border_color, projection: [1.0; 2], font_viewport: (dice.below(3) == 0).then_some([1280, 700]) }, shading));
    }
    if let Some(icon) = icon && let Some(info) = assets.gui.sprite(icon) {
        let size = info.texture.map(|side| side as f32);
        out.push(part(PartKind::Inline { source: InlineSource::Sprite(icon.to_vec()), rect: [at[0], at[1] + 30.0, size[0], size[1]], uv: [0.0, 0.0, 1.0, 1.0], modulate: [1.0, 0.7, 1.0, 1.0], projection: [1.0; 2], font_viewport: None }, shading.clone()));
        let bake = TextBake {
            size: [200, 40], background: back.map(|name| Background { source: InlineSource::Sprite(name.to_vec()), quads: vec![([0.0, 0.0, 100.0, 40.0], [0.0, 0.0, 0.5, 1.0]), ([100.0, 0.0, 100.0, 40.0], [0.5, 0.0, 1.0, 1.0])] }),
            glyphs: glyphs(dice, [4.0, 6.0]), border_color: own.facts.border_color, inline: vec![(InlineSource::Sprite(icon.to_vec()), [150.0, 4.0, 20.0, 20.0], [0.0, 0.0, 1.0, 1.0])], frame_ends: { let count = glyphs(dice, [0.0; 2]).len(); vec![[count.min(4), 0], [count, 1]] }, shading: shading.clone(),
        };
        if let Some(sprite) = back && let Ok(effect) = assets.effect_of(sprite) {
            let g = Geometry { rect: [at[0], at[1] + 60.0, 200.0, 40.0], rotation: 0.0, pivot: [0.0; 2], local: [0.0, 0.0, 200.0, 40.0] };
            let mut own = shading.clone();
            own.compiled = Some(draw::Effect { asset: effect, technique: "Up".into() });
            own.clocked = true;
            out.push(part(PartKind::TextSprite { sprite: sprite.to_vec(), bake: Box::new(bake), geometry: g, uv: [0.0, 0.0, 1.0, 1.0], offsets: [0.0; 4] }, own));
        }
    }
    out
}

trait EffectOf { fn effect_of(&self, sprite: &[u8]) -> Result<Arc<shader_pipeline::library::Effect>, String>; }
impl EffectOf for GuiAssets<'_> { fn effect_of(&self, sprite: &[u8]) -> Result<Arc<shader_pipeline::library::Effect>, String> { self.gui.sprite(sprite).ok_or("none")?.effect?.compiled.ok_or_else(|| "none".into()) } }

/// The names of the made-up mods of compare.py.
fn own_name(name: &[u8]) -> bool { name.starts_with(b"GFX_m12_") }

/// Of every kind all sprites, or an even choice of them when there are many.
pub fn chosen(read: &Read, most: usize) -> Vec<Vec<u8>> {
    let mut kinds: BTreeMap<String, Vec<Vec<u8>>> = BTreeMap::new();
    for name in read.names() {
        let Some(facts) = read.registry.sprite(&name) else { continue };
        let mut kind = facts.kind.keyword().to_owned();
        if let Some(plain) = facts.kind.plain() { write!(kind, " {} {} {} {}", !plain.masking_texture.is_empty(), !plain.animations.is_empty() && !plain.legacy_lazy_load, plain.frame_direction_y(), String::from_utf8_lossy(plain.effect())).unwrap() }
        kinds.entry(kind).or_default().push(name.to_vec());
    }
    kinds.into_values().flat_map(|names| { let step = names.len().div_ceil(most); names.into_iter().enumerate().filter(move |(at, name)| at % step == 0 || own_name(name)).map(|own| own.1) }).collect()
}

fn made(read: &Read, out: &mut Vec<String>) -> io::Result<()> {
    let names = chosen(read, 40);
    let mut assets = Assets::default();
    assets.sprites.extend(names.iter().cloned());
    let fonts: Vec<Vec<u8>> = read.registry.fonts.fonts().iter().map(|font| font.facts.name.clone()).collect();
    assets.fonts.extend(fonts.iter().cloned());
    let (gui, images) = read.load(&assets)?;
    let own = read.assets(&gui);
    let teller = Teller { images: &images, shift: 0 };
    let mut dice = Dice(42);
    for name in &names {
        let parts = made_parts(name, &own, &mut dice);
        one(&teller, &word(name), [dice.below(9) as i32, -(dice.below(9) as i32)], &parts, &own, out);
    }
    let plain: Vec<_> = names.iter().filter(|name| matches!(read.registry.sprite(name).map(|own| &own.kind), Some(Declared::Plain(_)))).collect();
    for font in &fonts {
        let (icon, back) = (plain[dice.below(plain.len() as u64) as usize], plain[dice.below(plain.len() as u64) as usize]);
        let parts = made_texts(font, &own, Some(icon), Some(back), &mut dice);
        one(&teller, &word(font), [0, 0], &parts, &own, out);
    }
    Ok(())
}

fn info(read: &Read, part: &str, out: &mut Vec<String>) -> io::Result<()> {
    let (at, of) = part.split_once('/').unwrap();
    let names: Vec<Vec<u8>> = { let (at, of): (usize, usize) = (at.parse().unwrap(), of.parse().unwrap()); read.names().into_iter().enumerate().filter(|(place, name)| place % of == at || own_name(name)).map(|own| own.1).collect() };
    for names in names.chunks(400) {
        let mut assets = Assets::default();
        assets.sprites.extend(names.iter().cloned());
        let (gui, images) = read.load(&assets)?;
        let teller = Teller { images: &images, shift: 0 };
        for name in names {
            let mut line = Line::new("sprite");
            line.w(name);
            let Some(own) = gui.sprite(name) else { line.raw("none"); out.push(line.0); continue };
            line.i(&own.texture); line.i(&[own.frames]); line.b(own.vertical); line.b(own.masked); line.b(own.animated); line.w(format!("{:?}", own.kind).split(' ').next().unwrap());
            match &own.kind {
                SpriteKind::Progress { size, steps, colors, horizontal, textured } => { line.i(size); line.i(&[*steps]); line.f(colors.as_flattened()); line.b(*horizontal); line.b(*textured) }
                SpriteKind::CorneredTile { size, border, tiling_center, looping, rate } => { line.i(size); line.i(border); line.b(*tiling_center); line.b(*looping); line.f(&[rate.unwrap_or(-1.0)]) }
                SpriteKind::Tile { size } | SpriteKind::LineChart { size } => line.i(size),
                SpriteKind::FrameAnimated { seconds_per_frame, looping, play_on_show, pause } => { line.f(&[*seconds_per_frame, *pause]); line.b(*looping); line.b(*play_on_show) }
                SpriteKind::MaskedShield { mask, small } => { line.i(mask); line.b(*small) }
                SpriteKind::PieChart { size } => line.i(&[size.unwrap_or(-1)]),
                SpriteKind::CircularProgress { size, rotation, amount } => { line.i(&[*size]); line.f(&[*rotation, *amount]) }
                SpriteKind::Text { textured } => line.b(*textured),
                SpriteKind::Plain | SpriteKind::Resizeable => {}
            }
            line.f(&own.anchor);
            match &own.effect { Ok(effect) => { line.raw("e"); line.w(&effect.file); line.b(effect.compiled.is_some()) } Err(why) => { line.raw("f"); line.w(why) } }
            line.raw(&format!("{:?}", own.hit));
            match &own.missing { Some(why) => { line.raw("m"); line.w(why) } None => line.raw("-") }
            line.n(own.refusals.len()); for (kind, why) in &own.refusals { line.w(kind.name()); line.w(why) }
            match gui.sprite_alpha(name).filter(|_| own.hit == native_gui::Hit::Alpha) { Some(mask) => { line.i(&[mask.width]); line.raw(&digest(&mask.transparent)) } None => line.raw("-") }
            use viewer_native_gui::native_gui::Sheets as _;
            for sheet in [gui.sheet(name), gui.mask(name), gui.masking(name)] { match sheet { Some(sheet) => { teller.pic(&mut line, sheet.texture); line.n(sheet.frames as usize); line.n(sheet.size[0] as usize); line.n(sheet.size[1] as usize) } None => line.raw("-") } }
            for record in gui.sprite_animations(name).unwrap_or_default() { teller.pic(&mut line, record.mask); teller.pic(&mut line, record.texture); line.i(&record.texture_size) }
            out.push(line.0);
        }
        for (name, why) in gui.missing_textures() { out.push(format!("missing {} {}", word(name.as_bytes()), word(why.as_bytes()))) }
        if let Some(note) = gui.uncovered_note("info") { out.push(format!("note {}", word(note.as_bytes()))) }
    }
    if at == "0" {
        let mut assets = Assets::default();
        assets.fonts.extend(read.registry.fonts.fonts().iter().map(|font| font.facts.name.clone()));
        assets.fonts.insert(b"no_such_font".to_vec());
        assets.textures.extend([b"gfx/interface/no_such.dds".to_vec(), b"gfx/interface/tooltip_bg.dds".to_vec(), Vec::new()]);
        let (gui, images) = read.load(&assets)?;
        let teller = Teller { images: &images, shift: 0 };
        for name in &assets.fonts {
            let mut line = Line::new("font");
            line.w(name);
            if let Some(font) = gui.font(name) {
                line.w(&font.facts.name); line.n(font.glyphs.glyphs.len()); line.i(&[font.glyphs.line_height.unwrap_or(-1), font.glyphs.base.unwrap_or(-1)]);
                for page in &font.pages { match page { Some(page) => { teller.pic(&mut line, page.texture); line.i(&page.size) } None => line.raw("-") } }
                line.n(font.refusals.len()); for (kind, why) in &font.refusals { line.w(kind.name()); line.w(why) }
                for ch in ['A', 'ź', '€', '\u{4e00}'] { match font.quad(ch) { Some(quad) => { line.i(&quad.size); line.f(&quad.uv); match quad.null_page { Some(page) => line.w(page), None => line.raw("-") } } None => line.raw("none") } }
            }
            out.push(line.0);
        }
        for name in &assets.textures { out.push(format!("texture {} {}", word(name), match gui.texture_file(name) { Some(native_gui::TextureFile::Loaded(own)) => format!("{:?}", own.size), Some(native_gui::TextureFile::Failed(why)) => format!("failed {}", word(why.as_bytes())), Some(native_gui::TextureFile::Refused(kind, why)) => format!("{} {}", kind.name(), word(why.as_bytes())), None => "none".into() })) }
        for (name, why) in gui.missing_textures() { out.push(format!("missing {} {}", word(name.as_bytes()), word(why.as_bytes()))) }
        for warning in gui.loaded_font_warnings(&assets.fonts) { out.push(format!("warning {}", word(warning.as_bytes()))) }
    }
    Ok(())
}

fn texts(read: &Read, out: &mut Vec<String>) -> io::Result<()> {
    let interface = viewer_native_gui::sprites::Interface::load(&read.layers, read.decode)?;
    let mut samples: Vec<String> = ["", "Berlin", "A\u{11}RB\u{11}!C", "\u{11}G12\u{11}R34\u{11}!5\u{11}!6", "Paris – Süd—Ost", "\u{11}", "\u{12}GERx", "a\u{13}GFX_x y", "日本 1", "\u{2039}not recorded\u{203a} 5", "Wide Wide Wide Wide Wide Wide", "one\ntwo", "AVAVA To Te"].map(str::to_owned).to_vec();
    let mut dice = Dice(7);
    let mut keys = Vec::new();
    read.texts.for_each_uncached(|_, value| if value.len() < 60 { keys.push(value.to_owned()) });
    keys.sort();
    for _ in 0..400 { samples.push(keys[dice.below(keys.len() as u64) as usize].clone()) }
    let names: Vec<String> = read.registry.fonts.fonts().iter().map(|font| String::from_utf8_lossy(&font.facts.name).into_owned()).collect();
    for name in names.iter().map(String::as_str).chain(["no_such_font"]) {
        let mut images = Vec::new();
        let font = match text::load(&read.layers, &interface, name, "english", &mut images) { Ok(font) => font, Err(why) => { out.push(format!("font {} refused {}", word(name.as_bytes()), word(why.to_string().as_bytes()))); continue } };
        let teller = Teller { images: &images, shift: 0 };
        let mut line = Line::new("font");
        line.w(name); line.w(font.summary()); line.f(&font.color()); for own in &font.logged { line.w(own) }
        out.push(line.0);
        for (at, sample) in samples.iter().enumerate() {
            let width = [None, Some(40.0), Some(97.5), Some(200.0), Some(0.0)][at % 5];
            let align = [text::Align::Left, text::Align::Centre, text::Align::Right][at % 3];
            let glyphs = text::layout_truncated(&font, sample, [10.25, 20.5], align, width, at % 4 != 0, [0.2, 0.4, 0.6, 0.8]);
            let mut line = Line::new("text");
            line.w(sample); line.f(&[width.unwrap_or(-1.0)]); line.n(at % 3); line.b(at % 4 != 0); line.f(&[text::measure(&font, sample)]); line.n(glyphs.len());
            for own in glyphs { teller.pic(&mut line, own.page); line.f(&own.rect); line.f(&own.uv); line.f(&own.color) }
            out.push(line.0);
        }
    }
    for sample in &samples {
        let mut line = Line::new("runs");
        line.w(sample); line.w(text::strip_markup(sample)); match text::unsupported_control(sample) { Some(why) => line.w(why), None => line.raw("-") }
        for own in text::color_runs(sample, |code| (code != 'x').then_some([0.5, 0.25, u32::from(code) as f32 / 255.0, 1.0])) { line.n(u32::from(own.ch) as usize); match own.color { Some(color) => line.f(&color), None => line.raw("-") } line.b(own.reset_kerning) }
        out.push(line.0);
    }
    for (counter, arrow) in [(Some("hoi_18mbs"), Some("hoi_20b")), (None, None), (Some("no_such"), Some("tahoma_60"))] {
        let (mut images, mut warnings) = (Vec::new(), Vec::new());
        match text::Fonts::load(&read.layers, &interface, "english", &text::DeclaredFonts { counter, arrow }, &mut images, &mut warnings) {
            Ok(fonts) => { for own in fonts.summary() { out.push(format!("fonts {}", word(own.as_bytes()))) } out.push(format!("arrow {}", fonts.arrow().map_or("-".into(), |font| word(font.name.as_bytes())))) }
            Err(why) => out.push(format!("fonts refused {}", word(why.to_string().as_bytes()))),
        }
        for own in warnings { out.push(format!("warning {}", word(own.as_bytes()))) }
    }
    Ok(())
}

struct Countries(Arc<lazy_icons::LazyFlags>, Arc<lazy_icons::LazyFlags>);
const TAGS: [&str; 6] = ["GER", "USA", "SOV", "ZZZ", "ENG", "JAP"];
impl FlagSource for Countries {
    fn tag_slot(&self, tag: &[u8]) -> Result<Option<u32>, String> {
        let tag = std::str::from_utf8(tag).unwrap();
        TAGS.iter().position(|own| *own == tag && tag != "USA").map(|at| Some(at as u32)).ok_or_else(|| format!("tag {tag} has no recorded country: whether the country database holds it, and its slot, are not recorded"))
    }
    fn first_tag_slot(&self) -> Result<u32, String> { unreachable!() }
    fn atlas_len(&self, _: bool) -> Result<i32, String> { Ok(TAGS.len() as i32) }
    fn atlas_record(&self, small: bool, index: i32) -> Result<FlagRecord, String> {
        let atlas = if small { &self.0 } else { &self.1 };
        if index == 1 { return Err("country slot 1's tag is not recorded, so its flag record is unknown".into()) }
        Ok(match atlas.acquire(&[&format!("{}_FASCISM", TAGS[index as usize]), TAGS[index as usize]]) {
            Some((texture, [u0, v0, u1, v1])) => FlagRecord::Cell { coords: [u0, v0, u1 - u0, v1 - v0], page: Some(native_gui::Texture { texture, uv: [0.0, 0.0, 1.0, 1.0], size: atlas.cell_size().map(|side| side as i32) }) },
            None if index == 4 => return Err("nobody rules there".into()),
            None => FlagRecord::Invalid,
        })
    }
}

fn flags(read: &Read, out: &mut Vec<String>) -> io::Result<()> {
    let rules = content_reader_defines::defines::for_layers(&read.layers)?;
    let shared = Arc::new(read.layers.clone());
    let lazy = LazyTextures::new();
    lazy.set_background(false);
    let mut sets = Vec::new();
    let of = |stack: &ResolvedLayers| stack.read(viewer_counter_kit::MEDIUM_FLAG_OVERLAY).ok().and_then(|bytes| content_reader_gui::flags::decode(&bytes, FlagSet::Medium.cell(&rules).ok()?));
    let overlay = of(&read.layers).or_else(|| of(&read.layers.without_overlays()?));
    out.push(format!("overlay {}", overlay.is_some()));
    for set in [FlagSet::Small, FlagSet::Medium, FlagSet::Normal] {
        let frame = overlay.clone().filter(|_| matches!(set, FlagSet::Medium));
        let own = lazy_icons::flag_set(&shared, set, set.cell(&rules)?, move |image| if let Some(frame) = &frame { viewer_counter_kit::blend_flag_overlay(&mut image.pixels, &frame.pixels) }, &lazy)?;
        out.push(format!("set {:?} {} {:?}", set, own.len(), own.cell_size()));
        let keys: Vec<String> = read.layers.art_paths().filter_map(|path| { let path = std::str::from_utf8(path).ok()?.to_ascii_lowercase(); let name = path.strip_prefix(set.directory())?.strip_suffix(".tga")?.to_owned(); (!name.contains('/')).then_some(name) }).collect();
        let mut dice = Dice(set as u64 + 3);
        let mut asked: Vec<String> = ["GER", "SOV_COMMUNISM", "GER_FASCISM", "NOPE", "USA_DEMOCRATIC", "ENG", ""].map(str::to_owned).to_vec();
        for _ in 0..1200 { asked.push(keys[dice.below(keys.len() as u64) as usize].to_uppercase()) }
        for (at, key) in asked.iter().enumerate() {
            let before = own.contains(key);
            let cell = own.acquire(&[key.as_str(), "GER"]);
            let mut line = Line::new("flag");
            line.w(key); line.b(before); line.b(own.contains(key));
            match cell { Some((texture, uv)) => { line.w(own.key_at(texture, uv).unwrap_or_default()); line.f(&uv) } None => line.raw("-") }
            line.n(own.loaded()); line.n(own.rejected());
            let text: Vec<char> = format!("{key}{}", if at % 2 == 0 { "_x" } else { "" }).chars().collect();
            match own.key_prefix(&text) { Some(length) => line.n(length), None => line.raw("-") }
            out.push(line.0);
        }
        sets.push(own);
    }
    for key in ["eng", "Eng_Fascism", "nope"] { out.push(format!("case {key} {}", sets.iter().map(|own| own.contains(key).to_string()).collect::<Vec<_>>().join(" "))) }
    for (id, page) in lazy.snapshot() { let _ = id; out.push(format!("page {}x{} {}", page.texture.width, page.texture.height, digest(&page.texture.base().data[..]))) }
    let countries = Countries(Arc::clone(&sets[0]), Arc::clone(&sets[2]));
    for tag in ["GER", "GER\0x", "US", "USA", "ZZZ", "XXX", "SOV", "JAP_DEMOCRATIC"] {
        lazy.settle();
        let _ = native_flags::text_flag(&countries, tag);
        lazy.settle();
        out.push(format!("text {} {:?}", word(tag.as_bytes()), native_flags::text_flag(&countries, tag).map(|own| own.map(|own| (own.uv.map(f32::to_bits), own.size)))));
        out.push(format!("resolved {} {:?}", word(tag.as_bytes()), native_flags::resolved_text_flag(&sets[0], tag.as_bytes()).map(|own| own.map(|own| (own.uv.map(f32::to_bits), own.size)))));
    }
    for index in [-1, 0, 1, 2, 3, 4, 5, 6, 90] { let _ = native_flags::shield_flag(&countries, false, index); lazy.settle(); out.push(format!("shield {index} {:?}", native_flags::shield_flag(&countries, false, index).map(|own| own.map(|(own, coords)| (own.size, coords.map(f32::to_bits)))))) }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let tables = executable_tables::installed(Path::new(&args[1])).unwrap().tables;
    let mut out = Vec::new();
    std::thread::scope(|scope| {
        std::thread::Builder::new().stack_size(1 << 28).spawn_scoped(scope, || executable_tables::scope(Some(tables), || {
            let done = read(&args[1], &args[2], &args[3]).and_then(|read| match args[0].as_str() {
                "moves" => moves::moves(&read, &mut out),
                "views" => views::run(&read, &mut out),
                "sight" => { sight::sight(&mut out); Ok(()) }
                "pace" => pace::pace(&read, args.get(5).is_some_and(|own| own == "card"), &mut out),
                "quads" => quads(&read, &args[5], &mut out),
                "made" => made(&read, &mut out),
                "info" => info(&read, &args[5], &mut out),
                "texts" => texts(&read, &mut out),
                "late" => late::late(&read, &mut out),
                "opened" => late::opened(&read, &mut out),
                "flags" => flags(&read, &mut out),
                "pictures" => pictures::pictures(&read, &args[5], args.get(6).map(String::as_str), &mut out),
                other => Err(io::Error::other(format!("what is {other}"))),
            });
            if let Err(why) = done { out.push(format!("refused {why}")) }
        })).unwrap().join().unwrap();
    });
    fs::write(&args[4], out.join("\n") + "\n").unwrap();
}
