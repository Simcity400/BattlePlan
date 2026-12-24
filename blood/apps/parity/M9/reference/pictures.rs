use crate::{Read, crowd::{self, MARGIN}, input::Input};
use std::{collections::BTreeMap, io};
use viewer_gpu::{camera::Camera, frame::{DayNight, FrameConstants}, gpu_contract::{self, SeaBed, Targets}, province_admission::views, shadow::{self, CasterKey, ShadowPass}, textures::{self, Bound, ColorSpace}};
use viewer_models::{GameCull, ModelFrame, ModelPass, NativeInputs, NativeObjectConstants, NativeQueue};
use viewer_scene_base::pointlights::{Light, PointLightMaps, Tiles};
use viewer_terrain::terrain;
use wgpu::TextureFormat as Format;

pub fn relief(read: &Read, device: &wgpu::Device, queue: &wgpu::Queue) -> io::Result<BTreeMap<String, Bound>> {
    let ground = read.ground.as_ref().unwrap();
    let reader = viewer_world::scene_content::TerrainReader::new(&read.layers, &ground.files, &ground.bitmaps, 0, read.decode)?;
    let made = std::sync::Mutex::new(BTreeMap::new());
    reader.read_into(&ground.bitmaps.heightmap, |label, texture, space: ColorSpace| {
        if ["FOWNoise", "SpecularMap", "ReflectionCubeMap"].contains(&label) { made.lock().unwrap().insert(label.to_owned(), textures::upload(device, queue, label, texture, space)?); }
        Ok(())
    }, |_| Ok(()))?;
    Ok(made.into_inner().unwrap())
}

pub fn frame(camera: Camera, size: [u32; 2], clocks: [f32; 4], fog: bool) -> FrameConstants { FrameConstants::try_new(camera, size, DayNight::at_hour(clocks[0] as i32), clocks[1], fog).unwrap().with_snow_mud_fade(clocks[3]).with_channels([None; 2]) }

pub fn inputs<'a>(samples: u32, frames: &'a [&'a [u8]], grid: &'a [u8], textures: [&'a wgpu::TextureView; 10]) -> NativeInputs<'a> { NativeInputs { samples, frames, grid, textures } }

struct Shots<'a> { device: &'a wgpu::Device, queue: &'a wgpu::Queue, dump: Option<&'a str>, name: String }
impl Shots<'_> {
    fn take(&mut self, encoder: &mut wgpu::CommandEncoder, arena: &shader_pipeline::gpu::Arena, texture: &wgpu::Texture, texel: usize, what: &str, out: &mut Vec<String>) -> io::Result<()> {
        let full = std::mem::replace(encoder, self.device.create_command_encoder(&Default::default()));
        arena.flush(self.queue);
        self.queue.submit([full.finish()]);
        let bytes = gpu_contract::read_texture(self.device, self.queue, texture, texel as u32)?;
        let mut sum = 0xcbf2_9ce4_8422_2325u64;
        for word in bytes.chunks(8) {
            let mut whole = [0; 8];
            whole[..word.len()].copy_from_slice(word);
            sum = (sum ^ u64::from_le_bytes(whole)).wrapping_mul(0x100_0000_01b3);
            sum ^= sum >> 32;
        }
        let first = bytes[..texel].to_vec();
        out.push(format!("shot {what} {sum:016x} {}", bytes.chunks_exact(texel).filter(|own| *own != &first[..]).count()));
        if let Some(folder) = self.dump { std::fs::write(format!("{folder}/{}-{}.raw", self.name, what.replace(' ', "-")), &bytes)? }
        Ok(())
    }
}

pub fn hour_pictures(input: &mut Input, device: &wgpu::Device, queue: &wgpu::Queue) -> io::Result<Vec<Bound>> {
    let mut hour = Vec::new();
    for _ in 0..6 {
        let (size, kind) = ([input.u(), input.u()], input.u());
        let (format, texel) = [(Format::Rgba8Unorm, 4), (Format::Rgba8UnormSrgb, 4), (Format::R8Unorm, 1)][kind as usize];
        let bytes = input.take(size[0] as usize * size[1] as usize * texel).to_vec();
        hour.push(textures::data_texture(device, queue, "of the hour", size, format, &bytes)?);
    }
    Ok(hour)
}

