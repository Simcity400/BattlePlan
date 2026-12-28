use super::{Dice, Read};
use crate::tell::{Line, Teller, word};
use std::time::{Duration, Instant};
use viewer_gpu::{
    camera::{Camera, Free, Lens, MapDefines, MapSize, Pose, stored_tilt},
    icon_tracks::{Head, IconAnchor, IconFamily, Place, Track},
    province_map::HeightField,
    terrain_sight::TerrainSight,
};
use viewer_native_gui::{
    anchored::Shifts,
    frame_head::{self, FrameHead},
    free_icons::{self, Ground},
    icon_windows,
    native_effects::Blend,
    sprites::{self, Batch, Exact, NO_TEXTURE, Quad},
    tooltip_state::{Explicit, HoverState, TooltipDefines, TooltipPosition},
};

const FAMILIES: [IconFamily; 5] = [IconFamily::Pins, IconFamily::Bases, IconFamily::Raids, IconFamily::Labels, IconFamily::Columns];

fn quad(dice: &mut Dice) -> Quad {
    let at = [dice.between(-60.0, 1900.0), dice.between(-60.0, 1000.0)];
    let exact = (dice.below(3) == 0).then(|| Exact { native: None, corners: [[at[0], at[1]], [at[0] + 20.0, at[1]], [at[0] + 20.0, at[1] + 9.0], [at[0], at[1] + 9.0]], uv: [[0.0; 2]; 4], scissor: (dice.below(2) == 0).then_some([3, 4, 1500, 900]), technique: 0, blend: Blend::Off, samplers: 0, lod_bias: [0.0; 3], second: None, masking: None, offsets: [0.0; 4], inputs: [0.0; 4], second_color: [0.0; 4] });
    Quad { texture: NO_TEXTURE, rect: [at[0], at[1], dice.between(4.0, 90.0), dice.between(4.0, 40.0)], uv: [0.0, 0.0, 1.0, 1.0], color: [1.0; 4], rotation: None, layer: 0, shade: 0.0, exact, anchor: None, present: None, zoom: None }
}

fn fill(batch: &mut Batch, lines: &mut Vec<String>, dice: &mut Dice, around: [f32; 2], spread: f32, width: f32) {
    let mut anchors = Vec::new();
    for _ in 0..12 {
        let world = [(around[0] + dice.between(-spread, spread)).rem_euclid(width), dice.between(0.0, 30.0), around[1] + dice.between(-spread, spread)];
        let mut anchor = IconAnchor { world, cutoff: dice.between(200.0, 1500.0), family: FAMILIES[dice.below(5) as usize], moves: None };
        let mut line = Line::new("anchor");
        line.f(&world); line.f(&[anchor.cutoff]); line.raw(&format!("{:?}", anchor.family));
        if dice.below(3) == 0 {
            let places: Vec<Place> = (0..3).map(|at| Place { hour: 100 + at * 5, at: [world[0] + at as f32 * dice.between(-3.0, 3.0), world[1], world[2] + dice.between(-2.0, 2.0)] }).collect();
            line.n(places.len());
            for place in &places { line.i(&[place.hour]); line.f(&place.at) }
            anchor.moves = Some(batch.add_track(Track::new(&places, width)));
        } else { line.n(0) }
        lines.push(line.0);
        anchors.push(anchor);
    }
    let teller = Teller { images: &[], shift: 0 };
    for icon in 0..20u32 {
        let anchor = if dice.below(6) == 0 { None } else { Some(dice.below(12) as usize) };
        lines.push(format!("icon {} {}", icon, anchor.map_or(-1, |at| at as i32)));
        batch.at_layer(sprites::layer(dice.below(5) as i8, icon, 1));
        batch.at_anchor(anchor.map(|at| anchors[at]));
        for _ in 0..1 + dice.below(3) { let own = quad(dice); lines.push(teller.quad(&own)); batch.push(own) }
    }
}

fn camera_line(name: &str, own: &Camera) -> String {
    let mut line = Line::new(name);
    line.f(&own.center); line.f(&[own.height]);
    match own.pose { Pose::Map => line.raw("map"), Pose::Free(free) => { line.raw("free"); line.f(&[free.yaw, free.pitch, free.roll, free.lens.fov_y, free.lens.near, free.lens.far]) } }
    line.0
}

fn told(batch: &Batch, out: &mut Vec<String>) {
    let teller = Teller { images: &[], shift: 0 };
    out.extend(batch.quads.iter().map(|own| teller.quad(own)));
}

