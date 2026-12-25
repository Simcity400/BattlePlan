use crate::{Read, crowd::{self, MARGIN}, input::Input, pictures};
use std::{alloc::{GlobalAlloc, Layout}, io, sync::atomic::{AtomicU64, Ordering::Relaxed}, time::Instant};
use viewer_gpu::{frame::FrameConstants, gpu_contract::{SeaBed, Targets}, province_admission::views};
use viewer_models::{GameCull, ModelFrame, ModelPass, NativeObjectConstants, NativeQueue};
use viewer_scene_base::pointlights::{PointLightMaps, Tiles};

struct Counted;
static HEAP: engine_heap::SegmentHeap = engine_heap::SegmentHeap;
static TAKEN: AtomicU64 = AtomicU64::new(0);
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 { TAKEN.fetch_add(1, Relaxed); unsafe { HEAP.alloc(layout) } }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) { unsafe { HEAP.dealloc(at, layout) } }
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 { TAKEN.fetch_add(1, Relaxed); unsafe { HEAP.realloc(at, layout, size) } }
}
#[global_allocator]
static MEMORY: Counted = Counted;

pub struct Stops { at: u64, taken: u64, line: String }
fn ticks() -> u64 { unsafe { std::arch::x86_64::_rdtsc() } }
impl Stops {
    pub fn new() -> Self { Self { at: ticks(), taken: TAKEN.load(Relaxed), line: String::new() } }
    pub fn begin(&mut self) { self.taken = TAKEN.load(Relaxed); self.at = ticks() }
    pub fn stop(&mut self) {
        let (at, taken) = (ticks(), TAKEN.load(Relaxed));
        self.line += &format!(" {} {}", at - self.at, taken - self.taken);
        self.begin();
    }
}

fn held() -> usize {
    if std::env::var_os("M9_HELD").is_none() { return 0 }
    engine_heap::return_freed();
    engine_heap::committed().unwrap_or(0)
}