pub fn pictures(read: &Read, input: &mut Input, given: &str, dump: Option<&str>, table: bool) -> io::Result<Vec<String>> {
    let (device, queue) = crate::card()?;
    let still = relief(read, &device, &queue)?;
    let own = |name: &str| &still[name].view;
    let map = [read.size.width, read.size.height];
    let hour = hour_pictures(input, &device, &queue)?;
    let [snow_mud, _, intel, gradient1, gradient2, secondary] = std::array::from_fn(|at| &hour[at].view);
    let samples: Vec<u32> = input.words();
    let blur = std::sync::Arc::clone(&read.ground.as_ref().unwrap().effects[4]);
    let mut shadows = ShadowPass::new(&device, &blur)?;
    let arena = shader_pipeline::gpu::Arena::new(&device);
    let mut told = Vec::<u32>::new();
    let mut out = Vec::new();
    let mut shots = Shots { device: &device, queue: &queue, dump, name: String::new() };
    let assets = if table { Some(crowd::frame_assets(read)?.0) } else { None };
    for turn in 0..input.u() {
        out.push(format!("scene {turn}"));
        let mut scene = crowd::scene(read, input, &mut out)?;
        let samples = samples[scene.quality];
        if let Some(assets) = &assets {
            let mut pass = ModelPass::new(&assets.library, crowd::LABELS[0]);
            pass.pose_on_the_frame(true);
            scene.kinds.insert(0, crowd::Kind { label: 0, names: Vec::new(), library: viewer_models::ModelLibrary::default(), pass, placed: 1, next: None });
        }
        for kind in &scene.kinds { kind.pass.settle_builds(true); kind.pass.warm_pipelines(&device, map, samples) }
        let mut ambient = assets.as_ref().map(|own| own.presentation.clone());
        for at in 0..scene.steps {
            let first = scene.kinds.first().filter(|_| table).is_some();
            let mut frame_kind = first.then(|| scene.kinds.remove(0));
            let step = crowd::step(read, &mut scene, input);
            if let (Some(kind), Some(ambient)) = (&mut frame_kind, &mut ambient) { let placed = ambient.update(step.camera, step.size, step.clocks[1]); kind.placed = placed.len(); kind.pass.update_placed(placed, 256.) }
            if let Some(kind) = frame_kind { scene.kinds.insert(0, kind) }
            shots.name = format!("{turn}-{at}");
            let (camera, size) = (step.camera, step.size);
            arena.reset();
            let targets = Targets::new(&device, size, size, samples, SeaBed::Full);
            let lights: Vec<Light> = step.lights.iter().map(|&[x, y, z, radius, r, g, b, intensity, falloff]| Light { position: [x, y, z], radius, color: [r, g, b], intensity, falloff }).collect();
            let mut tiles = Tiles::default();
            tiles.rebuild(camera, &lights);
            let mut light_maps = PointLightMaps::new(&device, &queue)?;
            light_maps.write(&queue, &tiles);
            let ground = camera.visible_ground(size, MARGIN);
            let shown = viewer_gpu::line_lod::wrap_offsets(ground, camera.map.x());
            let cull = Some(GameCull::of(&camera, size));
            for kind in &mut scene.kinds {
                if kind.label != 2 && kind.label != 6 { kind.pass.animate(step.clocks[1], None, &[0.]) } else { kind.pass.animate(step.clocks[1], ground, &shown) }
                kind.pass.set_cull(cull, cull);
                kind.pass.make_field_resident(&device, &queue)?;
            }
            let offsets = terrain::wrap_copies(camera, size);
            let frames: Vec<FrameConstants> = offsets.iter().map(|offset| { let mut own = camera; own.center[0] -= offset; frame(own, size, step.clocks, step.fog) }).collect();
            let actor_views = views(camera, size);
            let actors: Vec<FrameConstants> = actor_views.iter().map(|own| frame(*own, size, step.clocks, step.fog)).collect();
            let stages = shadow::stages(&camera, step.shadows);
            shadows.resize(&device, size, shadow::Screen::Full, stages);
            let light = shadows.prepare(&frame(camera, size, step.clocks, step.fog), camera, size).filter(|_| stages[0]);
            told.extend([offsets.len() as u32, actors.len() as u32]);
            for own in frames.iter().chain(&actors) { told.extend_from_slice(bytemuck::cast_slice(bytemuck::bytes_of(own))) }
            told.push(u32::from(light.is_some()));
            let grid = bytemuck::bytes_of(&tiles.grid);
            let around = [snow_mud, intel, own("FOWNoise"), own("ReflectionCubeMap"), &light_maps.indices.view, &light_maps.data.view, gradient1, gradient2, secondary, own("SpecularMap")];
            let mut encoder = device.create_command_encoder(&Default::default());
            if let Some(light) = &light {
                let casting: Vec<Vec<u8>> = frames.iter().zip(&offsets).map(|(own, offset)| {
                    let mut matrix = light.view_projection;
                    let first = matrix[0];
                    for (value, axis) in matrix[3].iter_mut().zip(first) { *value += axis * offset }
                    let mut bytes = bytemuck::bytes_of(own).to_vec();
                    bytes[..64].copy_from_slice(bytemuck::bytes_of(&matrix));
                    bytes
                }).collect();
                for own in &casting { told.extend_from_slice(bytemuck::cast_slice(own)) }
                let bytes: Vec<&[u8]> = casting.iter().map(Vec::as_slice).collect();
                let frame_of = |kind: &crowd::Kind| ModelFrame { camera, offsets: &offsets, visible: if kind.label == 0 { None } else { ground }, seen: if kind.label == 0 { None } else { ground }, alpha: 1. };
                for kind in &scene.kinds { kind.pass.ready_casters(&arena, frame_of(kind), inputs(1, &bytes, grid, around))?; }
                let key = CasterKey::new(light.view_projection, camera, size, &offsets, scene.kinds.iter().map(|kind| kind.pass.caster_id()).collect(), false);
                shadows.ready_depth_map(&mut encoder, Some((key, false)));
                {
                    let mut pass = shadows.depth_pass(&mut encoder, wgpu::LoadOp::Load).unwrap();
                    for kind in &scene.kinds { kind.pass.draw_casters(&arena, &mut pass) }
                }
                shots.take(&mut encoder, &arena, shadows.caster_texture().unwrap().texture(), 4, "cast", &mut out)?;
            }
            drop(viewer_gpu::shader_scene::surface_pass_with_load(&mut encoder, &targets, "clear", Default::default(), true));
            let actor_camera = actor_views[0];
            let actor_offsets: Vec<f32> = actor_views.iter().map(|own| actor_camera.center[0] - own.center[0]).collect();
            let actor_seen = actor_camera.visible_ground(size, MARGIN);
            let mut object = NativeObjectConstants::default();
            for queue_now in [NativeQueue::Regular, NativeQueue::Alternate] {
                for view in 0..actor_views.len() {
                    object.begin();
                    let one = [bytemuck::bytes_of(&actors[view])];
                    let mut lists = Vec::new();
                    for kind in &scene.kinds {
                        if !kind.pass.has_instances() { continue }
                        let ground = if kind.label == 0 { None } else { actor_seen };
                        let frame = ModelFrame { camera: actor_camera, offsets: &actor_offsets[view..view + 1], visible: ground, seen: ground, alpha: if kind.label == 6 { 0.625 } else { 1. } };
                        lists.push((&kind.pass, kind.pass.prepare_kept(&arena, frame, inputs(samples, &one, grid, around), queue_now, &mut object)?));
                    }
                    ModelPass::encode_native(&lists, &targets, &mut encoder);
                    for (pass, list) in lists { pass.recycle_kept(list) }
                }
                targets.resolve_scene(&mut encoder);
                shots.take(&mut encoder, &arena, targets.scene_texture(), 8, if queue_now == NativeQueue::Regular { "solid" } else { "clear" }, &mut out)?;
            }
            for kind in &scene.kinds { let frame = arena.frame(); out.extend(kind.pass.refusal_lines(frame)) }
        }
    }
    std::fs::write(given, bytemuck::cast_slice(&told))?;
    Ok(out)
}
