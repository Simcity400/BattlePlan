use crate::dump::Effects;
use content_reader_gui::gui::native::Element;
use content_reader_localisation::localisation::Localisation;
use std::{borrow::Cow, collections::BTreeSet};
use viewer_native_gui::{
    gui_resources::GuiAssets,
    native_effects::{Effect, Settles},
    native_gui::{AlphaMask, AnimationRecord, Assets, Hit, RefusalKind, Resources, SpriteInfo, SpriteKind, Texture, TextureFile},
    native_text::Font,
};

pub const TECHNIQUES: [&str; 13] = ["Up", "Down", "Over", "Disable", "Text", "TextUp", "TextDown", "TextOver", "TextDisable", "Color", "Texture", "CircularProgressBar", "linechart"];
pub const EFFECTS: [&str; 3] = ["gfx/FX/text.lua", viewer_native_gui::native_resources::SHIELD_OVERLAY_EFFECT, "gfx/FX/buttonstate.lua"];

pub struct Told<'a> { pub gui: GuiAssets<'a>, pub physical: [i32; 2] }

fn flag(key: &[u8]) -> Result<Option<Texture>, String> {
    let sum: usize = key.iter().map(|&byte| byte as usize).sum();
    match key.first() {
        Some(b'Z') => Err(format!("nobody knows the flag {}", String::from_utf8_lossy(key))),
        Some(b'N') | None => Ok(None),
        _ => Ok(Some(Texture { texture: 1_000_000 + sum, uv: [0.0, 0.25, 0.5, 0.75], size: [82, 52] })),
    }
}

impl Resources for Told<'_> {
    fn physical_viewport(&self) -> Option<[i32; 2]> { Some(self.physical) }
    fn sprite(&self, name: &[u8]) -> Option<SpriteInfo> { self.gui.sprite(name) }
    fn sprite_info(&self, name: &[u8]) -> Option<Cow<'_, SpriteInfo>> { self.gui.sprite_info(name) }
    fn sprite_alpha(&self, name: &[u8]) -> Option<AlphaMask> { self.gui.sprite_alpha(name) }
    fn unloaded_sprite(&self, name: &[u8]) -> bool { self.gui.unloaded_sprite(name) }
    fn font(&self, name: &[u8]) -> Option<&Font> { self.gui.font(name) }
    fn localisation(&self) -> &Localisation { self.gui.localisation() }
    fn text_colors(&self) -> &content_reader_gui::gui::native::fonts::TextColors { self.gui.text_colors() }
    fn text_effect(&self) -> Result<Effect, String> { self.gui.text_effect() }
    fn effect(&self, file: &str) -> Result<Effect, String> { self.gui.effect(file) }
    fn shield_flag(&self, small: bool, index: i32) -> Result<Option<(Texture, [f32; 4])>, String> {
        match index {
            ..0 => Err(format!("nobody knows the shield {index}")),
            7 => Ok(None),
            _ => Ok(Some((Texture { texture: 2_000_000 + index as usize + usize::from(small) * 1000, uv: [0.0; 4], size: [40, 40] }, [index as f32, 2.5, 41.0, 26.0]))),
        }
    }
    fn text_flag(&self, tag: &str) -> Result<Option<Texture>, String> { flag(tag.as_bytes()) }
    fn resolved_text_flag(&self, key: &[u8]) -> Result<Option<Texture>, String> { flag(key) }
    fn resolved_text_flag_key(&self, text: &[char]) -> Option<usize> { let length = text.iter().take_while(|own| own.is_ascii_uppercase() || **own == '_').count(); (length >= 3).then_some(length) }
    fn gui_type(&self, name: &[u8]) -> Option<&Element> { self.gui.gui_type(name) }
    fn session_text_sprite(&self, name: &[u8]) -> bool { self.gui.session_text_sprite(name) }
    fn texture_file(&self, path: &[u8]) -> Option<TextureFile> { self.gui.texture_file(path) }
    fn sprite_animations(&self, sprite: &[u8]) -> Option<Vec<AnimationRecord>> { self.gui.sprite_animations(sprite) }
}