/// What a picture costs, step by step: the ticks of the processor and how often memory was taken for placing the figures, moving them on,
/// making the draws of all cameras, and recording them. `M9_POSES=apart` leaves the poses to the app's worker.
pub fn cost(read: &Read, input: &mut Input) -> io::Result<Vec<String>> {
    let (device, queue) = crate::card()?;
    let still = pictures::relief(read, &device, &queue)?;
    let own = |name: &str| &still[name].view;
    let hour = pictures::hour_pictures(input, &device, &queue)?;
    let [snow_mud, _, intel, gradient1, gradient2, secondary] = std::array::from_fn(|at| &hour[at].view);
    let samples: Vec<u32> = input.words();
    let map = [read.size.width, read.size.height];
    let arena = shader_pipeline::gpu::Arena::new(&device);
    let apart = std::env::var("M9_POSES").is_ok_and(|own| own == "apart");
    let mut out = Vec::new();
    let (begun, clock) = (ticks(), Instant::now());
    for turn in 0..input.u() {
        let before = held();
        let begun = (ticks(), TAKEN.load(Relaxed));
        let mut unsaid = Vec::new();
        let mut scene = crowd::scene(read, input, &mut unsaid)?;
        out.push(format!("load {turn} {} {}", ticks() - begun.0, TAKEN.load(Relaxed) - begun.1));
        let read_all = held();
        scene.applies = false;
        let samples = samples[scene.quality];
        for kind in &mut scene.kinds { kind.pass.settle_builds(true); kind.pass.pose_on_the_frame(!apart); kind.pass.warm_pipelines(&device, map, samples) }
        let (mut jobs, mut worker) = (viewer_models::poses::Jobs::default(), viewer_models::poses::Worker::new());
        let mut targets: Option<([u32; 2], Targets)> = None;
        for at in 0..scene.steps {
            let step = crowd::step(read, &mut scene, input);
            let (camera, size) = (step.camera, step.size);
            if targets.as_ref().is_none_or(|(held, _)| *held != size) { targets = Some((size, Targets::new(&device, size, size, samples, SeaBed::Full))) }
            let targets = &targets.as_ref().unwrap().1;
            let mut tiles = Tiles::default();
            tiles.rebuild(camera, &[]);
            let mut light_maps = PointLightMaps::new(&device, &queue)?;
            light_maps.write(&queue, &tiles);
            let ground = camera.visible_ground(size, MARGIN);
            let shown = viewer_gpu::line_lod::wrap_offsets(ground, camera.map.x());
            let cull = Some(GameCull::of(&camera, size));
            let actor_views = views(camera, size);
            let actors: Vec<FrameConstants> = actor_views.iter().map(|own| pictures::frame(*own, size, step.clocks, step.fog)).collect();
            let grid = bytemuck::bytes_of(&tiles.grid);
            let around = [snow_mud, intel, own("FOWNoise"), own("ReflectionCubeMap"), &light_maps.indices.view, &light_maps.data.view, gradient1, gradient2, secondary, own("SpecularMap")];
            let mut encoder = device.create_command_encoder(&Default::default());
            drop(viewer_gpu::shader_scene::surface_pass_with_load(&mut encoder, targets, "clear", Default::default(), true));
            let actor_camera = actor_views[0];
            let actor_offsets: Vec<f32> = actor_views.iter().map(|own| actor_camera.center[0] - own.center[0]).collect();
            let actor_seen = actor_camera.visible_ground(size, MARGIN);
            arena.reset();
            let mut stops = Stops::new();
            for kind in &mut scene.kinds { kind.apply() }
            stops.stop();
            if apart && let Some(made) = worker.take(&mut jobs) { for kind in &mut scene.kinds { kind.pass.take_poses(&made) } }
            for kind in &mut scene.kinds {
                if kind.label != 2 && kind.label != 6 { kind.pass.animate(step.clocks[1], None, &[0.]) } else { kind.pass.animate(step.clocks[1], ground, &shown) }
                kind.pass.set_cull(cull, cull);
            }
            if apart && worker.free() { for kind in &scene.kinds { kind.pass.pose_jobs(&mut jobs, ground, &shown) } worker.give(&mut jobs) }
            stops.stop();
            for kind in &mut scene.kinds { kind.pass.make_field_resident(&device, &queue)? }
            let mut object = NativeObjectConstants::default();
            let one: Vec<[&[u8]; 1]> = actors.iter().map(|own| [bytemuck::bytes_of(own)]).collect();
            let mut all = Vec::new();
            for queue_now in [NativeQueue::Regular, NativeQueue::Alternate] { for view in 0..actor_views.len() {
                object.begin();
                let mut lists = Vec::new();
                for kind in &scene.kinds {
                    if !kind.pass.has_instances() { continue }
                    let frame = ModelFrame { camera: actor_camera, offsets: &actor_offsets[view..view + 1], visible: actor_seen, seen: actor_seen, alpha: 1. };
                    lists.push((&kind.pass, kind.pass.prepare_kept(&arena, frame, pictures::inputs(samples, &one[view], grid, around), queue_now, &mut object)?));
                }
                all.push(lists);
            } }
            arena.flush(&queue);
            stops.stop();
            for lists in &all { ModelPass::encode_native(lists, targets, &mut encoder) }
            stops.stop();
            let drawn: usize = scene.kinds.iter().map(|kind| kind.placed).sum();
            for lists in all { for (pass, list) in lists { pass.recycle_kept(list) } }
            queue.submit([encoder.finish()]);
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            out.push(format!("cost {turn} {at} {drawn}{}", stops.line));
        }
        out.push(format!("held {turn} {before} {read_all} {}", held()));
    }
    out.push(format!("rate {} {}", ticks() - begun, clock.elapsed().as_nanos()));
    Ok(out)
}
