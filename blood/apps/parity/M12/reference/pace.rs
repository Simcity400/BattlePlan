use super::{Read, VIEW, lay, of_windows};
use crate::{pictures::Group, tell::{Teller, word}};
use std::{collections::BTreeMap, hint::black_box, io, time::Instant};
use viewer_gpu::{camera::{Camera, MapDefines, MapSize, Pose, Free, Lens, stored_tilt}, icon_tracks::{Head, IconAnchor, IconFamily}, province_map::HeightField, terrain_sight::TerrainSight};
use viewer_native_gui::{
    anchored::Shifts, free_icons::{self, Ground}, icon_windows::{Owner, Painted, Plan, PoolView}, lazy_icons::{self, LazyTextures}, native_gui::{self, Layout, lifecycle::{Instance, MapIconPool}},
    native_resources::Context, native_windows::NativeWindows, sprites::{self, Batch, WindowKey, WindowPool}, text,
};

/// Cycles of the processor that this thread took.
pub fn cycles() -> u64 {
    unsafe extern "system" { fn GetCurrentThread() -> isize; fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32; }
    let mut out = 0;
    unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut out) };
    out
}

/// Five rounds of `turns` calls each, after one round that is not counted.
fn time(out: &mut Vec<String>, what: &str, size: usize, turns: usize, mut call: impl FnMut(usize)) {
    let mut rounds = Vec::new();
    for round in 0..6 {
        let begin = cycles();
        for turn in 0..turns { call(round * turns + turn) }
        if round > 0 { rounds.push(((cycles() - begin) / turns as u64).to_string()) }
    }
    out.push(format!("time {what} {size} {}", rounds.join(" ")));
}

pub const WINDOWS: [&str; 6] = ["land_combat_mapicon", "naval_combat_mapicon", "air_base_mapicon", "resource_mapicon", "victory_point_mapicon", "raid_map_icon"];

fn place(at: usize) -> [i32; 2] { [(at * 53 % 1200) as i32, (at * 37 % 680) as i32] }
fn anchor(at: usize, camera: &Camera) -> IconAnchor { IconAnchor { world: [camera.center[0] + (at % 40) as f32 * 4.0 - 80.0, 12.0 + (at % 7) as f32, camera.center[1] + (at / 40) as f32 * 3.0], cutoff: 3000.0, family: IconFamily::Pins, moves: None } }

fn paint(batch: &mut Batch, layouts: &[Layout], count: usize, camera: &Camera, assets: &viewer_native_gui::gui_resources::GuiAssets<'_>) {
    batch.clear();
    for at in 0..count {
        batch.at_layer(sprites::layer(2, at as u32, 3));
        batch.at_anchor(Some(anchor(at, camera)));
        native_gui::draw(&layouts[at % layouts.len()], place(at), assets, batch).unwrap();
    }
}

