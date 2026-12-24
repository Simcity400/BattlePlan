use content_reader_gui::gui::native::Element;
use std::{fmt::Write as _, sync::Arc};
use viewer_native_gui::{
    native_effects::Settles,
    native_gui::{Diagnostic, DrawnGlyph, Geometry, Holder, InlineSource, Layout, Part, PartKind, Rect, Refusal, Region, Shading, lifecycle::{Held, Instance}},
};

type Program = Arc<shader_pipeline::library::Effect>;

#[derive(Default)]
pub struct Effects(pub Vec<(String, Program)>);
impl Effects {
    pub fn number(&mut self, file: &str, own: &Program) -> usize {
        self.of(own).unwrap_or_else(|| { self.0.push((file.to_owned(), Arc::clone(own))); self.0.len() - 1 })
    }
    pub fn of(&self, own: &Program) -> Option<usize> { self.0.iter().position(|(_, held)| Arc::ptr_eq(held, own)) }
}

pub fn word(bytes: &[u8]) -> String {
    let mut out = String::new();
    for &byte in bytes {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'.' | b'/' | b':' | b'-' | b',' | b'(' | b')' => out.push(byte as char),
            b' ' => out.push('+'),
            _ => write!(out, "%{byte:02x}").unwrap(),
        }
    }
    if out.is_empty() { "%".into() } else { out }
}

pub fn hash(text: &str) -> u64 { text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash: u64, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)) }

pub fn elements(root: &Element) -> Vec<&Element> {
    fn put<'a>(own: &'a Element, out: &mut Vec<&'a Element>) { out.push(own); for child in own.nested() { put(child, out) } }
    let mut out = Vec::new();
    put(root, &mut out);
    out
}

