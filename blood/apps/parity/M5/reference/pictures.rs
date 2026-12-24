use crate::{Input, Out, Read, f, sky};
use std::{cell::RefCell, collections::BTreeMap, io, sync::Arc};
use viewer_gpu::{camera::Camera, frame::{DayNight, FrameConstants}, gpu_contract::{self, SCENE_FORMAT, SeaBed, Targets}, province_admission::{side_planes, views}, shader_constants::WorldPixelConstants, shader_scene, shadow::{self, CasterKey, ShadowPass}, textures::{self, Bound, ColorSpace}};
use viewer_scene_base::pointlights::{Light, PointLightMaps, Tiles};
use viewer_terrain::{sky_shader::Sky, terrain, terrain_shader::{Inputs, Mode, Terrain}, trees::{LitInputs, ReceiverInputs, TreeFrame, TreePass}, water::WaterPass, water_shader, weather::{HatchCoverage, HatchParams, RenderDelta, Surface, UnknownHatch}};
use viewer_weather_effects::weather_effects;
use wgpu::TextureFormat as Format;

const SEA_BED: u32 = 1;
const SHADOWS: u32 = 2;
const LAND: u32 = 4;
const HATCH: u32 = 8;
const TREES: u32 = 16;
const WATER: u32 = 32;
const PARTICLES: u32 = 64;
const SKY: u32 = 128;
const BORDERS: u32 = 256;

fn relief(read: &Read, device: &wgpu::Device, queue: &wgpu::Queue) -> io::Result<BTreeMap<String, Bound>> {
    let reader = viewer_world::scene_content::TerrainReader::new(&read.layers, &read.files, &read.bitmaps, 0, read.decode)?;
    let heights = &read.bitmaps.heightmap;
    let made = std::sync::Mutex::new(BTreeMap::new());
    let (parts, _) = reader.read_into(heights, |label, texture, space: ColorSpace| {
        made.lock().unwrap().insert(label.to_owned(), textures::upload(device, queue, label, texture, space)?);
        Ok(())
    }, |slopes| {
        made.lock().unwrap().insert("HeightNormal (world_normal.bmp)".to_owned(), textures::normal_map_texture(device, queue, "HeightNormal (world_normal.bmp)", [slopes.width, slopes.height], &slopes.pixels)?);
        Ok(())
    })?;
    let mut made = made.into_inner().unwrap();
    let own = [heights.width, heights.height];
    let (size, texels) = match &parts.padded_heights { Some((size, texels)) => (*size, texels.as_slice()), None => (own, &heights.indices[..]) };
    made.insert("heightmap".into(), textures::data_texture(device, queue, "heightmap", size, Format::R8Unorm, texels)?);
    made.insert("own heights".into(), textures::data_texture(device, queue, "own heights", own, Format::R8Unorm, &heights.indices)?);
    made.insert("TerrainIDMap".into(), textures::terrain_id_texture(device, queue, own, &parts.terrain_indices, &parts.atlas_of_palette)?);
    made.insert("terrain null".into(), textures::data_texture(device, queue, "terrain null", [1, 1], Format::Rgba8Unorm, &[0; 4])?);
    Ok(made)
}

