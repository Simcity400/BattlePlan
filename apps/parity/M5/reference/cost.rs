use crate::{Input, Out, Read, pictures::{Asked, Frames, Shots, Stage}};
use std::{io, sync::Arc};
use viewer_gpu::{gpu_contract::{SeaBed, Targets}, province_schedule::Schedule, province_admission};
use viewer_runtime::presentation::Continuity;
use viewer_scene_base::pointlights::{PointLightMaps, Tiles};
use viewer_terrain::{terrain, terrain_shader::{Mode, Terrain}, weather::RenderDelta};
use viewer_weather_effects::weather_effects::prepare;

unsafe extern "system" {
    fn GetCurrentThread() -> isize;
    fn GetCurrentProcess() -> isize;
    fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
    fn GetProcessTimes(process: isize, created: *mut u64, ended: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
}
pub fn thread_cycles() -> u64 { let mut out = 0; unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut out) }; out }
fn process_ns() -> u64 { let [mut created, mut ended, mut kernel, mut user] = [0; 4]; unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut ended, &mut kernel, &mut user) }; (kernel + user) * 100 }

const PICTURES: u32 = 120;

#[derive(Default)]
struct Spent(Vec<u64>);
impl Spent {
    fn told(&mut self, name: &str) -> String { self.0.sort(); format!("{name} {}/{}k", self.0[self.0.len() / 2] / 1000, self.0[self.0.len() - 1] / 1000) }
}

type SnowHour = (Vec<u32>, Option<Vec<u32>>);

fn snow_hours(path: &str, largest: u32) -> io::Result<Vec<SnowHour>> {
    let mut input = Input::open(path)?;
    let mut out = Vec::new();
    while input.at < input.bytes.len() {
        if input.u() == 0 { continue }
        input.u();
        let mut provinces = vec![0; largest as usize + 1];
        for _ in 0..input.u() { let row: [u32; 4] = std::array::from_fn(|_| input.u()); provinces[row[0] as usize] = row[3] }
        let edges = (input.u() != 0).then(|| {
            for _ in 0..4 { input.u(); }
            let all: Vec<u32> = (0..input.u()).map(|_| input.u()).collect();
            let half = all.len() / 2;
            (0..half).map(|at| all[at] | all[half + at] << 8).collect()
        });
        out.push((provinces, edges));
    }
    Ok(out)
}

fn weather_hours(path: &str) -> io::Result<Vec<map_display_data::WeatherField>> {
    let mut input = Input::open(path)?;
    let mut out = Vec::new();
    while input.at < input.bytes.len() {
        let hour = input.u() as i32;
        let kinds: std::collections::BTreeMap<u32, usize> = (0..input.u()).map(|_| (input.u(), input.u() as usize)).collect();
        out.push(map_display_data::WeatherField { branch: 1, hour, kinds: kinds.into() });
    }
    Ok(out)
}