#[derive(Default)]
pub struct Bytes(pub Vec<u8>);
impl Bytes {
    pub fn u8(&mut self, value: u8) { self.0.push(value) }
    pub fn b(&mut self, value: bool) { self.0.push(u8::from(value)) }
    pub fn u32(&mut self, value: u32) { self.0.extend(value.to_le_bytes()) }
    pub fn n(&mut self, value: usize) { self.u32(u32::try_from(value).unwrap()) }
    pub fn picture(&mut self, value: usize) { self.u32(value as u32) }
    pub fn i(&mut self, values: &[i32]) { for value in values { self.u32(*value as u32) } }
    pub fn f(&mut self, values: &[f32]) { for value in values { self.u32(value.to_bits()) } }
    pub fn t(&mut self, text: impl AsRef<[u8]>) { let text = text.as_ref(); self.n(text.len()); self.0.extend(text) }
    pub fn o<T>(&mut self, value: Option<T>, put: impl FnOnce(&mut Self, T)) { self.b(value.is_some()); if let Some(value) = value { put(self, value) } }
    fn kind(&mut self, kind: RefusalKind) { self.u8(match kind { RefusalKind::Reader => 0, RefusalKind::UndefinedRead => 1, RefusalKind::NullRead => 2, RefusalKind::TypeConfusion => 3, RefusalKind::DivideByZero => 4, RefusalKind::Hang => 5, RefusalKind::MissingInput => 6, RefusalKind::CustomEffect => 7, RefusalKind::MissingResource => 8, RefusalKind::NoParent => 9 }) }
    fn effect(&mut self, effects: &mut Effects, own: &Result<Effect, String>) {
        match own {
            Ok(own) => { self.b(true); match &own.compiled { Some(program) => { let at = effects.number(&own.file, program); self.n(at) } None => self.u32(u32::MAX) } }
            Err(why) => { self.b(false); self.t(why) }
        }
    }
    fn info(&mut self, effects: &mut Effects, own: &SpriteInfo) {
        self.i(&own.texture); self.i(&[own.frames]); self.b(own.vertical); self.b(own.masked); self.b(own.animated);
        match &own.kind {
            SpriteKind::Plain => self.u8(0),
            SpriteKind::Progress { size, steps, colors, horizontal, textured } => { self.u8(1); self.i(size); self.i(&[*steps]); self.f(colors.as_flattened()); self.b(*horizontal); self.b(*textured) }
            SpriteKind::CorneredTile { size, border, tiling_center, looping, rate } => { self.u8(2); self.i(size); self.i(border); self.b(*tiling_center); self.b(*looping); self.o(*rate, |b, own| b.f(&[own])) }
            SpriteKind::Tile { size } => { self.u8(3); self.i(size) }
            SpriteKind::Resizeable => self.u8(4),
            SpriteKind::FrameAnimated { seconds_per_frame, looping, play_on_show, pause } => { self.u8(5); self.f(&[*seconds_per_frame]); self.b(*looping); self.b(*play_on_show); self.f(&[*pause]) }
            SpriteKind::MaskedShield { mask, small } => { self.u8(6); self.i(mask); self.b(*small) }
            SpriteKind::PieChart { size } => { self.u8(7); self.o(*size, |b, own| b.i(&[own])) }
            SpriteKind::LineChart { size } => { self.u8(8); self.i(size) }
            SpriteKind::CircularProgress { size, rotation, amount } => { self.u8(9); self.i(&[*size]); self.f(&[*rotation, *amount]) }
            SpriteKind::Text { textured } => { self.u8(10); self.b(*textured) }
        }
        self.f(&own.anchor);
        self.effect(effects, &own.effect);
        self.u8(match own.hit { Hit::Frame => 0, Hit::Through => 1, Hit::Alpha => 2 });
        self.o(own.missing.as_ref(), |b, own| b.t(own));
        self.n(own.refusals.len());
        for (kind, why) in &own.refusals { self.kind(*kind); self.t(why) }
    }
    fn font(&mut self, own: &Font) {
        let facts = &own.facts;
        self.t(&facts.name); self.u32(facts.color); self.u32(facts.border_color); self.b(facts.icons_add_height); self.f(&[facts.icon_scale]);
        self.n(facts.text_colors.len()); for (key, color) in &facts.text_colors { self.u8(*key); self.f(color) }
        self.i(&facts.offsets); for side in facts.viewport { self.o(side, |b, own| b.i(&[own])) } self.f(&facts.aux_color);
        let glyphs = &own.glyphs;
        self.o(glyphs.line_height, |b, own| b.i(&[own])); self.o(glyphs.base, |b, own| b.i(&[own]));
        self.n(glyphs.pages.len()); for name in &glyphs.pages { self.t(name) }
        self.n(glyphs.glyphs.len());
        for (letter, own) in &glyphs.glyphs { self.u32(*letter); self.u32(own.page); self.i(&[own.x, own.y, own.width, own.height, own.xoffset, own.yoffset, own.xadvance]); self.n(own.kernings.len()); for (next, amount) in &own.kernings { self.u32(*next); self.i(&[*amount]) } }
        self.n(own.pages.len()); for page in &own.pages { self.o(page.as_ref(), |b, own| { b.picture(own.texture); b.i(&own.size) }) }
        self.n(own.refusals.len()); for (kind, why) in &own.refusals { self.kind(*kind); self.t(why) }
    }
    pub fn pictures(&mut self, told: &Told<'_>, assets: &Assets, declared: &[Vec<u8>], effects: &mut Effects) {
        let names: BTreeSet<&Vec<u8>> = assets.sprites.iter().chain(declared).collect();
        self.n(names.len());
        for name in names {
            self.t(name);
            let info = told.sprite(name);
            self.b(info.is_some());
            let Some(info) = info else { assert!(told.unloaded_sprite(name) || assets.sprites.contains(name)); self.b(told.unloaded_sprite(name)); continue };
            self.info(effects, &info);
            self.o(told.sprite_alpha(name), |b, own| { b.i(&[own.width]); b.n(own.transparent.len()); let mut run = (0u8, 0u32); for &texel in &own.transparent[..] { let texel = u8::from(texel != 0); if texel == run.0 { run.1 += 1 } else { b.u32(run.1); run = (texel, 1) } } b.u32(run.1) });
            let records = told.sprite_animations(name).unwrap_or_default();
            self.n(records.len());
            for own in records {
                let data = &own.data;
                self.t(&data.mask_file); self.t(&data.texture_file); self.f(&[data.rotation]); self.b(data.looping); self.f(&[data.time, data.delay]); self.f(&data.texture_scale); self.f(&data.rotation_offset);
                self.i(&[data.kind, data.blend_mode]); self.u32(data.frames); self.u32(data.trigger_frames); self.i(&data.texture_size); self.picture(own.mask); self.picture(own.texture); self.i(&own.texture_size);
            }
        }
        self.n(assets.fonts.len());
        for name in &assets.fonts { self.t(name); self.o(told.font(name), |b, own| b.font(own)) }
        self.n(told.text_colors().len()); for (key, color) in told.text_colors() { self.u8(*key); self.f(color) }
        self.n(assets.textures.len());
        for name in &assets.textures {
            self.t(name);
            match told.texture_file(name) {
                None => self.u8(0),
                Some(TextureFile::Loaded(own)) => { self.u8(1); self.picture(own.texture); self.f(&own.uv); self.i(&own.size) }
                Some(TextureFile::Failed(why)) => { self.u8(2); self.t(why) }
                Some(TextureFile::Refused(kind, why)) => { self.u8(3); self.kind(kind); self.t(why) }
            }
        }
        for name in EFFECTS { let own = told.effect(name); self.effect(effects, &own) }
        self.i(&told.physical);
        self.n(effects.0.len());
        for (file, own) in &effects.0 {
            self.t(file);
            for name in TECHNIQUES {
                self.b(own.source.technique(name).is_some());
                let whole = Effect { file: file.clone(), compiled: Some(own.clone()), techniques: Vec::new(), samplers: [None; 6] };
                match whole.settles(name) { Settles::Previous => self.u8(0), Settles::Refused => self.u8(1), Settles::Program(None) => self.u8(2), Settles::Program(Some(own)) => { self.u8(3); self.f(&[own.after, own.per_clock, own.limit]) } }
            }
        }
    }
}