pub struct Shots<'a> { pub quiet: bool, device: &'a wgpu::Device, queue: &'a wgpu::Queue, words: Vec<u32>, before: Vec<u8>, dump: Option<&'a str>, turn: u32 }
impl<'a> Shots<'a> {
    pub fn quiet(device: &'a wgpu::Device, queue: &'a wgpu::Queue) -> Self { Self { quiet: true, device, queue, words: Vec::new(), before: Vec::new(), dump: None, turn: 0 } }
    fn take(&mut self, encoder: &mut wgpu::CommandEncoder, arena: &shader_pipeline::gpu::Arena, texture: &wgpu::Texture, texel: usize, name: &str, starts: bool) -> io::Result<()> {
        if self.quiet { return Ok(()) }
        self.send(encoder, arena);
        let bytes = gpu_contract::read_texture(self.device, self.queue, texture, texel as u32)?;
        let mut sum = 0xcbf2_9ce4_8422_2325u64;
        for word in bytes.chunks(8) {
            let mut whole = [0; 8];
            whole[..word.len()].copy_from_slice(word);
            sum = (sum ^ u64::from_le_bytes(whole)).wrapping_mul(0x100_0000_01b3);
            sum ^= sum >> 32;
        }
        let changed = if starts || self.before.len() != bytes.len() { let first = bytes[..texel].to_vec(); bytes.chunks_exact(texel).filter(|own| *own != &first[..]).count() } else { bytes.chunks_exact(texel).zip(self.before.chunks_exact(texel)).filter(|(own, other)| own != other).count() };
        self.words.extend([sum as u32, (sum >> 32) as u32, changed as u32]);
        if let Some(folder) = self.dump { std::fs::write(format!("{folder}/{}-{name}.raw", self.turn), &bytes)? }
        self.before = bytes;
        Ok(())
    }
    fn send(&self, encoder: &mut wgpu::CommandEncoder, arena: &shader_pipeline::gpu::Arena) {
        let full = std::mem::replace(encoder, self.device.create_command_encoder(&Default::default()));
        arena.flush(self.queue);
        self.queue.submit([full.finish()]);
    }
}

pub fn frame(camera: Camera, size: [u32; 2], daylight: f32, clock: f32, fog: bool, fade: f32) -> FrameConstants { FrameConstants::try_new(camera, size, DayNight::at_hour(daylight as i32), clock, fog).unwrap().with_snow_mud_fade(fade).with_channels([None; 2]) }

pub struct Quality { pub samples: u32, pub high: bool, pub reflections: bool, pub terrain: Terrain, pub water: WaterPass, pub sky: Sky, pub trees: TreePass, pub weather: weather_effects::Pass, pub hatch: UnknownHatch }

pub struct Stage { pub device: wgpu::Device, pub queue: wgpu::Queue, still: BTreeMap<String, Bound>, hour: Vec<Bound>, grid: [u32; 2], coverage: HatchCoverage, shadows: ShadowPass, pub arena: shader_pipeline::gpu::Arena, pub qualities: Vec<Quality>, pub particles: Arc<weather_effects::Assets>, pub lines: Vec<(String, Vec<String>)>, map: [u32; 2], bed_drawn: bool }

pub struct Asked { pub wanted: u32, pub camera: Camera, pub size: [u32; 2], pub daylight: f32, pub clock: f32, pub map_time: f32, pub fade: f32, pub fog: bool, pub lights: Vec<Light> }

pub struct Frames { pub offsets: Vec<f32>, pub globals: FrameConstants, pub copies: Vec<FrameConstants>, pub views: Vec<Camera>, pub actors: Vec<FrameConstants> }
impl Frames {
    pub fn of(asked: &Asked) -> Self {
        let Asked { camera, size, daylight, clock, fade, fog, .. } = *asked;
        let one = |own: Camera| frame(own, size, daylight, clock, fog, fade);
        let offsets = terrain::wrap_copies(camera, size);
        let copies = offsets.iter().map(|offset| { let mut own = camera; own.center[0] -= offset; one(own) }).collect();
        let views = views(camera, size);
        Self { offsets, globals: one(camera), copies, actors: views.iter().map(|own| one(*own)).collect(), views }
    }
}

impl Asked {
    pub fn read(input: &mut Input, read: &Read) -> Self {
        let wanted = input.u();
        let (camera, size) = input.camera(read);
        let [daylight, clock, map_time, fade] = input.many();
        let fog = input.u() != 0;
        let lights = (0..input.u()).map(|_| { let [x, y, z, radius, r, g, b, intensity, falloff] = input.many(); Light { position: [x, y, z], radius, color: [r, g, b], intensity, falloff } }).collect();
        Self { wanted, camera, size, daylight, clock, map_time, fade, fog, lights }
    }
}