pub fn pace(read: &Read, with_card: bool, out: &mut Vec<String>) -> io::Result<()> {
    let roots: Vec<_> = WINDOWS.iter().filter_map(|name| read.guis.template(name.as_bytes())).collect();
    let mut assets = of_windows(read, &roots);
    let fonts: Vec<Vec<u8>> = [&b"hoi_18mbs"[..], b"tahoma_60"].iter().map(|own| own.to_vec()).collect();
    assets.fonts.extend(fonts);
    for (kind, names) in [("s", &assets.sprites), ("f", &assets.fonts), ("t", &assets.textures)] { out.extend(names.iter().map(|name| format!("want {kind} {}", word(name)))) }
    let mut opened = Vec::new();
    for _ in 0..5 { let begin = Instant::now(); black_box(read.load(&assets)?); opened.push((begin.elapsed().as_nanos() / 1000).to_string()) }
    out.push(format!("time open {} {}", assets.sprites.len(), opened.join(" ")));
    let (gui, images) = read.load(&assets)?;
    let own = read.assets(&gui);
    let teller = Teller { images: &images, shift: 0 };
    let layouts: Vec<Layout> = roots.iter().filter_map(|root| lay(root, &own, 0.5).ok()).collect();
    for layout in &layouts { out.push("window".into()); out.extend(layout.parts.iter().map(|part| teller.part(part))) }
    let rules = content_reader_defines::defines::for_layers(&read.layers)?;
    let size = MapSize { width: read.size[0], height: read.size[1] };
    let placed = Camera { center: [1500.0, 900.0], height: 400.0, map: size, defines: MapDefines::load(&rules, stored_tilt(23.0))?, pose: Pose::Map };
    let near = Camera { center: [1501.0, 900.5], ..placed };
    let viewport = [1280, 720];
    let at = Head { hour: 0, fraction: 0.0 };
    let heights: Vec<u8> = (0..size.width as usize * size.height as usize).map(|at| { let (x, y) = (at % size.width as usize, at / size.width as usize); (96 + (x / 40 * 37 + y / 40 * 91) % 60) as u8 }).collect();
    let field = HeightField { width: size.width, height: size.height, values: &heights };
    let sight = TerrainSight::new(&field);
    for count in [40, 200, 800] {
        let turns = 6000 / count;
        let mut batch = Batch::default();
        time(out, "paint", count, turns, |_| paint(&mut batch, &layouts, count, &placed, &own));
        // As the layers do it: a window that stands keeps its quads.
        let mut painted: Painted<u32, Option<IconAnchor>> = Painted::default();
        time(out, "paint_kept", count, turns, |_| {
            batch.clear();
            for icon in 0..count {
                let own_anchor = Some(anchor(icon, &placed));
                batch.at_anchor(own_anchor);
                let layer = sprites::layer(2, icon as u32, 3);
                batch.at_layer(layer);
                painted.paint(WindowKey::new(WindowPool::LandCombat, 0, icon as u64), icon as u32, 1, place(icon), layer, own_anchor, &mut batch, |batch| native_gui::draw(&layouts[icon % layouts.len()], place(icon), &own, batch)).unwrap();
            }
            painted.finish();
        });
        paint(&mut batch, &layouts, count, &placed, &own);
        let mut shifts = Shifts::default();
        time(out, "move", count, turns * 4, |turn| { black_box(shifts.move_to(&mut batch, &placed, if turn % 2 == 0 { &near } else { &placed }, viewport, VIEW, at, false).unwrap()); });
        let mut free = Camera { pose: Pose::Free(Free { roll: 0.0, ..Free::new(0.1, -0.9, Lens { fov_y: 0.8, near: 1.0, far: 900.0 }) }), height: 120.0, center: [1500.0, 860.0], ..placed };
        let mut shown = Batch::default();
        let ground = Ground { field, sight: &sight };
        time(out, "looks", count, turns, |turn| { free.center[0] = 1500.0 + (turn % 9) as f32 * 0.1; black_box(free_icons::present(&free, viewport, 1.0, Some(&ground), &batch, at, &mut shown)); });
    }
    let interface = viewer_native_gui::sprites::Interface::load(&read.layers, read.decode)?;
    let font = text::load(&read.layers, &interface, "tahoma_60", "english", &mut Vec::new())?;
    let names: Vec<String> = (0..300).map(|at| format!("Oberbefehl der {at}. Heeresgruppe von Ägypten")).collect();
    time(out, "labels", names.len(), 40, |_| for name in &names { black_box((text::measure(&font, name), text::layout_truncated(&font, name, [10.0, 20.0], text::Align::Centre, Some(400.0), true, [1.0; 4]))); });
    let native = NativeWindows::of(read.guis.clone())?;
    for (what, bump) in [("pool_stands", false), ("pool_moves", true)] {
        let count = 150usize;
        let mut view: PoolView<u32> = PoolView::default();
        view.set_resources_stamp(Some(1));
        let mut version = 0u32;
        time(out, what, count, 40, |turn| {
            if bump { version += 1 }
            let owners: Vec<Owner> = (0..count).map(|id| Owner { id: id as u32, screen: [(id * 53 % 1200) as f32 + (turn % 3) as f32, (id * 37 % 680) as f32], dirty: false }).collect();
            let context = Context { resources: &own, windows: &native, viewport: VIEW, time: Some(1.0 + turn as f32 * 0.016) };
            let plan = Plan { name: "resource_mapicon", kind: MapIconPool::Resource, alignment: 0x12, owners: &owners };
            let mut told = BTreeMap::new();
            view.present_recorded(&context, &plan, Box::new(|_, _| Ok(())), |owner, _, instance: &mut Instance, root| { if let Some(text) = root.children.iter().find(|own| own.text_box().is_some()) { instance.set_text(root, text, &format!("{}", owner + version), &own)? } Ok(()) }, |owner| *owner + version, false, &mut told);
        });
    }
    let shared = std::sync::Arc::new(read.layers.clone());
    let keys: Vec<String> = ["GER", "ENG", "FRA", "ITA", "SOV", "USA", "JAP", "POL", "SPR", "SWE", "NOR", "DEN", "HOL", "BEL", "ROM", "HUN", "BUL", "GRE", "TUR", "YUG"].iter().flat_map(|tag| ["", "_FASCISM", "_COMMUNISM", "_DEMOCRATIC", "_NEUTRALITY"].iter().map(move |own| format!("{tag}{own}"))).collect();
    let mut rounds = Vec::new();
    for _ in 0..5 {
        let lazy = LazyTextures::new();
        lazy.set_background(false);
        let set = content_reader_gui::flags::FlagSet::Normal;
        let begin = Instant::now();
        let flags = lazy_icons::flag_set(&shared, set, set.cell(&rules)?, |_| {}, &lazy)?;
        for key in &keys { let _ = flags.get(key); }
        lazy.settle();
        rounds.push((begin.elapsed().as_nanos() / 1000).to_string());
    }
    out.push(format!("time flags {} {}", keys.len(), rounds.join(" ")));
    if with_card { on_card(read, &assets, &layouts, &placed, &near, out)? }
    Ok(())
}

