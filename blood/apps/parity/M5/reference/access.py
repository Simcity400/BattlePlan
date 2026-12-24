"""Lets the example read what the Rust app keeps to itself: functions at the end of its files, and two pictures that can be copied back.
Its clock learns naga's bitcasts, as in unit X4's
comparison; nothing else that the app does is changed."""

WEATHER = '''
pub static M5_LANE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
unsafe extern "system" {
    fn GetCurrentThread() -> isize;
    fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
}
fn m5_cycles() -> u64 { let mut out = 0; unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut out) }; out }
impl Assets {
    pub fn m5_names(&self) -> Vec<String> { self.entities.keys().cloned().collect() }
    pub fn m5_lights(&self) -> Vec<String> { self.lights.m5_names() }
    pub fn m5_words(&self) -> Vec<(String, Vec<u32>)> {
        let bits = |values: &[f32]| values.iter().map(|value| value.to_bits()).collect::<Vec<_>>();
        let mut out = Vec::new();
        let d = &self.graphics;
        out.push(("weather defines".to_owned(), bits(&[d.distance_cutoff, d.distance_fade_length, d.zoom_in_cutoff, d.zoom_in_fade_length, d.zoom_in_fade_factor, d.playback_rate, d.playback_rate_cutoff, d.playback_rate_length])));
        out.push(("weather places".to_owned(), self.anchors.iter().flat_map(|own| [own.region, own.position[0].to_bits(), own.position[1].to_bits(), own.position[2].to_bits(), u32::from(own.small)]).collect()));
        for (key, pairs) in &self.systems { for (at, pair) in pairs.iter().enumerate() {
            let name = format!("weather {} {} {at}", key.0, key.1);
            let mut words = Vec::new();
            for member in 0..2 {
                words.push(pair.radii[member].map_or(7, f32::to_bits));
                for sound in &pair.sounds[member] { words.extend(sound.effect.bytes().map(u32::from)); words.push(sound.time.to_bits()) }
                words.push(pair.members[member].len() as u32);
                for emitter in &pair.members[member] { emitter.m5_words(&mut words) }
            }
            out.push((name, words));
        } }
        for (name, (scale, emitters)) in &self.entities {
            let mut words = Vec::new();
            for emitter in emitters { let mut own = emitter.clone(); own.scale = *scale; own.m5_words(&mut words) }
            out.push((format!("hanging {name}"), words));
        }
        out
    }
}
impl Emitter {
    fn m5_words(&self, out: &mut Vec<u32>) {
        out.extend([self.scale.to_bits(), self.registration as u32, self.actor as u32, self.delay.to_bits(), self.page as u32]);
        for own in [&self.radius, &self.sphere_pitch, &self.sphere_yaw, &self.emitter_yaw, &self.emitter_pitch, &self.position[0], &self.position[1], &self.position[2], &self.velocity, &self.pitch, &self.yaw, &self.life, &self.mass, &self.start, &self.duration, &self.size,
            &self.rotation[0], &self.rotation[1], &self.rotation[2], &self.spin[0], &self.spin[1], &self.spin[2], &self.color[0], &self.color[1], &self.color[2], &self.color[3], &self.emission] { own.m5_words(out) }
        out.extend([self.max as u32, self.forces.len() as u32]);
        for own in &self.forces {
            out.push(own.kind as u32);
            own.amount.m5_words(out);
            out.extend(own.position.iter().chain(&own.direction).chain(&own.yaw).map(|value| value.to_bits()));
            out.push(u32::from(own.local));
        }
        out.push(self.noise_divisions.len() as u32);
        out.extend(self.noise_divisions.iter().map(|&own| own as u32));
        out.extend([u32::from(self.leads), u32::from(self.system_local_space)]);
        out.extend(self.render.technique().bytes().map(u32::from));
        out.extend(self.render.texture.bytes().map(u32::from));
        out.extend([self.render.tiles[0] as u32, self.render.tiles[1] as u32, u32::from(self.render.trail), u32::from(self.render.billboard), u32::from(self.render.local_space), self.render.sort as u32, u32::from(self.render.invert)]);
    }
}
impl Parameter {
    fn m5_words(&self, out: &mut Vec<u32>) {
        out.extend([self.base.to_bits(), self.spread.to_bits(), u32::from(self.curve.is_some())]);
        let Some(curve) = &self.curve else { return };
        out.extend(curve.samples.iter().map(|value| value.to_bits()));
        out.extend([curve.start.to_bits(), curve.duration.to_bits(), curve.op as u32, curve.time as u32, u32::from(curve.repeat)]);
    }
}
impl Packets {
    pub fn m5_words(&self) -> Vec<u32> {
        let mut out = Vec::new();
        for own in self.draws.iter().filter(|own| !own.instances.is_empty()) { own.m5_words(&mut out) }
        out
    }
}
'''
NATIVE = '''
impl DrawPacket {
    pub(super) fn m5_words(&self, out: &mut Vec<u32>) {
        out.extend([self.page as u32, self.registration as u32]);
        out.extend(self.actor.map(|own| own as u32));
        out.push(match &self.views { ViewMask::All => 0, ViewMask::Some(views) => views.iter().position(|seen| *seen).unwrap() as u32 });
        out.push(u32::from(self.descriptor.trail));
        out.extend(self.constants.world.iter().flatten().map(|value| value.to_bits()));
        out.extend([self.constants.scale[0].to_bits(), self.constants.scale[1].to_bits(), self.constants.tiles[0] as u32, self.constants.tiles[1] as u32, self.constants.time.to_bits(), self.instances.len() as u32]);
        for own in &self.instances { out.extend_from_slice(&bytemuck::cast_slice::<_, u32>(std::slice::from_ref(own))[..9]) }
    }
}
'''
LIGHTS = '''
impl Lights { pub fn m5_names(&self) -> Vec<String> { self.definitions.keys().cloned().collect() } }
'''
EVENTS = '''
pub fn m5_event(definition: mesh::EntityEvent, transform: Transform, age: f32, seed: u32, key: u64, emission_end: Option<f32>, hidden: bool) -> Event {
    Event { definition, transform, age, seed, key: EventKey { pass: key, model: Default::default(), actor: (0, 0), node: 0, state: (0, 0), event: 0 }, emission_end, hidden, state: 0, kept: None }
}
'''
TERRAIN = '''
impl Terrain {
    pub fn m5_cut(&mut self, device: &wgpu::Device, cover: &Cover) -> io::Result<Vec<(f32, Vec<([u32; 5], Vec<u8>)>)>> {
        self.cut(device, None, cover)?;
        let cut = self.cut.as_ref().unwrap();
        let mut out = Vec::new();
        for ((offset, drawn), (_, wet)) in cut.views.iter().zip(&cut.underwater_views) {
            let mut list = Vec::new();
            for own in drawn.iter() {
                let (kind, pairs) = match own.heights {
                    Heights::Sampled => (0, bytemuck::cast_slice(&heights(&self.bytes, self.map, own.patch)).to_vec()),
                    Heights::Coast => (1, bytemuck::cast_slice(&self.coasts.capped(&self.positions_cpu, &self.bytes, self.map, own.patch).unwrap()).to_vec()),
                    Heights::Rim(at) => (2, cut.rims[at].heights.to_vec()),
                };
                let snap = own.snap.iter().enumerate().fold(0, |bits, (edge, set)| bits | u32::from(*set) << edge);
                list.push(([own.patch.origin[0], own.patch.origin[1], own.patch.step, snap, kind | u32::from(wet.contains(own)) << 8], pairs));
            }
            out.push((f32::from_bits(*offset), list));
        }
        Ok(out)
    }
}
'''
TREES = '''
impl TreePass {
    pub fn m5_batches(&self, frame: TreeFrame<'_>) -> Vec<Vec<(usize, Range<u32>, Range<u32>)>> { self.walk(frame) }
    pub fn m5_motion(&self, fog: bool, pulses: bool) -> viewer_gpu::surface_motion::Motion { self.compiled_lit.borrow().as_ref().map(|(_, lit)| lit.clock.for_styles(pulses).live(fog)).unwrap_or_default() }
}
'''
WATER = '''
impl Water {
    pub fn m5_motion(&self, fog: bool, bed: bool) -> viewer_gpu::surface_motion::Motion { self.clock.live(fog).max(self.clock.pixel_motion(bed && self.pipeline.sampled_slots().any(|key| key == binding(REFRACTION_SLOT, Stage::Pixel)))) }
}
'''
WATER_PASS = '''
impl WaterPass { pub fn m5_motion(&self, fog: bool, bed: bool) -> viewer_gpu::surface_motion::Motion { self.compiled.borrow().as_ref().unwrap().1.as_ref().unwrap().m5_motion(fog, bed) } }
'''
SKY = '''
impl Sky { pub fn m5_motion(&self, fog: bool) -> viewer_gpu::surface_motion::Motion { self.clock.live(fog) } }
'''
ASSETS = '''
impl Shaders {
    pub fn m5_effects(&self) -> [Arc<shader_pipeline::library::Effect>; 5] { [&self.terrain, &self.water, &self.sky, &self.tree, &self.shadow_blur].map(Arc::clone) }
}
'''