impl Stage {
    pub fn open(read: &Read, input: &mut Input) -> io::Result<Self> {
        let (device, queue) = crate::card()?;
        let still = relief(read, &device, &queue)?;
        let map = [read.size.width, read.size.height];
        let mut hour = Vec::new();
        let mut unknown = (Vec::new(), [0; 2]);
        for turn in 0..6 {
            let (size, kind) = ([input.u(), input.u()], input.u());
            let (format, texel) = [(Format::Rgba8Unorm, 4), (Format::Rgba8UnormSrgb, 4), (Format::R8Unorm, 1)][kind as usize];
            let bytes = input.take(size[0] as usize * size[1] as usize * texel).to_vec();
            hour.push(textures::data_texture(&device, &queue, "of the hour", size, format, &bytes)?);
            if turn == 1 { unknown = (bytes, size) }
        }
        let coverage = HatchCoverage::new(&unknown.0, unknown.1);
        let [terrain_effect, water_effect, sky_effect, tree_effect, blur_effect] = read.effects.clone();
        let mut warnings = Vec::new();
        let (field, assets) = crate::tree_assets(read, &mut warnings)?;
        let particles = sky::assets(read)?;
        let workers = viewer_runtime::parallel::Workers::default();
        let shadows = ShadowPass::new(&device, &blur_effect)?;
        let mut qualities = Vec::new();
        let mut lines = Vec::new();
        for _ in 0..input.u() {
            let (samples, high, reflections) = (input.u(), input.u() != 0, input.u() != 0);
            let mut trees = TreePass::new(&device, samples, &queue, SCENE_FORMAT, &assets, &tree_effect)?;
            trees.upload(&device, viewer_terrain::trees::geometry(&assets)?, &field)?;
            trees.warm(&device, high);
            let mut terrain = Terrain::new(&device, &queue, &terrain_effect, &read.bitmaps.heightmap.indices, map, samples, &workers)?;
            terrain.warm(&device, &[Mode::Underwater, Mode::Lit(high), Mode::Receiver]);
            let water = WaterPass::new(&water_effect, map, samples, SCENE_FORMAT);
            water.warm(&device, high, reflections);
            let mut told = Vec::new();
            for mode in [Mode::Underwater, Mode::Lit(high)] { if let Some(why) = terrain.texel_reads(mode) { told.push(format!("Map shader terrain: {why}")) } }
            told.extend(water.sea_bed_refusal().map(|why| format!("Map shader water: {why}")));
            water.texel_reads(&mut |why| told.push(format!("Map shader water: {why}")));
            trees.texel_reads(high, &mut |why| told.push(format!("Map shader tree canopy: {why}")));
            told.sort();
            told.dedup();
            told.push(format!("{}", water.shows_snow_mud()));
            let sky = Sky::new(&device, &sky_effect, samples, SCENE_FORMAT, gpu_contract::DEPTH_FORMAT)?;
            for fog in [false, true] { for pulses in [false, true] {
                let bed = terrain.motion(Mode::Underwater, fog, true);
                told.push(format!("{fog} {pulses} {:?}", [bed, terrain.motion(Mode::Lit(high), fog, pulses), terrain.motion(Mode::Receiver, fog, true), water.m5_motion(fog, bed != Default::default()), sky.m5_motion(fog), trees.m5_motion(fog, pulses), trees.receiver_motion(fog)]));
            } }
            lines.push((format!("quality {samples} {high} {reflections}"), told));
            qualities.push(Quality { samples, high, reflections, terrain, water, trees, sky, weather: weather_effects::Pass::new(&device, samples, &queue, Arc::clone(&particles))?, hatch: UnknownHatch::new(&device, samples).map_err(io::Error::other)? });
        }
        let arena = shader_pipeline::gpu::Arena::new(&device);
        Ok(Self { still, hour, grid: unknown.1, coverage, shadows, arena, qualities, particles, lines, map, device, queue, bed_drawn: false })
    }

