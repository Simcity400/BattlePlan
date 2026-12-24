use crate::{Read, input::Input};
use std::{collections::{BTreeMap, BTreeSet}, io, sync::Arc};
use content_reader_mesh::mesh::MeshProducts as _;
use viewer_gpu::camera::Camera;
use viewer_models::{GameCull, ModelInstance, ModelLibrary, ModelPass, entity_animation::{self as play, Clock, Phase, Request}, m9};

pub const LABELS: [&str; 7] = ["map frame", "city sprawl", "map buildings", "unit models", "railway bridges", "flying aircraft", "supply trains"];
const PLAYS: [u32; 13] = [play::IDLE, play::MOVE, play::ATTACK, play::DEFEND, play::RETREAT, play::SUPPORT, play::TRAINING, play::TRAIN, play::BUILDING_IDLE, play::BUILDING_DAMAGED, play::AMBIENT_IDLE, play::STOPPED, play::DEFAULT_STATE];

pub struct Kind { pub label: usize, pub names: Vec<String>, pub library: ModelLibrary, pub pass: ModelPass, pub placed: usize, pub refused: BTreeMap<String, u64>, pub next: Option<(Vec<(usize, ModelInstance)>, f32)> }

pub struct Scene { pub quality: usize, pub states: Vec<String>, pub kinds: Vec<Kind>, pub steps: u32, pub applies: bool }

pub fn scene(read: &Read, input: &mut Input, out: &mut Vec<String>) -> io::Result<Scene> {
    let quality = input.u() as usize;
    let states = input.texts();
    let roster = read.layers.descriptor_roster()?;
    let mut kinds = Vec::new();
    for _ in 0..input.u() {
        let label = input.u() as usize;
        let names = input.texts();
        let mut warnings = Vec::new();
        let library = ModelLibrary::load(&read.layers, read.decode, roster.descriptor_job().view(), &names, &mut warnings)?;
        out.extend(warnings.into_iter().map(|(_, why)| format!("said {why}")));
        let mut pass = ModelPass::new(&library, LABELS[label]);
        pass.pose_on_the_frame(true);
        kinds.push(Kind { label, names, library, pass, placed: 0, refused: BTreeMap::new(), next: None });
    }
    Ok(Scene { quality, states, kinds, steps: input.u(), applies: true })
}

impl Kind {
    pub fn apply(&mut self) { if let Some((placed, tile)) = self.next.take() { self.pass.update_placed(placed, tile) } }
    fn slot(&self, at: u32) -> Option<usize> { self.library.slot(&self.names[at as usize]) }
}

fn figure(kind: &Kind, states: &[String], input: &mut Input) -> Option<(usize, ModelInstance)> {
    let at = input.u();
    let position = input.many::<3>();
    let [rotation, scale, pitch] = input.many();
    let train_clip = input.many::<4>();
    let [code, state, intro, seed, identity, epoch] = std::array::from_fn(|_| input.u());
    let phase = input.f();
    let flags = input.u();
    let animation = match code {
        13 => play::named_stage(&states[state as usize], (intro != 0).then(|| states[intro as usize - 1].as_str())),
        14 => play::named_request(&states[state as usize]),
        other => PLAYS[other as usize],
    };
    let native_flags = (flags & 1) * 8 + (flags >> 1 & 1) + (flags >> 2 & 1) * 2;
    kind.slot(at).map(|slot| (slot, ModelInstance { position, rotation, scale, pitch, train_clip, animation, animation_seed: seed, animation_phase: phase, animation_epoch: epoch, animation_identity: identity, native_flags, ..Default::default() }))
}

pub struct Step { pub camera: Camera, pub size: [u32; 2], pub clocks: [f32; 4], pub fog: bool, pub lights: Vec<[f32; 9]>, pub shadows: bool }