pub fn moves(read: &Read, out: &mut Vec<String>) -> std::io::Result<()> {
    let rules = content_reader_defines::defines::for_layers(&read.layers)?;
    let defines = MapDefines::load(&rules, stored_tilt(23.0))?;
    let size = MapSize { width: read.size[0], height: read.size[1] };
    let (width, height) = (read.size[0], read.size[1]);
    let mut dice = Dice(5);
    let heights: Vec<u8> = (0..width as usize * height as usize).map(|at| { let (x, y) = (at % width as usize, at / width as usize); (96 + (x / 40 * 37 + y / 40 * 91) % 60) as u8 }).collect();
    let field = HeightField { width, height, values: &heights };
    let sight = TerrainSight::new(&field);
    for turn in 0..160 {
        let free = turn % 4 == 3;
        let center = [dice.between(0.0, width as f32), dice.between(300.0, height as f32 - 300.0)];
        let mut placed = Camera { center, height: dice.between(120.0, 1400.0), map: size, defines, pose: Pose::Map };
        if free { placed.pose = Pose::Free(Free { roll: 0.0, ..Free::new(dice.between(-3.0, 3.0), dice.between(-1.2, -0.2), Lens { fov_y: 0.8, near: 1.0, far: 900.0 }) }); placed.height = dice.between(20.0, 200.0) }
        let viewport = [1920, 1080];
        let extent = if turn % 5 == 0 { [1536, 864] } else { [1920, 1080] };
        let mut batch = Batch::default();
        out.push(format!("scene {turn}"));
        let mut lines = Vec::new();
        fill(&mut batch, &mut lines, &mut dice, center, if free { 160.0 } else { placed.height }, width as f32);
        out.append(&mut lines);
        out.push(camera_line("placed", &placed));
        out.push("told".into());
        told(&batch, out);
        let mut shifts = Shifts::default();
        let mut camera = placed;
        for step in 0..5 {
            let at = Head { hour: 98 + step * 3, fraction: dice.unit() };
            let reach = dice.between(0.0, placed.height * 0.02);
            camera.center = [camera.center[0] + dice.between(-reach, reach), camera.center[1] + dice.between(-reach, reach)];
            let zoom = turn % 3 == 1 || free;
            if zoom && !free { camera.height = placed.height * dice.between(0.97, 1.03) }
            if step == 4 && turn % 7 == 0 { camera.height *= 1.5 }
            if let Pose::Free(own) = &mut camera.pose { own.yaw += dice.between(-0.02, 0.02); camera.center = placed.center }
            out.push(camera_line("camera", &camera));
            out.push(format!("head {} {:08x} {} {} {}", at.hour, at.fraction.to_bits(), i32::from(zoom), extent[0], extent[1]));
            let moved = if zoom { shifts.move_to_zoom(&mut batch, &placed, &camera, viewport, extent, at, false) } else { shifts.move_to(&mut batch, &placed, &camera, viewport, extent, at, false) };
            match moved { Ok(moved) => { out.push(format!("moved {} {} {} {} {} {} {:?} {} {} {} {} {:08x}", moved.anchors, moved.anchors_moved, moved.movers, moved.movers_still, moved.step_max, moved.quads, moved.steps, moved.travel_milli, moved.tracked, moved.before_samples, moved.past_samples, shifts.largest().to_bits())); told(&batch, out) } Err(why) => out.push(format!("refused {}", word(why.why().as_bytes()))) }
            for family in FAMILIES { for icon in [0u32, 7, 13] { if let Some(own) = shifts.of(family, sprites::layer(2, icon, 4)) { out.push(format!("of {family:?} {icon} {} {}", own[0], own[1])) } } }
        }
        let mut shown = Batch::default();
        let ground = Ground { field, sight: &sight };
        let at = Head { hour: 104, fraction: 0.25 };
        for ground in [None, Some(&ground)] {
            let looks = free_icons::present(&camera, viewport, if turn % 5 == 0 { 1.25 } else { 1.0 }, ground, &batch, at, &mut shown);
            out.push(format!("presented {}", looks.is_empty()));
            told(&shown, out);
            for family in FAMILIES { for icon in 0..20 { if let Some((point, rank)) = looks.hit(family, sprites::layer(2, icon, 4), [300.0, 200.0]) { out.push(format!("hit {family:?} {icon} {:08x} {:08x} {rank}", point[0].to_bits(), point[1].to_bits())) } } }
        }
    }
    small(read, out, &mut dice)
}