    #[expect(clippy::too_many_arguments, reason = "one picture of the scene")]
    pub fn draw(&mut self, which: usize, asked: &Asked, made: &Frames, cover: &viewer_terrain::terrain_shader::Cover, packets: &weather_effects::Packets, targets: &Targets, tiles: &Tiles, light_maps: &PointLightMaps, shots: &mut Shots<'_>, kept: bool, told: Option<&mut Vec<u32>>) -> io::Result<wgpu::CommandEncoder> {
        let Self { device, queue, still, hour, grid, coverage, shadows, arena, qualities, bed_drawn, .. } = self;
        let (device, queue, arena) = (&*device, &*queue, &*arena);
        let own = |name: &str| &still[name].view;
        let null = own("terrain null");
        let [snow_mud, unknown_cells, intel, gradient1, gradient2, secondary] = std::array::from_fn(|at| &hour[at].view);
        let quality = &mut qualities[which];
        let &Asked { wanted, camera, size, map_time, fog, .. } = asked;
        let Frames { offsets, globals, copies: frames, views: actor_views, actors } = made;
        let bytes: Vec<&[u8]> = frames.iter().map(bytemuck::bytes_of).collect();
        let stages = shadow::stages(&camera, wanted & SHADOWS != 0);
        shadows.resize(device, size, shadow::Screen::Full, stages);
        let light = shadows.prepare(globals, camera, size).filter(|_| stages[0]);
        let b2 = if wanted & BORDERS != 0 { WorldPixelConstants::border(map_time, [0.25, 0.5, 0.75, 1.], 0.625) } else { WorldPixelConstants::LightGrid(tiles.grid) };
        if let Some(told) = told {
            told.extend([frames.len() as u32, actors.len() as u32]);
            for own in frames.iter().chain(actors) { told.extend_from_slice(bytemuck::cast_slice(bytemuck::bytes_of(own))) }
            told.push(u32::from(light.is_some()));
            if let Some(light) = &light { for row in light.view_projection.iter().chain(&light.texture_matrix) { told.extend(f(row)) } }
            told.extend([b2.bytes().len() as u32 / 4]);
            told.extend_from_slice(bytemuck::cast_slice(b2.bytes()));
        }
        let mut encoder = device.create_command_encoder(&Default::default());
        let planes = side_planes(camera, size);
        let tree_frame = TreeFrame { camera, offsets: offsets, planes };
        // A row of pictures goes in the app's own order: its sea bed shows the shadows of the picture before.
        for shadows_now in [!kept, kept] {
            if shadows_now {
                if let Some(light) = &light {
                    let key = CasterKey::new(light.view_projection, camera, size, offsets, vec![quality.trees.caster_id()], false);
                    if shadows.ready_depth_map(&mut encoder, Some((key, kept))) { quality.trees.draw_casters(arena, &mut shadows.depth_pass(&mut encoder, wgpu::LoadOp::Load).unwrap(), light.view_projection, tree_frame)?; }
                    shots.take(&mut encoder, arena, shadows.caster_texture().unwrap().texture(), 4, "cast", true)?;
                    let caster = shadows.caster_texture().unwrap();
                    {
                        let mut pass = shadows.prepass_pass(&mut encoder, wgpu::LoadOp::Clear(1.), None).unwrap();
                        quality.trees.draw_unlit(arena, &mut pass, tree_frame, ReceiverInputs { frames: &bytes, shadow_matrix: light.texture_matrix, textures: [
                            (2, own("FOWNoise")), (3, own("SpecularMap")), (4, intel), (6, snow_mud), (8, caster), (9, own("ReflectionCubeMap")), (10, &light_maps.indices.view), (11, &light_maps.data.view), (12, gradient1), (13, gradient2), (15, secondary)] })?;
                    }
                    shots.take(&mut encoder, arena, targets_of(shadows), 4, "shadowed trees", true)?;
                    let prepared = quality.terrain.prepare(arena, Mode::Receiver, Inputs { retained: None, frames: &bytes, offsets: offsets, cover, matrix: light.texture_matrix, light_grid: tiles.grid, textures: [
                        own("FOWNoise"), own("SpecularMap"), intel, null, null, null, null, snow_mud, null, null, null, null, caster, null, null, null] })?;
                    quality.terrain.draw(&mut shadows.prepass_pass(&mut encoder, wgpu::LoadOp::Load, None).unwrap(), &prepared);
                    shadows.finish_receivers();
                    shots.take(&mut encoder, arena, targets_of(shadows), 4, "shadowed", false)?;
                } else { shadows.clear_stand_in(&mut encoder) }
            } else if wanted & SEA_BED != 0 {
                    if !kept { quality.terrain.lost(Mode::Underwater) }
                    let none = still["terrain null"].sampled();
                    let bound = [still["underwater_terrain"].sampled(), still["HeightNormal (world_normal.bmp)"].sampled(), still["colormap_water"].sampled(), none, none, none, none, none, none, none, light_maps.indices.sampled(), light_maps.data.sampled(), shadows.refraction_sampled(), none, none, none];
                    let prepared = quality.terrain.prepare_kept(arena, Mode::Underwater, Inputs { retained: None, frames: &bytes, offsets, cover, matrix: [[0.; 4]; 4], light_grid: tiles.grid, textures: bound.map(|sampled| sampled.view) }, &bound.map(|sampled| sampled.content), Some(targets.refraction_content()))?;
                    *bed_drawn = prepared.is_some();
                    if let Some(prepared) = prepared { quality.terrain.draw(&mut encoder.begin_render_pass(&wgpu::RenderPassDescriptor { label: None, color_attachments: &[Some(targets.refraction_attachment())], depth_stencil_attachment: Some(targets.refraction_depth_attachment()), timestamp_writes: None, occlusion_query_set: None, multiview_mask: None }), &prepared) }
                    shots.take(&mut encoder, arena, targets.refraction_view.texture(), 4, "sea bed", true)?;
                }
        }
        let retained = RefCell::new(shader_scene::State::default());
        retained.borrow_mut().begin_frame();
        let mut first = true;
        for view in 0..offsets.len() {
            WorldPixelConstants::LightGrid(tiles.grid).retain(&mut retained.borrow_mut());
            let one = &bytes[view..view + 1];
            if first || wanted & LAND != 0 { drop(shader_scene::surface_pass_with_load(&mut encoder, targets, "clear", Default::default(), first)) }
            first = false;
            if wanted & LAND != 0 {
                let prepared = quality.terrain.prepare(arena, Mode::Lit(quality.high), Inputs { retained: Some(&retained), frames: one, offsets: &offsets[view..view + 1], cover, matrix: [[0.; 4]; 4], light_grid: tiles.grid, textures: [
                    own("atlas0"), own("HeightNormal (world_normal.bmp)"), own("TerrainColorTint"), own("SnowTexture"), own("atlas_normal0"), own("TerrainIDMap"), secondary, snow_mud, own("CityLightsAndSnowNoise"), own("MudNormalSpec"), &light_maps.indices.view, &light_maps.data.view, shadows.lit_texture(), own("MudDiffuseGloss"), gradient1, gradient2] })?;
                quality.terrain.draw(&mut shader_scene::surface_pass(&mut encoder, targets, "map world", Default::default()), &prepared);
                shot(shots, &mut encoder, arena, targets, &format!("land {view}"), view == 0)?;
            }
            if wanted & HATCH != 0 {
                quality.hatch.begin_frame();
                hatch(quality, device, queue, &mut encoder, targets, cover, coverage, *grid, own("own heights"), unknown_cells, &frames[view], offsets[view], Surface::Ground)?;
                shot(shots, &mut encoder, arena, targets, &format!("hatch {view}"), view == 0 && wanted & LAND == 0)?;
            }
            if wanted & TREES != 0 {
                quality.trees.draw(arena, &mut encoder, targets, tree_frame, LitInputs { fog, pulses: false, retained: Some(&retained), view, frames: &bytes, retained_pixel_b2: b2, high: quality.high, textures: [
                    (4, own("TerrainColorTint")), (6, snow_mud), (8, shadows.lit_texture()), (9, own("ReflectionCubeMap")), (10, &light_maps.indices.view), (11, &light_maps.data.view), (12, gradient1), (13, gradient2), (15, secondary)] })?;
                shot(shots, &mut encoder, arena, targets, &format!("trees {view}"), view == 0 && wanted & (LAND | HATCH) == 0)?;
            }
            if wanted & WATER != 0 {
                quality.water.draw(arena, &mut encoder, targets, water_shader::Inputs { fog, animated_sea_bed: false, retained: Some(&retained), frames: one, time: map_time, size, retained_pixel_b2: b2, textures: [
                    own("heightmap"), own("LeanTexture1"), own("LeanTexture2"), secondary, own("SpecularMap"), if wanted & SEA_BED != 0 { &targets.refraction_view } else { null }, own("IceDiffuse"), own("IceNoise"), own("ReflectionCubeMap"), snow_mud, &light_maps.indices.view, &light_maps.data.view, gradient1, gradient2, own("naval dominance colors"), shadows.lit_texture()] }, quality.high, quality.reflections)?;
                shot(shots, &mut encoder, arena, targets, &format!("water {view}"), view == 0 && wanted & (LAND | HATCH | TREES) == 0)?;
                if wanted & HATCH != 0 && quality.water.shows_snow_mud() {
                    hatch(quality, device, queue, &mut encoder, targets, cover, coverage, *grid, own("own heights"), unknown_cells, &frames[view], offsets[view], Surface::Water)?;
                    shot(shots, &mut encoder, arena, targets, &format!("hatch on water {view}"), false)?;
                }
            }
        }
        if wanted & PARTICLES != 0 {
            let mut state = shader_scene::State::default();
            state.inherit(&retained.borrow());
            for (view, camera) in actor_views.iter().enumerate() {
                quality.weather.draw_view(arena, &mut encoder, targets, *camera, view, weather_effects::NativeInputs { frame: bytemuck::bytes_of(&actors[view]), grid: bytemuck::bytes_of(&tiles.grid), retained: &mut state, textures: [
                    snow_mud, intel, own("FOWNoise"), own("ReflectionCubeMap"), &light_maps.indices.view, &light_maps.data.view, gradient1, gradient2, secondary, own("SpecularMap")] }, packets)?;
            }
            shot(shots, &mut encoder, arena, targets, "particles", wanted & (LAND | HATCH | TREES | WATER) == 0)?;
        }
        if wanted & SKY != 0 {
            quality.sky.draw(arena, &mut encoder, targets, bytemuck::bytes_of(globals), own("ReflectionCubeMap"))?;
            shot(shots, &mut encoder, arena, targets, "sky", wanted & (LAND | HATCH | TREES | WATER | PARTICLES) == 0)?;
        }
        if kept { quality.terrain.submitted() }
        Ok(encoder)
    }
}