pub fn cost(out: &mut Out, read: &Read, input: &mut Input, rows: &str, fields: &str) -> io::Result<()> {
    let mut lines = Vec::new();
    loads(read, &mut lines)?;
    let mut stage = Stage::open(read, input)?;
    let (device, queue, particles) = (stage.device.clone(), stage.queue.clone(), Arc::clone(&stage.particles));
    let cells = crate::snow_cells(read)?;
    let (snows, weathers) = (snow_hours(rows, cells.largest())?, weather_hours(fields)?);
    let size = cells.dimensions();
    let texture = shader_pipeline::gpu::texture_2d(&device, "snow", shader_pipeline::gpu::extent(size), 1, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::STORAGE_BINDING, &[]);
    let mut shots = Shots::quiet(&device, &queue);
    for _ in 0..input.u() {
        input.u();
        let mut asked = Asked::read(input, read);
        input.u();
        let targets = Targets::new(&device, asked.size, asked.size, stage.qualities[0].samples, SeaBed::Full);
        let mut light_maps = PointLightMaps::new(&device, &queue)?;
        let mut tiles = Tiles::default();
        let from = asked.camera;
        for goes in ["rests", "pans", "drags", "zooms", "jumps"] {
            let mut snow = viewer_world::snow_gpu::SnowGpu::new(&device, &cells, &texture)?;
            let mut delta = RenderDelta::default();
            let [mut falling, mut beside, mut flakes, mut listed] = std::array::from_fn(|_| Spent::default());
            let mut held: Option<(viewer_gpu::camera::Camera, viewer_terrain::terrain_shader::Cover)> = None;
            for turn in 0..PICTURES {
                let counts = turn >= PICTURES / 2;
                asked.clock = 5. + turn as f32 / 60.;
                asked.map_time = asked.clock;
                if goes == "pans" { asked.camera.center[0] = from.center[0] + turn as f32 * 3. }
                if goes == "zooms" { asked.camera.height = from.height * (1. + (turn % 40).min(40 - turn % 40) as f32 * 0.03) }
                if goes == "jumps" { asked.camera.center = [(turn * 977 % read.size.width) as f32, (read.size.height / 5 + turn * 613 % (read.size.height * 3 / 5)) as f32] }
                let (camera, size) = (asked.camera, asked.size);
                let made = Frames::of(&asked);
                stage.arena.reset();
                let anew = goes == "drags" || turn == 0;
                let field = anew.then(|| weathers[turn as usize % weathers.len()].clone());
                let schedule = Schedule::default();
                viewer_weather_effects::weather_effects::M5_LANE.store(0, std::sync::atomic::Ordering::SeqCst);
                let begun = thread_cycles();
                let weather = &mut stage.qualities[0].weather;
                if let Some(field) = field { drop(weather.set_prepared(prepare(&particles, field, camera, size), Continuity::Reset)) }
                weather.produce(camera.height, &schedule, true);
                weather.begin_frame(camera, size, &province_admission::views(camera, size), asked.clock);
                weather.set_events(Vec::new());
                let packets = weather.finish_frame(camera);
                let after_weather = thread_cycles();
                let lane = viewer_weather_effects::weather_effects::M5_LANE.load(std::sync::atomic::Ordering::SeqCst);
                if anew { let (provinces, edges) = &snows[turn as usize % snows.len()]; snow.install(&device, &queue, provinces, edges.as_deref(), None, Continuity::Reset); }
                let step = delta.advance(asked.clock);
                snow.advance(&device, &queue, asked.clock, step);
                let after_snow = thread_cycles();
                tiles.rebuild(camera, &asked.lights);
                light_maps.write(&queue, &tiles);
                if held.as_ref().is_none_or(|(own, _)| *own != camera) { held = Some((camera, terrain::cover_for(camera, size))) }
                let encoder = stage.draw(0, &asked, &made, &held.as_ref().unwrap().1, &packets, &targets, &tiles, &light_maps, &mut shots, true, None)?;
                let commands = encoder.finish();
                stage.arena.flush(&queue);
                let end = thread_cycles();
                queue.submit([commands]);
                if turn % 8 == 7 { device.poll(wgpu::PollType::wait_indefinitely()).map_err(io::Error::other)?; }
                if counts {
                    falling.0.push(after_weather - begun);
                    beside.0.push(lane);
                    flakes.0.push(after_snow - after_weather);
                    listed.0.push(end - after_snow);
                }
            }
            asked.camera = from;
            lines.push(format!("height {} {goes}: {}, {}, {}, {}", asked.camera.height as i32, falling.told("weather"), beside.told("weather beside"), flakes.told("snow"), listed.told("draw")));
        }
    }
    for line in &lines { eprintln!("{line}") }
    out.lines("cost", &lines);
    Ok(())
}

fn loads(read: &Read, lines: &mut Vec<String>) -> io::Result<()> {
    let (device, queue) = crate::card()?;
    let map = [read.size.width, read.size.height];
    for round in 0..3 {
        let mut mark = process_ns();
        let mut lap = |name: &str, lines: &mut Vec<String>| { let now = process_ns(); lines.push(format!("load {round} {name}: {} ms", (now - mark) / 1_000_000)); mark = process_ns(); };
        let mut terrain = Terrain::new(&device, &queue, &read.effects[0], &read.bitmaps.heightmap.indices, map, 1, &viewer_runtime::parallel::Workers::default())?;
        lap("ground", lines);
        let (field, assets) = crate::tree_assets(read, &mut Vec::new())?;
        let mut trees = viewer_terrain::trees::TreePass::new(&device, 1, &queue, viewer_gpu::gpu_contract::SCENE_FORMAT, &assets, &read.effects[3])?;
        trees.upload(&device, viewer_terrain::trees::geometry(&assets)?, &field)?;
        lap("trees", lines);
        let cells = crate::snow_cells(read)?;
        let texture = shader_pipeline::gpu::texture_2d(&device, "snow", shader_pipeline::gpu::extent(cells.dimensions()), 1, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::STORAGE_BINDING, &[]);
        drop(viewer_world::snow_gpu::SnowGpu::new(&device, &cells, &texture)?);
        drop(map_snow::winter::Winter::load(&read.layers, &read.rules, &read.land, &read.regions)?);
        lap("snow", lines);
        let assets = crate::sky::assets(read)?;
        drop(viewer_weather_effects::weather_effects::Pass::new(&device, 1, &queue, assets)?);
        lap("weather", lines);
        trees.warm(&device, true);
        terrain.warm(&device, &[Mode::Underwater, Mode::Lit(true), Mode::Receiver]);
        viewer_terrain::water::WaterPass::new(&read.effects[1], map, 1, viewer_gpu::gpu_contract::SCENE_FORMAT).warm(&device, true, true);
        drop(viewer_terrain::sky_shader::Sky::new(&device, &read.effects[2], 1, viewer_gpu::gpu_contract::SCENE_FORMAT, viewer_gpu::gpu_contract::DEPTH_FORMAT)?);
        lap("views", lines);
    }
    Ok(())
}