pub fn step(read: &Read, scene: &mut Scene, input: &mut Input) -> Step {
    let (camera, size) = input.camera(read);
    let clocks = input.many::<4>();
    let fog = input.u() != 0;
    let lights = (0..input.u()).map(|_| input.many::<9>()).collect();
    let shadows = input.u() != 0;
    let applies = scene.applies;
    let Scene { states, kinds, .. } = scene;
    for kind in kinds {
        let placing = input.u() != 0;
        let mut placed = Vec::new();
        let mut tile = 0.;
        if placing {
            tile = input.f();
            for _ in 0..input.u() { placed.extend(figure(kind, states, input)) }
        }
        let hidden: BTreeSet<_> = (0..input.u()).map(|_| [input.u(), input.u(), input.u()]).filter_map(|[at, seed, identity]| kind.slot(at).map(|slot| (slot, seed, identity))).collect();
        let requests: Vec<Request> = (0..input.u()).map(|_| { let time = input.f(); let has = input.u() != 0; let phase = input.f(); Request { time, phase_time: has.then_some(phase), state: states[input.u() as usize].clone() } }).collect();
        let mut clocks_of = BTreeMap::new();
        for _ in 0..input.u() {
            let [at, seed, identity, since] = std::array::from_fn(|_| input.u());
            let time = input.f();
            let phased = input.u() != 0;
            let phase = input.f();
            let [advances, first, count] = std::array::from_fn(|_| input.u());
            let instance = figure(kind, states, input);
            let Some((_, instance)) = instance else { continue };
            let slot = kind.slot(at).unwrap();
            clocks_of.insert((slot, seed, identity), Clock { time: if since != 0 { clocks[1] - time } else { time }, phase: phased.then_some(Phase { time: phase, root_advances_hidden: advances != 0, instance }), requests: Arc::new(requests[first as usize..(first + count) as usize].to_vec()) });
        }
        kind.pass.set_hidden(hidden);
        if placing { kind.placed = placed.len(); kind.next = Some((placed, tile)) }
        if applies { kind.apply() }
        kind.pass.set_clocks(clocks_of);
    }
    Step { camera, size, clocks, fog, lights, shadows }
}

pub const MARGIN: f32 = 16.;

pub fn crowds(read: &Read, input: &mut Input) -> io::Result<Vec<String>> {
    let mut out = Vec::new();
    for turn in 0..input.u() {
        out.push(format!("scene {turn}"));
        let mut scene = scene(read, input, &mut out)?;
        for at in 0..scene.steps {
            let own = step(read, &mut scene, input);
            out.push(format!("step {at}"));
            let ground = own.camera.visible_ground(own.size, MARGIN);
            let offsets = viewer_gpu::line_lod::wrap_offsets(ground, own.camera.map.x());
            for kind in &mut scene.kinds {
                let everywhere = kind.label != 2 && kind.label != 6;
                if everywhere { kind.pass.animate(own.clocks[1], None, &[0.]) } else { kind.pass.animate(own.clocks[1], ground, &offsets) }
                m9::happened(&kind.pass, &mut out);
                let cull = Some(GameCull::of(&own.camera, own.size));
                kind.pass.set_cull(cull, cull);
                m9::looks(&kind.pass, &own.camera, &offsets, if kind.label == 0 { None } else { ground }, &mut kind.refused, &mut out);
                out.extend(kind.refused.iter().map(|(why, count)| format!("Map shader {}: {count} {why}", LABELS[kind.label])));
            }
        }
    }
    Ok(out)
}

pub fn ways(read: &Read, input: &mut Input) -> Vec<String> {
    use viewer_models::motion_view::MotionView;
    let mut out = Vec::new();
    for _ in 0..input.u() {
        let (camera, size) = input.camera(read);
        let (a, b) = (input.many::<3>(), input.many::<3>());
        let [height, bound, cull, scale, x, y, z] = input.many();
        let seed = input.u();
        let mut reach = m9::reach(height, bound, cull, scale, [x, y, z]);
        let view = MotionView::new(&camera, size);
        let first = view.passage(a, b, reach);
        reach.enclose(m9::reach(bound, height, cull * 0.5, 1., [z, y, x]));
        let mut times = Vec::new();
        view.times([(1., a), (2.5, b), (3., a)], reach, |from, to| times.extend([from.to_bits(), to.to_bits()]));
        let mut random = play::Random::from_counter(seed);
        out.push(format!("{:?} {times:?} {} {} {:08x}", first.map(|own| own.map(f32::to_bits)), random.next_word(), random.next_word(), viewer_models::hash_rotation(seed).to_bits()));
    }
    out
}