pub fn pictures(out: &mut Out, read: &Read, input: &mut Input, given: &str, dump: Option<&str>) -> io::Result<()> {
    let mut stage = Stage::open(read, input)?;
    for (name, lines) in std::mem::take(&mut stage.lines) { out.lines(&name, &lines) }
    let (device, queue, particles) = (stage.device.clone(), stage.queue.clone(), Arc::clone(&stage.particles));
    let mut told = Vec::<u32>::new();
    let mut shots = Shots { quiet: false, device: &device, queue: &queue, words: Vec::new(), before: Vec::new(), dump, turn: 0 };
    let mut names = Default::default();
    for turn in 0..input.u() {
        shots.turn = turn;
        let which = input.u() as usize;
        let asked = Asked::read(input, read);
        let mut packets = Default::default();
        for _ in 0..input.u() { packets = sky::advance(&mut stage.qualities[which].weather, &particles, sky::step(input, read, &particles), &mut names).packets }
        stage.arena.reset();
        let targets = Targets::new(&device, asked.size, asked.size, stage.qualities[which].samples, SeaBed::Full);
        let mut tiles = Tiles::default();
        tiles.rebuild(asked.camera, &asked.lights);
        let mut light_maps = PointLightMaps::new(&device, &queue)?;
        light_maps.write(&queue, &tiles);
        let cover = terrain::cover_for(asked.camera, asked.size);
        let mut encoder = stage.draw(which, &asked, &Frames::of(&asked), &cover, &packets, &targets, &tiles, &light_maps, &mut shots, false, Some(&mut told))?;
        shots.send(&mut encoder, &stage.arena);
        out.words(&format!("picture {turn}"), &std::mem::take(&mut shots.words));
        out.lines(&format!("picture {turn} refusals"), &stage.qualities[which].weather.warnings().collect::<Vec<_>>());
    }
    snow(out, read, input, &device, &queue)?;
    std::fs::write(given, bytemuck::cast_slice(&told))
}