pub struct Dump<'a> { pub text: String, pub effects: &'a Effects }
impl Dump<'_> {
    pub fn new(effects: &Effects) -> Dump<'_> { Dump { text: String::new(), effects } }
    pub fn raw(&mut self, text: &str) { self.text.push_str(text); self.text.push(' '); }
    pub fn n(&mut self, value: impl std::fmt::Display) { write!(self.text, "{value} ").unwrap(); }
    pub fn b(&mut self, value: bool) { self.raw(if value { "1" } else { "0" }); }
    pub fn f(&mut self, value: f32) { write!(self.text, "{:08x} ", if value.is_nan() { 0x7fc0_0000 } else { value.to_bits() }).unwrap(); }
    pub fn fs(&mut self, values: &[f32]) { for &value in values { self.f(value) } }
    pub fn is(&mut self, values: &[i32]) { for value in values { self.n(value) } }
    pub fn t(&mut self, text: impl AsRef<[u8]>) { let text = word(text.as_ref()); self.raw(&text); }
    pub fn o<T>(&mut self, value: Option<T>, put: impl FnOnce(&mut Self, T)) { match value { Some(value) => put(self, value), None => self.raw("-") } }
    pub fn picture(&mut self, at: usize) { match at { usize::MAX => self.raw("none"), at if at == usize::MAX - 1 => self.raw("white"), at => self.n(at) } }
    pub fn end(&mut self) { self.text.pop(); self.text.push('\n'); }

    fn geometry(&mut self, own: &Geometry) { self.fs(&own.rect); self.f(own.rotation); self.fs(&own.pivot); self.fs(&own.local); for corner in own.corners() { self.fs(&corner) } }
    fn source(&mut self, own: &InlineSource) { match own { InlineSource::Sprite(name) => { self.raw("s"); self.t(name) } InlineSource::Texture(at) => { self.raw("p"); self.picture(*at) } } }
    fn glyphs(&mut self, own: &[DrawnGlyph]) { self.n(own.len()); for own in own { self.n(own.ch as u32); self.fs(&own.at); self.fs(&own.color); self.picture(own.texture); self.is(&own.size); self.fs(&own.uv) } }
    fn quads(&mut self, own: &[(Rect, [f32; 4])]) { self.n(own.len()); for (rect, uv) in own { self.fs(rect); self.fs(uv) } }
    pub fn settles(&mut self, own: Settles) { match own { Settles::Previous => self.raw("previous"), Settles::Refused => self.raw("refused"), Settles::Program(own) => { self.raw("program"); self.o(own, |d, own| d.fs(&[own.after, own.per_clock, own.limit])) } } }
    pub fn shading(&mut self, own: &Shading) {
        match &own.compiled { None => self.raw("-"), Some(effect) => { let at = self.effects.of(&effect.asset); self.o(at, |d, at| d.n(at)); self.raw(&effect.technique) } }
        if own.clocked && !own.changing() && !matches!(own.settles(), Settles::Previous) { self.raw("still") } else { self.fs(&[own.since, own.animation, own.time]) }
        self.b(own.clocked);
        self.settles(own.settles());
        self.b(own.changing());
    }
    fn kind(&mut self, kind: &PartKind) {
        match kind {
            PartKind::Sprite { sprite, geometry, uv, offsets, masked } => { self.raw("Sprite"); self.t(sprite); self.geometry(geometry); self.fs(uv); self.fs(offsets); self.b(*masked) }
            PartKind::Tiles { sprite, quads, native_origin, cornered } => { self.raw("Tiles"); self.t(sprite); self.quads(quads); self.fs(native_origin); self.b(*cornered) }
            PartKind::MaskedFlag { sprite, flag, flag_coords, rect, native_origin } => { self.raw("MaskedFlag"); self.t(sprite); self.picture(*flag); self.fs(flag_coords); self.fs(rect); self.fs(native_origin) }
            PartKind::Cell { texture, masking, uv, geometry } => { self.raw("Cell"); self.picture(*texture); self.o(masking.as_ref(), |d, own| d.t(own)); self.fs(uv); self.geometry(geometry) }
            PartKind::Progress { sprite, geometry, uv, state, colors, textured } => { self.raw("Progress"); self.t(sprite); self.geometry(geometry); self.fs(uv.as_flattened()); self.f(*state); self.fs(colors.as_flattened()); self.b(*textured) }
            PartKind::Inline { source, rect, uv, modulate, projection, font_viewport } => { self.raw("Inline"); self.source(source); self.fs(rect); self.fs(uv); self.fs(modulate); self.fs(projection); self.o(*font_viewport, |d, own| d.is(&own)) }
            PartKind::Fan { sprite, centre, radius, rotation, weights } => { self.raw("Fan"); self.t(sprite); self.fs(centre); self.fs(radius); self.f(*rotation); self.is(weights) }
            PartKind::Animated(own) => {
                self.raw("Animated"); self.t(&own.sprite); self.geometry(&own.geometry); self.fs(&own.uv); self.fs(&own.offsets); self.raw(own.technique); self.b(own.masked); self.n(own.records.len());
                for own in &own.records { self.picture(own.mask); self.picture(own.texture); self.fs(own.constants.as_flattened()); self.b(own.typed) }
            }
            PartKind::TextSprite { sprite, bake, geometry, uv, offsets } => {
                self.raw("TextSprite"); self.t(sprite); self.geometry(geometry); self.fs(uv); self.fs(offsets); self.is(&bake.size);
                self.o(bake.background.as_ref(), |d, own| { d.source(&own.source); d.quads(&own.quads) });
                self.glyphs(&bake.glyphs); self.n(bake.border_color); self.n(bake.inline.len());
                for (source, rect, uv) in &bake.inline { self.source(source); self.fs(rect); self.fs(uv) }
                self.n(bake.frame_ends.len()); for own in &bake.frame_ends { self.n(own[0]); self.n(own[1]) }
                self.shading(&bake.shading);
            }
            PartKind::Text { font, glyphs, scale, modulate, border_color, projection, font_viewport } => { self.raw("Text"); self.t(font); self.glyphs(glyphs); self.f(*scale); self.fs(modulate); self.n(*border_color); self.fs(projection); self.o(*font_viewport, |d, own| d.is(&own)) }
        }
    }
    pub fn part(&mut self, own: &Part) {
        self.raw("part"); self.t(&own.path); self.o(own.child, |d, at| d.n(at)); self.o(own.background_index, |d, at| d.n(at));
        match &own.native { None => { self.kind(&own.kind); self.fs(&[1.0, 0.0, 0.0]) } Some(native) => { self.kind(&native.original); self.f(native.scale); self.fs(&native.offset) } }
        self.o(rect_of(&own.kind), |d, rect| d.fs(&rect));
        self.o(point_of(&own.kind), |d, point| d.fs(&point));
        self.o(own.clip, |d, clip| d.is(&clip)); self.fs(&own.color); self.shading(&own.shading); self.end();
    }
    pub fn holder(&mut self, own: &Holder) {
        self.raw("holder"); self.t(&own.path); self.o(own.child, |d, at| d.n(at)); self.is(&own.content); self.fs(&own.origin); self.f(own.scale); self.is(&own.logical); self.o(own.clip, |d, clip| d.is(&clip)); self.f(own.opacity);
        self.n(own.before); self.o(own.position, |d, own| d.is(&own)); self.end();
    }
    pub fn region(&mut self, own: &Region) {
        self.raw("region"); self.t(&own.path); self.o(own.owner.as_ref(), |d, own| d.t(own)); self.o(own.background_index, |d, at| d.n(at)); self.o(own.scroll, |d, (up, way)| { d.b(up); d.n(way) });
        self.o(own.slide, |d, own| { d.b(own.vertical); d.n(own.travel); d.n(own.thumb); d.n(own.dragged(5, [-10, 90])); d.n(own.dragged(-1000, [3, 8])) });
        self.fs(&own.rect); self.o(own.clip, |d, clip| d.is(&clip)); self.b(own.disabled);
        self.o(own.hit.as_ref(), |d, hit| {
            d.raw(&format!("{:?}", hit.form));
            for origin in [[0, 0], [13, -7]] {
                let hit = hit.shifted(origin);
                d.o(hit.bounds(), |d, own| d.fs(&own));
                let at = hit.bounds().unwrap_or(own.rect);
                for [x, y] in [[0.0f32, 0.0f32], [0.5, 0.5], [0.13, 0.87], [0.99, 0.3], [1.0, 1.0], [-0.2, 0.5]] { d.b(hit.contains([at[0] + at[2] * x, at[1] + at[3] * y])) }
            }
        });
        self.end();
    }
    pub fn diagnostics(&mut self, own: &[Diagnostic]) { for own in own { self.raw("note"); self.t(&own.path); self.raw(own.kind.name()); self.t(&own.detail); self.end() } }
    pub fn layout(&mut self, own: &Layout) {
        self.raw("layout"); self.is(&own.size); self.b(own.read_flags); self.o(own.pointed.as_ref(), |d, own| { d.t(&own.path); d.b(own.down) }); self.o(own.hovered.as_ref(), |d, own| d.t(own));
        self.o(own.target.as_ref(), |d, own| { d.t(&own.path); d.b(own.check_box); d.b(own.checked) }); self.n(own.boxes.len()); for own in &own.boxes { self.t(own) }
        self.n(own.parts.len()); self.n(own.holders.len()); self.n(own.regions.len()); self.end();
        for own in &own.parts { self.part(own) }
        for own in &own.holders { self.holder(own) }
        for own in &own.regions { self.region(own) }
        self.diagnostics(&own.diagnostics);
    }
    pub fn refusals(&mut self, own: &[Refusal]) { for own in own { self.raw("refused"); self.t(&own.path); self.raw(own.kind.name()); self.t(&own.detail); self.end() } }
    pub fn held(&mut self, own: &[Held]) { self.n(own.len()); for own in own { self.t(&own.path); self.b(own.shown) } }
    pub fn state(&mut self, own: &mut Instance, root: &Element, all: &[&Element]) {
        self.b(own.drawn()); self.f(own.opacity()); self.is(&own.position()); self.is(&own.resting()); self.b(own.written()); self.b(own.idle()); self.b(own.transitioning()); self.b(own.active());
        match own.longest_transition(root) { Ok(own) => self.f(own), Err(why) => self.t(why) }
        self.is(&own.viewport());
        for (at, element) in all.iter().enumerate() { if element.container().is_some() && let Ok(size) = own.content_size(root, element) { self.n(at); self.is(&size) } }
        let held = own.take_held();
        self.held(&held);
        self.end();
    }
}

