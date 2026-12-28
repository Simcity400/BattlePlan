//! How a sprite is written down: as in the comparison of map-windows, without its layer and with one word for each picture that has no file.
use std::fmt::Write as _;
use viewer_gpu::textures::GuiSource;
use viewer_native_gui::{
    native_gui::{Geometry, InlineSource, Part, PartKind, Shading, text_sprites::TextBake},
    native_shader::draw,
    sprites::{self, NO_TEXTURE, Quad},
};

pub struct Line(pub String);

pub fn word(bytes: &[u8]) -> String {
    let mut out = String::new();
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || b"_./:-,=".contains(&byte) { out.push(byte as char) } else { write!(out, "%{byte:02x}").unwrap() }
    }
    if out.is_empty() { "%".into() } else { out }
}

impl Line {
    pub fn new(what: &str) -> Self { Self(what.into()) }
    pub fn w(&mut self, text: impl AsRef<[u8]>) { self.0.push(' '); self.0.push_str(&word(text.as_ref())) }
    pub fn raw(&mut self, text: &str) { self.0.push(' '); self.0.push_str(text) }
    pub fn f(&mut self, values: &[f32]) { for value in values { write!(self.0, " {:08x}", if value.is_nan() { 0x7fc0_0000 } else { value.to_bits() }).unwrap() } }
    pub fn i(&mut self, values: &[i32]) { for value in values { write!(self.0, " {value}").unwrap() } }
    pub fn n(&mut self, value: usize) { write!(self.0, " {value}").unwrap() }
    pub fn b(&mut self, value: bool) { self.0.push_str(if value { " 1" } else { " 0" }) }
    pub fn hex(&mut self, bytes: &[u8]) { self.0.push(' '); if bytes.is_empty() { self.0.push('-') } for byte in bytes { write!(self.0, "{byte:02x}").unwrap() } }
}

pub struct Teller<'a> { pub images: &'a [GuiSource], pub shift: usize }

