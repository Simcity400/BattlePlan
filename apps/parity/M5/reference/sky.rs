use crate::{Input, Out, Read, f};
use map_display_data::WeatherField;
use std::{io, sync::Arc};
use viewer_gpu::{camera::Camera, province_admission, province_schedule::Schedule};
use viewer_models::{entity_animation::Event, sound_events::{Names, SoundEvent}};
use viewer_runtime::presentation::Continuity;
use viewer_scene_base::pointlights::Light;
use viewer_weather_effects::weather_effects::{Assets, Packets, Pass, RegionProvinces, prepare};

pub struct Step { pub camera: Camera, pub size: [u32; 2], pub clock: f32, pub field: Option<(WeatherField, bool)>, pub is_on: bool, pub events: Vec<Event> }

pub fn step(input: &mut Input, read: &Read, assets: &Assets) -> Step {
    let (camera, size) = input.camera(read);
    let clock = input.f();
    let is_on = input.u() != 0;
    let field = (input.u() != 0).then(|| {
        let (branch, hour, jumps) = (u64::from(input.u()), input.u() as i32, input.u() != 0);
        let count = input.u();
        let kinds: Vec<(u32, usize)> = (0..count).map(|_| (input.u(), input.u() as usize)).collect();
        (WeatherField { branch, hour, kinds: kinds.into_iter().collect::<std::collections::BTreeMap<_, _>>().into() }, jumps)
    });
    let (names, lights) = (assets.m5_names(), assets.m5_lights());
    let events = (0..input.u()).map(|_| {
        let [key, particle, light, seed, hidden, ends] = std::array::from_fn(|_| input.u());
        let end = input.f();
        let numbers = input.many::<12>();
        let age = input.f();
        let definition = content_reader_mesh::mesh::EntityEvent {
            id: None, time: 0., node: String::new(), sound: None, keep_particle: false, trigger_once: false,
            light: (light != 0).then(|| lights[light as usize % lights.len()].clone()), particle: (particle != 0).then(|| names[particle as usize % names.len()].clone()),
        };
        let transform = content_reader_mesh::mesh::Transform { basis: [[numbers[0], numbers[1], numbers[2]], [numbers[3], numbers[4], numbers[5]], [numbers[6], numbers[7], numbers[8]]], translation: [numbers[9], numbers[10], numbers[11]] };
        viewer_models::entity_animation::m5_event(definition, transform, age, seed, u64::from(key), (ends != 0).then_some(end), hidden != 0)
    }).collect();
    Step { camera, size, clock, field, is_on, events }
}

pub struct Shown { pub packets: Packets, pub lights: Vec<Light>, pub sounds: Vec<SoundEvent> }

pub fn advance(pass: &mut Pass, assets: &Assets, step: Step, names: &mut Names) -> Shown {
    let Step { camera, size, clock, field, is_on, events } = step;
    if let Some((field, jumps)) = field { drop(pass.set_prepared(prepare(assets, field, camera, size), if jumps { Continuity::Reset } else { Continuity::Continue })) }
    pass.produce(camera.height, &Schedule::default(), is_on);
    let mut sounds = Vec::new();
    pass.sound_events(camera, size, clock, names, &mut sounds);
    pass.begin_frame(camera, size, &province_admission::views(camera, size), clock);
    let lights = pass.set_events(events);
    Shown { packets: pass.finish_frame(camera), lights, sounds }
}

pub fn assets(read: &Read) -> io::Result<Arc<Assets>> {
    let provinces = RegionProvinces::new(&read.regions, |province| read.land.definitions.contains_key(&province));
    read.layers.artwork("weather effects", |stack| Assets::load(stack, if stack.shows_visual_mods() { &read.art_rules } else { &read.rules }, [read.size.width, read.size.height], provinces.clone(), read.decode))
}

pub fn weather(out: &mut Out, read: &Read, input: &mut Input) -> io::Result<()> {
    let assets = assets(read)?;
    out.lines("withheld", &assets.withheld);
    out.lines("names", &assets.m5_names());
    out.lines("lights", &assets.m5_lights());
    for (name, words) in assets.m5_words() { out.words(&name, &words) }
    let (device, queue) = crate::card()?;
    for run in 0..input.u() {
        let mut pass = Pass::new(&device, 1, &queue, Arc::clone(&assets))?;
        let mut names = Names::default();
        for at in 0..input.u() {
            let shown = advance(&mut pass, &assets, step(input, read, &assets), &mut names);
            let mut words = shown.packets.m5_words();
            out.words(&format!("run {run} step {at}: particles"), &words);
            words.clear();
            for light in &shown.lights { words.extend(f(&[light.position[0], light.position[1], light.position[2], light.radius, light.color[0], light.color[1], light.color[2], light.intensity, light.falloff])) }
            out.words(&format!("run {run} step {at}: lights"), &words);
            let mut sounds: Vec<String> = shown.sounds.iter().map(|own| format!("{} {:?}", own.effect, f(&[own.position[0], own.position[1], own.position[2], own.age]))).collect();
            sounds.push(format!("moving {}", shown.packets.moving));
            sounds.extend(pass.warnings());
            out.lines(&format!("run {run} step {at}: sounds"), &sounds);
        }
    }
    let mut tiles = viewer_scene_base::pointlights::Tiles::default();
    let mut words = Vec::new();
    for _ in 0..input.u() {
        let (camera, _) = input.camera(read);
        let lights: Vec<Light> = (0..input.u()).map(|_| { let [x, y, z, radius, r, g, b, intensity, falloff] = input.many(); Light { position: [x, y, z], radius, color: [r, g, b], intensity, falloff } }).collect();
        tiles.rebuild(camera, &lights);
        words.extend(f(&tiles.grid));
        words.push(tiles.count as u32);
        words.extend(tiles.indices.chunks_exact(4).map(|cell| u32::from_le_bytes(cell.try_into().unwrap())));
        for row in &tiles.data[..tiles.count * 2] { words.extend(f(row)) }
    }
    out.words("light tiles", &words);
    Ok(())
}