pub fn rect_of(kind: &PartKind) -> Option<Rect> {
    match kind {
        PartKind::Sprite { geometry, .. } | PartKind::Cell { geometry, .. } | PartKind::Progress { geometry, .. } | PartKind::TextSprite { geometry, .. } => Some(geometry.rect),
        PartKind::Animated(own) => Some(own.geometry.rect),
        PartKind::Tiles { quads, .. } => quads.first().map(|(first, _)| quads.iter().fold(*first, |[x, y, w, h], (rect, _)| {
            let (x0, y0, x1, y1) = (x.min(rect[0]), y.min(rect[1]), (x + w).max(rect[0] + rect[2]), (y + h).max(rect[1] + rect[3]));
            [x0, y0, x1 - x0, y1 - y0]
        })),
        PartKind::MaskedFlag { rect, .. } => Some(*rect),
        PartKind::Text { .. } | PartKind::Inline { .. } | PartKind::Fan { .. } => None,
    }
}
fn point_of(kind: &PartKind) -> Option<[f32; 2]> {
    match kind {
        PartKind::Text { glyphs, .. } => glyphs.last().map(|own| own.at),
        PartKind::Inline { rect, .. } => Some([rect[0], rect[1]]),
        PartKind::Fan { centre, .. } => Some(*centre),
        _ => None,
    }
}