/// Rows of pictures on the same targets, as a view draws them.
pub fn rows(out: &mut Out, read: &Read, input: &mut Input, given: &str, dump: Option<&str>) -> io::Result<()> {
    let mut stage = Stage::open(read, input)?;
    let (device, queue) = (stage.device.clone(), stage.queue.clone());
    let mut told = Vec::<u32>::new();
    let mut shots = Shots { quiet: false, device: &device, queue: &queue, words: Vec::new(), before: Vec::new(), dump, turn: 0 };
    for row in 0..input.u() {
        let (which, size) = (input.u() as usize, [input.u(), input.u()]);
        stage.shadows.release();
        let targets = Targets::new(&device, size, size, stage.qualities[which].samples, SeaBed::Full);
        let mut light_maps = PointLightMaps::new(&device, &queue)?;
        let mut tiles = Tiles::default();
        let mut beds = Vec::new();
        for turn in 0..input.u() {
            shots.turn = row * 100 + turn;
            let asked = Asked::read(input, read);
            input.u();
            stage.arena.reset();
            tiles.rebuild(asked.camera, &asked.lights);
            light_maps.write(&queue, &tiles);
            let cover = terrain::cover_for(asked.camera, asked.size);
            let mut encoder = stage.draw(which, &asked, &Frames::of(&asked), &cover, &Default::default(), &targets, &tiles, &light_maps, &mut shots, true, Some(&mut told))?;
            shots.send(&mut encoder, &stage.arena);
            beds.push(u32::from(stage.bed_drawn));
            out.words(&format!("row {row} picture {turn}"), &std::mem::take(&mut shots.words));
        }
        out.words(&format!("row {row} sea beds drawn"), &beds);
    }
    std::fs::write(given, bytemuck::cast_slice(&told))
}