fn on_card(read: &Read, assets: &viewer_native_gui::native_gui::Assets, layouts: &[Layout], placed: &Camera, near: &Camera, out: &mut Vec<String>) -> io::Result<()> {
    let card = crate::pictures::open()?;
    let mut group = Group::open(&card, read, assets)?;
    for count in [40, 200, 800] {
        let turns = 2400 / count;
        let mut batch = Batch::default();
        { let own = read.assets(&group.gui); paint(&mut batch, layouts, count, placed, &own) }
        let mut shifts = Shifts::default();
        let (device, queue) = (&card.device, &card.queue);
        let mut upload = |batch: &Batch| {
            let arena = shader_pipeline::gpu::Arena::new(device);
            group.pass.sync(device, queue);
            group.pass.upload(device, queue, &arena, batch, [1280, 720], 1.0);
            arena.flush(queue);
            queue.submit(group.pass.bake_buffers());
        };
        // A picture of a drag: the icons are moved, and all goes to the card again. The moving is in it on both sides.
        time(out, "drag", count, turns, |turn| { shifts.move_to(&mut batch, placed, if turn % 2 == 0 { near } else { placed }, [1280, 720], VIEW, Head { hour: 0, fraction: 0.0 }, false).unwrap(); upload(&batch); });
    }
    // Another hour: all windows are painted anew, and the picture goes to the card. The app keeps the quads of windows that stand.
    for (what, keeps) in [("hour", false), ("hour_kept", true)] { for count in [40, 200, 800] {
        let mut batch = Batch::default();
        let mut painted: Painted<u32, Option<IconAnchor>> = Painted::default();
        time(out, what, count, 1200 / count, |_| {
            {
                let own = read.assets(&group.gui);
                if keeps {
                    batch.clear();
                    for icon in 0..count { let (own_anchor, layer) = (Some(anchor(icon, placed)), sprites::layer(2, icon as u32, 3)); batch.at_anchor(own_anchor); batch.at_layer(layer); painted.paint(WindowKey::new(WindowPool::LandCombat, 0, icon as u64), icon as u32, 1, place(icon), layer, own_anchor, &mut batch, |batch| native_gui::draw(&layouts[icon % layouts.len()], place(icon), &own, batch)).unwrap(); }
                    painted.finish();
                } else { paint(&mut batch, layouts, count, placed, &own) }
            }
            let (device, queue) = (&card.device, &card.queue);
            let arena = shader_pipeline::gpu::Arena::new(device);
            group.pass.sync(device, queue);
            group.pass.upload(device, queue, &arena, &batch, [1280, 720], 1.0);
            arena.flush(queue);
            queue.submit(group.pass.bake_buffers());
        });
    } }
    Ok(())
}