/// The table around the map: what it says, and thirty runs of cameras, clocks and impacts.
pub fn table(read: &Read, input: &mut Input) -> io::Result<Vec<String>> {
    use viewer_models::strike_effects::{Effect, Impact, Impacts, Presentation};
    let mut out = Vec::new();
    let (assets, warnings) = frame_assets(read)?;
    out.extend(warnings.into_iter().map(|why| format!("said {why}")));
    for slot in 0..assets.library.meshes.len() { m9::describe(&assets.library, slot, &mut out) }
    for run in 0..input.u() {
        out.push(format!("run {run}"));
        let mut pass = ModelPass::new(&assets.library, LABELS[0]);
        pass.pose_on_the_frame(true);
        let mut refused = BTreeMap::new();
        let mut ambient = assets.presentation.clone();
        let mut strikes = Presentation::new(assets.strikes.clone());
        for at in 0..input.u() {
            let (camera, size) = input.camera(read);
            let time = input.f();
            let [shows_table, nuclear, bombs, missiles] = std::array::from_fn(|_| input.u() != 0);
            for which in 0..2 {
                let count = input.u();
                let reset = input.u() != 0;
                let impacts: Vec<Impact> = (0..count).map(|_| {
                    let [id, province, effect] = std::array::from_fn(|_| input.u());
                    let position = input.many::<3>();
                    Impact { id: u64::from(id), province, effect: [Effect::Nuclear, Effect::Thermonuclear, Effect::CriticalBombardment, Effect::MissileExplosion][effect as usize], position, bounds: input.many::<4>() }
                }).collect();
                if which == 0 { strikes.receive([&Impacts { impacts, refused: Vec::new() }], reset, time) } else { strikes.receive_explosions(&impacts, time) }
            }
            let (impacts, clocks) = strikes.update(camera, size, time, |key| pass.root_play_position(key));
            let mut placed = ambient.update(camera, size, time);
            let key = |(mesh, instance): &(usize, ModelInstance)| { let (seed, identity) = instance.animation_key(); (*mesh, seed, identity) };
            let mut hidden: BTreeSet<_> = placed.iter().filter(|_| !shows_table).map(key).collect();
            hidden.extend(impacts.iter().map(key).filter(|key| strikes.effect(*key).is_some_and(|effect| !match effect { Effect::CriticalBombardment => bombs, Effect::MissileExplosion => missiles, _ => nuclear })));
            pass.set_hidden(hidden);
            placed.extend(impacts);
            out.push(format!("step {at} figures={} seen={}", placed.len(), strikes.visible_effect(camera, size, |effect| match effect { Effect::CriticalBombardment => bombs, Effect::MissileExplosion => missiles, _ => nuclear })));
            pass.update_placed(placed, 256.);
            pass.set_clocks(clocks);
            pass.animate(time, None, &[0.]);
            m9::happened(&pass, &mut out);
            let cull = Some(GameCull::of(&camera, size));
            pass.set_cull(cull, cull);
            let ground = camera.visible_ground(size, MARGIN);
            m9::looks(&pass, &camera, &viewer_gpu::line_lod::wrap_offsets(ground, camera.map.x()), None, &mut refused, &mut out);
            out.extend(refused.iter().map(|(why, count)| format!("Map shader {}: {count} {why}", LABELS[0])));
        }
    }
    Ok(out)
}

pub fn frame_assets(read: &Read) -> io::Result<(viewer_world::mapframe::FrameAssets, Vec<String>)> {
    let loader = map_content::loader::Loader::new(&read.layers);
    let triggers = map_content::loader::TriggerLoader::new(&read.layers, None);
    let dlcs = triggers.dlcs()?;
    let aliases = Arc::new(triggers.tag_aliases()?);
    let names = content_reader_script::trigger_keys::TriggerNames::default();
    drop(loader);
    read.layers.artwork("map frame", |stack| {
        let mut warnings = Vec::new();
        let facts = dashboard_text::triggers::ContentFacts::content_only(&dlcs, &names, &aliases);
        viewer_world::mapframe::FrameAssets::load(stack, read.decode, facts, &mut warnings).map(|own| (own, warnings))
    })
}