fn targets_of(shadows: &ShadowPass) -> &wgpu::Texture { shadows.refraction_sampled().view.texture() }

fn shot(shots: &mut Shots<'_>, encoder: &mut wgpu::CommandEncoder, arena: &shader_pipeline::gpu::Arena, targets: &Targets, name: &str, starts: bool) -> io::Result<()> {
    if shots.quiet { return Ok(()) }
    targets.resolve_scene(encoder);
    shots.take(encoder, arena, targets.scene_texture(), 8, name, starts)
}

#[expect(clippy::too_many_arguments, reason = "one call of the scene")]
fn hatch(quality: &mut Quality, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, targets: &Targets, cover: &viewer_terrain::terrain_shader::Cover, coverage: &HatchCoverage, grid: [u32; 2], heights: &wgpu::TextureView, unknown: &wgpu::TextureView, frame: &FrameConstants, offset: f32, surface: Surface) -> io::Result<()> {
    let standing = quality.terrain.standing(device, cover, offset)?;
    let streams: Vec<_> = standing.iter().map(|(buffer, stands)| (buffer.clone(), coverage.instances(stands))).collect();
    let [x, y, z, _] = frame.cam_look_at_dir_global_time;
    quality.hatch.draw(device, queue, encoder, targets, heights, unknown, &streams, &HatchParams::new(frame.view_projection, [x, y, z], quality.terrain.map(), grid, surface))
}