fn small(read: &Read, out: &mut Vec<String>, dice: &mut Dice) -> std::io::Result<()> {
    let rules = content_reader_defines::defines::for_layers(&read.layers)?;
    let tips = TooltipDefines::read(&rules)?;
    out.push(format!("tips {:?} {:?}", tips.offsets, tips.timing.map(f32::to_bits)));
    for turn in 0..4000 {
        let point = [dice.between(-100.0, 2000.0), dice.between(-100.0, 1200.0)];
        let size = [dice.below(500) as i32, dice.below(300) as i32];
        let viewport = [1000 + dice.below(1000) as i32, 600 + dice.below(500) as i32];
        let alignment = dice.below(0x40) as u8;
        let at = icon_windows::point(point, size, alignment);
        out.push(format!("point {:08x} {:08x} {} {} {} {} {alignment} = {} {} {} {}", point[0].to_bits(), point[1].to_bits(), size[0], size[1], viewport[0], viewport[1], at[0], at[1], icon_windows::rectangle_inside(at, size, viewport), icon_windows::rectangle_admitted(at, size, viewport)));
        let anchor = match turn % 4 { 0 => Some(Explicit::NavalWindow([dice.between(0.0, 1500.0), dice.between(0.0, 700.0), 420.0, 300.0])), 1 => Some(Explicit::At { at: [dice.between(-50.0, 1900.0), dice.between(-50.0, 1100.0)], below: turn % 8 == 1 }), _ => None };
        let own = TooltipPosition { point, anchor }.placed(size.map(|side| side as f32), viewport.map(|side| side as f32), tips.offsets, 300.0 + (turn % 9) as f32);
        let mut line = Line::new("place");
        match anchor { Some(Explicit::NavalWindow(window)) => { line.raw("naval"); line.f(&window) } Some(Explicit::At { at, below }) => { line.raw("at"); line.f(&at); line.b(below) } None => line.raw("-") }
        line.f(&[300.0 + (turn % 9) as f32]); line.raw("="); line.f(&own);
        out.push(line.0);
    }
    let start = Instant::now();
    let mut state = HoverState::default();
    let mut now = 0u64;
    for _ in 0..3000 {
        now += [3, 40, 170, 900][dice.below(4) as usize];
        let what = dice.below(6);
        let texts = [("Title", None, None), ("Title", Some("Later"), None), ("", Some("Only later"), Some("Ctrl")), ("", None, None), ("Other", Some(""), Some("K"))];
        let point = (what != 5).then(|| [dice.between(0.0, 100.0), 7.0]);
        let place = dice.below(3) as f32;
        let province = dice.below(9) as u32 / 4;
        state.bind_province(Some(province));
        let hit = texts.get(what as usize).map(|own| (own.0, own.1, own.2, [place, 1.0, 5.0, 5.0]));
        let at = start + Duration::from_millis(now);
        let mut line = Line::new("hover");
        line.n(now as usize); line.n(what as usize); line.n(place as usize); line.n(province as usize);
        match point { Some(point) => line.f(&point), None => line.raw("-") }
        line.raw("=");
        match state.shown(hit, point, at, tips.timing) { Some((text, point)) => { line.w(text); line.f(&point) } None => line.raw("-") }
        line.b(state.whole()); line.b(state.waits());
        match state.next_change(at, tips.timing) { Some(left) => line.n(left.as_nanos() as usize), None => line.raw("-") }
        out.push(line.0);
    }
    let mut head = FrameHead::default();
    let interval = viewer_runtime::simulation_rate::interval().as_secs_f64();
    let mut clock = 1000.0f64;
    out.push(format!("interval {:016x}", interval.to_bits()));
    for _ in 0..2000 {
        let speed = f64::from(dice.below(5) as u32) * 24.0;
        clock += match dice.below(20) { 0 => -5.0, 1 => 400.0, _ => f64::from(dice.unit()) * speed * interval * 1.4 };
        let published = (dice.below(5) != 0).then(|| clock.floor() as i32 - dice.below(3) as i32);
        let moving = dice.below(12) != 0;
        let own = head.take(frame_head::Frame { clock, published, speed, moving });
        let shown = frame_head::shown(own, published);
        out.push(format!("frame {:016x} {} {:016x} {} = {} {:08x} {} {:08x}", clock.to_bits(), published.map_or("-".into(), |own| own.to_string()), speed.to_bits(), i32::from(moving), own.hour, own.fraction.to_bits(), shown.hour, shown.fraction.to_bits()));
    }
    Ok(())
}