APPENDED = {
    "viewer-world/src/map_assets.rs": ASSETS,
    "viewer-weather-effects/src/weather_effects.rs": WEATHER, "viewer-weather-effects/src/weather_effects/native.rs": NATIVE, "viewer-weather-effects/src/entity_effects.rs": LIGHTS,
    "viewer-models/src/entity_animation.rs": EVENTS, "viewer-terrain/src/terrain_shader.rs": TERRAIN, "viewer-terrain/src/trees.rs": TREES,
    "viewer-terrain/src/water_shader.rs": WATER, "viewer-terrain/src/water.rs": WATER_PASS, "viewer-terrain/src/sky_shader.rs": SKY,
}
CHANGED = {
    "viewer-weather-effects/src/weather_effects.rs": [("        let (camera, views, time) = &self.frame;\n        self.moving", "        let begun = m5_cycles();\n        let (camera, views, time) = &self.frame;\n        self.moving"), ("            &mut self.packets,\n        );\n        self\n    }\n}\n", "            &mut self.packets,\n        );\n        M5_LANE.fetch_add(m5_cycles() - begun, std::sync::atomic::Ordering::SeqCst);\n        self\n    }\n}\n")],
    "shader-pipeline/src/clock.rs": [("            Expression::As { expr, target } => {\n                let values = self.value(frame, *expr);\n                let float", "            Expression::Bitcast { expr, .. } => {\n                let values = self.value(frame, *expr);\n                values.iter().map(|value| opaque([value])).collect()\n            }\n            Expression::As { expr, target } => {\n                let values = self.value(frame, *expr);\n                let float")],
    "shader-pipeline/src/gpu.rs": [("        usage,\n        view_formats,\n    })\n}\n\npub fn extent(", "        usage: usage | wgpu::TextureUsages::COPY_SRC,\n        view_formats,\n    })\n}\n\npub fn extent(")],
    "viewer-gpu/src/gpu_contract.rs": [("wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,\n        );\n        let refraction_depth", "wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,\n        );\n        let refraction_depth")],
    "viewer-world/src/lib.rs": [("mod snow_gpu;", "pub mod snow_gpu;")],
    "viewer-world/src/snow_gpu.rs": [("pub(crate) struct SnowGpu", "pub struct SnowGpu")],
}


def open_up(crates):
    for name, old_and_new in CHANGED.items():
        path = crates / name
        text = path.read_text(encoding="utf-8")
        for old, new in old_and_new:
            if new in text:
                continue
            assert text.count(old) == 1, (name, old)
            text = text.replace(old, new)
        path.write_text(text, encoding="utf-8", newline="\n")
    for name, more in APPENDED.items():
        path = crates / name
        text = path.read_text(encoding="utf-8").split("\n// what M5 reads\n")[0]
        path.write_text(text + "\n// what M5 reads\n" + more, encoding="utf-8", newline="\n")