fn snow(out: &mut Out, read: &Read, input: &mut Input, device: &wgpu::Device, queue: &wgpu::Queue) -> io::Result<()> {
    let cells = crate::snow_cells(read)?;
    let size = cells.dimensions();
    let texture = shader_pipeline::gpu::texture_2d(device, "snow", shader_pipeline::gpu::extent(size), 1, Format::Rgba8Unorm, wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC, &[]);
    let mut shown = viewer_world::snow_gpu::SnowGpu::new(device, &cells, &texture)?;
    let mut delta = RenderDelta::default();
    let mut words = Vec::new();
    let mut masked = viewer_terrain::weather::Presentation::default();
    for turn in 0..input.u() {
        let clock = input.f();
        if input.u() != 0 {
            let jumps = input.u() != 0;
            let provinces: Vec<u32> = (0..input.u()).map(|_| input.u()).collect();
            let edges: Vec<u32> = (0..input.u()).map(|_| input.u()).collect();
            let refresh = (input.u() != 0).then(|| map_snow::Refresh { interval: i64::from(input.u() as i32), identity: u64::from(input.u()) });
            shown.install(device, queue, &provinces, (!edges.is_empty()).then_some(&edges[..]), refresh, if jumps { viewer_runtime::presentation::Continuity::Reset } else { viewer_runtime::presentation::Continuity::Continue });
            let count = size[0] as usize * size[1] as usize;
            let mut unknown = vec![0u8; count];
            for _ in 0..input.u() {
                let [x, z, width, height]: [usize; 4] = std::array::from_fn(|_| input.u() as usize);
                for row in z..z + height { unknown[row * size[0] as usize + x..][..width].fill(1); }
            }
            if input.u() != 0 {
                let mut known = vec![true; cells.largest() as usize + 1];
                for _ in 0..input.u() { if let Some(own) = known.get_mut(input.u() as usize) { *own = false } }
                unknown = (0..count).map(|cell| cells.cell_unknown(cell, |province| known[province as usize])).collect();
                for cell in map_snow::boundary(size[0], size[1]) { unknown[cell as usize] = 0 }
            }
            let hour = map_display_data::SnowMud {
                width: size[0], height: size[1], texels: map_display_data::Paged::try_from_vec(vec![0; count * 4])?, unknown: map_display_data::Paged::try_from_vec(unknown)?,
                province_snow: Default::default(), post_factors: None, build: Default::default(), summary: Default::default(), refresh,
            };
            masked.set_shared(&Arc::new(hour), if jumps { viewer_runtime::presentation::Continuity::Reset } else { viewer_runtime::presentation::Continuity::Continue })?;
        }
        let step = delta.advance(clock);
        shown.advance(device, queue, clock, step);
        masked.advance(clock, step)?;
        words.extend([shown.fade().to_bits(), u32::from(shown.changing())]);
        out.put(&format!("snow on the card {turn}"), &gpu_contract::read_texture(device, queue, &texture, 4)?);
        out.put(&format!("unknown on the card {turn}"), &masked.unknown);
        words.push(u32::from(masked.coverage().is_some_and(HatchCoverage::covered)));
    }
    out.words("snow fades", &words);
    Ok(())
}