impl Teller<'_> {
    pub fn pic(&self, line: &mut Line, id: usize) {
        if id == NO_TEXTURE { return line.raw("-") }
        if id == usize::MAX - 1 { return line.raw("#") }
        match self.images.get(id.wrapping_sub(self.shift)).and_then(GuiSource::path) { Some(path) => line.w(path), None => line.raw("@") }
    }
    fn geometry(&self, line: &mut Line, own: &Geometry) { line.f(&own.rect); line.f(&[own.rotation]); line.f(&own.pivot); line.f(&own.local) }
    fn source(&self, line: &mut Line, own: &InlineSource) { match own { InlineSource::Sprite(name) => { line.raw("s"); line.w(name) } InlineSource::Texture(id) => { line.raw("t"); self.pic(line, *id) } } }
    fn viewport(&self, line: &mut Line, own: Option<[i32; 2]>) { match own { Some(size) => { line.raw("v"); line.i(&size) } None => line.raw("-") } }
    fn glyphs(&self, line: &mut Line, own: &[viewer_native_gui::native_gui::DrawnGlyph]) {
        line.n(own.len());
        for glyph in own { line.n(u32::from(glyph.ch) as usize); line.f(&glyph.at); line.f(&glyph.color); self.pic(line, glyph.texture); line.i(&glyph.size); line.f(&glyph.uv) }
    }
    fn shading(&self, line: &mut Line, own: &Shading) {
        match &own.compiled {
            Some(effect) => self.effect(line, effect),
            None => line.raw("-"),
        }
        line.f(&[own.since, own.animation, own.time]); line.b(own.clocked);
    }
    fn effect(&self, line: &mut Line, own: &draw::Effect) { line.w(&own.asset.source.effect); line.w(own.asset.caller().join(",")); line.w(&own.technique) }
    fn bake(&self, line: &mut Line, own: &TextBake) {
        line.i(&own.size);
        match &own.background { None => line.raw("-"), Some(back) => { line.raw("b"); self.source(line, &back.source); line.n(back.quads.len()); for (rect, uv) in &back.quads { line.f(rect); line.f(uv) } } }
        self.glyphs(line, &own.glyphs); line.n(own.border_color as usize);
        line.n(own.inline.len()); for (source, rect, uv) in &own.inline { self.source(line, source); line.f(rect); line.f(uv) }
        line.n(own.frame_ends.len()); for ends in &own.frame_ends { line.n(ends[0]); line.n(ends[1]) }
        self.shading(line, &own.shading);
    }
    fn kind(&self, line: &mut Line, own: &PartKind) {
        match own {
            PartKind::Sprite { sprite, geometry, uv, offsets, masked } => { line.raw("Sprite"); line.w(sprite); self.geometry(line, geometry); line.f(uv); line.f(offsets); line.b(*masked) }
            PartKind::Tiles { sprite, quads, native_origin, cornered } => { line.raw("Tiles"); line.w(sprite); line.n(quads.len()); for (rect, uv) in quads { line.f(rect); line.f(uv) } line.f(native_origin); line.b(*cornered) }
            PartKind::MaskedFlag { sprite, flag, flag_coords, rect, native_origin } => { line.raw("MaskedFlag"); line.w(sprite); self.pic(line, *flag); line.f(flag_coords); line.f(rect); line.f(native_origin) }
            PartKind::Cell { texture, masking, uv, geometry } => { line.raw("Cell"); self.pic(line, *texture); match masking { Some(name) => { line.raw("m"); line.w(name) } None => line.raw("-") } line.f(uv); self.geometry(line, geometry) }
            PartKind::Progress { sprite, geometry, uv, state, colors, textured } => { line.raw("Progress"); line.w(sprite); self.geometry(line, geometry); line.f(uv.as_flattened()); line.f(&[*state]); line.f(colors.as_flattened()); line.b(*textured) }
            PartKind::Inline { source, rect, uv, modulate, projection, font_viewport } => { line.raw("Inline"); self.source(line, source); line.f(rect); line.f(uv); line.f(modulate); line.f(projection); self.viewport(line, *font_viewport) }
            PartKind::Fan { sprite, centre, radius, rotation, weights } => { line.raw("Fan"); line.w(sprite); line.f(centre); line.f(radius); line.f(&[*rotation]); line.i(weights) }
            PartKind::Animated(own) => {
                line.raw("Animated"); line.w(&own.sprite); self.geometry(line, &own.geometry); line.f(&own.uv); line.f(&own.offsets); line.w(own.technique); line.b(own.masked); line.n(own.records.len());
                for record in &own.records { self.pic(line, record.mask); self.pic(line, record.texture); line.f(record.constants.as_flattened()); line.b(record.typed) }
            }
            PartKind::TextSprite { sprite, bake, geometry, uv, offsets } => { line.raw("TextSprite"); line.w(sprite); self.bake(line, bake); self.geometry(line, geometry); line.f(uv); line.f(offsets) }
            PartKind::Text { font, glyphs, scale, modulate, border_color, projection, font_viewport } => { line.raw("Text"); line.w(font); self.glyphs(line, glyphs); line.f(&[*scale]); line.f(modulate); line.n(*border_color as usize); line.f(projection); self.viewport(line, *font_viewport) }
        }
    }
    pub fn part(&self, own: &Part) -> String {
        let mut line = Line::new("part");
        line.w(&own.path);
        match own.clip { Some(clip) => { line.raw("c"); line.i(&clip) } None => line.raw("-") }
        line.f(&own.color); self.shading(&mut line, &own.shading); self.kind(&mut line, &own.kind);
        match &own.native { Some(native) => { line.raw("n"); line.f(&[native.scale]); line.f(&native.offset); self.kind(&mut line, &native.original) } None => line.raw("-") }
        line.0
    }
    fn native(&self, line: &mut Line, own: &draw::Quad) {
        line.w(&own.path); self.effect(line, &own.effect); line.raw(&format!("{:?}", own.declaration)); line.n(own.stride); line.hex(&own.vertices); line.n(own.source_draws as usize);
        line.n(own.constants.len()); line.f(&own.constants); line.n(own.known as usize); line.b(own.pixel_constants);
        line.n(own.textures.len()); for (slot, id) in &own.textures { line.n(*slot as usize); match id { Some(id) => self.pic(line, *id), None => line.raw("null") } }
        line.n(own.extra_constants.len());
        for (slot, constants, known) in &own.extra_constants { line.n(*slot as usize); line.n(constants.len()); line.f(constants); line.n(known.len()); for range in known { line.n(range.start as usize); line.n(range.end as usize) } }
        self.viewport(line, own.font_viewport); line.raw(&format!("{:?}", own.topology)); line.b(own.default_blend);
        match &own.bake { None => line.raw("-"), Some(bake) => { line.raw("bake"); line.n(bake.size[0] as usize); line.n(bake.size[1] as usize); line.n(bake.draws.len()); for one in &bake.draws { self.native(line, one) } } }
    }
    pub fn quad(&self, own: &Quad) -> String {
        let mut line = Line::new("quad");
        self.pic(&mut line, own.texture); line.f(&own.rect); line.f(&own.uv); line.f(&own.color);
        match own.rotation { Some(value) => line.f(&[value]), None => line.raw("-") }
        line.n(0); line.f(&[own.shade]);
        match &own.anchor { Some(anchor) => { line.raw("a"); line.f(&anchor.world); line.f(&[anchor.cutoff]); line.raw(&format!("{:?}", anchor.family)) } None => line.raw("-") }
        match &own.present { Some(own) => { line.raw("p"); line.f(&own.pivot); line.f(&[own.scale, own.alpha]); line.n(own.rank as usize) } None => line.raw("-") }
        match &own.exact {
            None => line.raw("-"),
            Some(exact) => {
                line.raw("e"); line.f(exact.corners.as_flattened());
                match exact.scissor { Some(clip) => { line.raw("c"); line.i(&clip) } None => line.raw("-") }
                match &exact.native { Some(native) => self.native(&mut line, native), None => line.raw("none") }
            }
        }
        line.0
    }
    pub fn batch(&self, own: &sprites::Batch) -> Vec<String> {
        let mut out: Vec<String> = own.quads.iter().map(|quad| self.quad(quad)).collect();
        out.push(format!("bounds {:?}", own.bounds()));
        out
    }
}
