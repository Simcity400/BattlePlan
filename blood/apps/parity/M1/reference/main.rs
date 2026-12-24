mod cost;
mod facts;
mod hours;

use content_reader_layers::{self as layers, ResolvedLayers};
use engine_executable::executable_tables;
use std::{collections::BTreeMap, fs, io, path::Path};
use viewer_gpu::{
    atlas_pages::CellPages,
    camera::{Camera, Free, Hold, Lens, MapDefines, MapSize, Pose, Projection, Slack, frustum, stored_tilt},
    province_admission::{self, Admission},
    province_geometry::ProvinceGeometry,
    province_map::{HeightField, ProvinceMap},
    province_pick, textures::{self, ColorSpace},
};

#[derive(Default)]
pub struct Out(Vec<u8>);
impl Out {
    fn put(&mut self, name: &str, bytes: &[u8]) {
        self.0.extend((name.len() as u32).to_le_bytes());
        self.0.extend(name.as_bytes());
        self.0.extend((bytes.len() as u64).to_le_bytes());
        self.0.extend(bytes);
    }
    fn lines(&mut self, name: &str, lines: &[String]) { self.put(name, lines.join("\n").as_bytes()) }
}
#[derive(Default)]
struct Bits(Vec<u8>);
impl Bits {
    fn f(&mut self, values: &[f32]) { for value in values { self.0.extend(if value.is_nan() { 0x7fc0_0000u32 } else { value.to_bits() }.to_le_bytes()) } }
    fn u(&mut self, values: &[u32]) { for value in values { self.0.extend(value.to_le_bytes()) } }
    fn i(&mut self, values: &[i32]) { for value in values { self.0.extend(value.to_le_bytes()) } }
    fn l(&mut self, values: &[i64]) { for value in values { self.0.extend(value.to_le_bytes()) } }
    fn maybe<const N: usize>(&mut self, value: Option<[f32; N]>) { match value { Some(value) => { self.u(&[1]); self.f(&value) } None => self.u(&[0]) } }
    fn matrix(&mut self, value: [[f32; 4]; 4]) { for row in value { self.f(&row) } }
    fn camera(&mut self, camera: Camera) { self.f(&camera.center); self.f(&[camera.height]) }
}
struct Input { bytes: Vec<u8>, at: usize }
impl Input {
    fn u(&mut self) -> u32 { self.at += 4; u32::from_le_bytes(self.bytes[self.at - 4..self.at].try_into().unwrap()) }
    fn f(&mut self) -> f32 { f32::from_bits(self.u()) }
    fn many<const N: usize>(&mut self) -> [f32; N] { std::array::from_fn(|_| self.f()) }
}

fn defines_bits(d: &MapDefines) -> Vec<u8> {
    let mut bits = Bits::default();
    bits.f(&[d.tilt_lead]); bits.f(&d.heights); bits.f(&d.outside); bits.f(&d.sun); bits.f(&d.moon); bits.f(&d.second_latitude); bits.f(&d.gradient_borders);
    bits.f(&d.shadows); bits.f(&d.fog); bits.f(&d.tree_fade);
    for color in d.ambient { bits.f(&color) }
    bits.f(&d.sun_diffuse); bits.f(&d.moon_diffuse); bits.f(&d.raid_icons); bits.f(&[d.raid_icons_raid_mode, d.sun_specular, d.cubemap, d.country_names_cutoff]);
    let g = &d.gradient_field;
    bits.f(&[g.center]); bits.f(&g.country_thickness); bits.f(&g.country_area); bits.f(&[g.strategic_thickness, g.optimization_range, g.mode_thickness_max]);
    bits.0.extend(g.navy_neutral);
    bits.f(&[d.border_width]); bits.f(&d.border_fades[0]); bits.f(&d.border_fades[1]);
    bits.f(&[d.sprawl_cutoff, d.map_objects_cutoff, d.railway_cutoff, d.railway_cutoff_speed]);
    bits.0
}

fn cameras(out: &mut Out, input: &mut Input, defines: MapDefines, size: MapSize, land: &content_reader_map::map::MapData, heights: &[u8]) {
    let count = input.u();
    let (mut views, mut places, mut picks, mut admits, mut holds) = (Bits::default(), Bits::default(), Bits::default(), Bits::default(), Bits::default());
    let mut hold = Hold::default();
    let mut free_hold = Hold::default();
    for turn in 0..count {
        let center = input.many::<2>();
        let height = input.f();
        let free = input.u();
        let [yaw, pitch, roll, fov, near, far] = input.many::<6>();
        let viewport = [input.u(), input.u()];
        let (kind, by) = (input.u(), input.f());
        let tilt = input.f();
        let points: [[f32; 3]; 4] = std::array::from_fn(|_| input.many());
        let screens: [[f32; 2]; 4] = std::array::from_fn(|_| input.many());
        let [margin, pad, lean, range, low, high] = input.many::<6>();
        let mut own = defines;
        own.tilt_lead = tilt;
        own.projection = match kind { 0 => Projection::FitHeight, 1 => Projection::ReferenceHeight(by), _ => Projection::FixedScale(by) };
        let pose = if free == 0 { Pose::Map } else { Pose::Free(Free { roll, ..Free::new(yaw, pitch, Lens { fov_y: fov, near, far }) }) };
        let camera = Camera { center, height, map: size, defines: own, pose };
        let slack = Slack { pad, turn: lean };
        views.f(&camera.eye()); views.f(&camera.look_at()); views.f(&camera.look_direction());
        for axis in camera.axes() { views.f(&axis) }
        let (right, up) = camera.world_text_axes();
        views.f(&right); views.f(&up);
        let lens = camera.lens_for(viewport);
        views.f(&[lens.fov_y, lens.near, lens.far, camera.object_range()]);
        let matrix = camera.view_projection(viewport);
        views.matrix(matrix); views.matrix(camera.projection(viewport));
        match camera.inverse(viewport) { Some(value) => { views.u(&[1]); views.matrix(value) } None => views.u(&[0]) }
        for plane in camera.frustum_planes(viewport) { views.f(&plane) }
        views.u(&[camera.validate().is_ok() as u32]);
        for corner in frustum::corners(&camera, viewport, near, far) { views.f(&corner) }
        for point in frustum::in_band(&frustum::corners(&camera, viewport, near, far), low, high) { views.f(&point) }
        for point in points {
            places.maybe(camera.project(point, viewport));
            places.maybe(camera.project_wrapped(point, viewport));
            places.f(&[camera.wrap_offset_with(&matrix, point, viewport), camera.icon_distance(point)]);
            places.maybe(camera.project_map_icon(point, viewport, viewport.map(|side| side as i32)).map(|icon| [icon.position[0], icon.position[1], icon.depth]));
            let (x, z) = ((f64::from(point[0]) * 100_000.0) as i64, (f64::from(point[2]) * 100_000.0) as i64);
            let field = HeightField { width: size.width, height: size.height, values: heights };
            places.f(&[field.surface_height(point[0], point[2]), field.native_height(point[0], point[2]), field.border_height_at_world(point[0], point[2]), field.fixed_height(x, z, i64::from(size.width))]);
            places.u(&[viewer_gpu::province_map::province_at(land, point[0], point[2]).unwrap_or(u32::MAX)]);
            places.u(&[ProvinceMap { width: size.width, height: size.height, ids: &land.province_ids }.id_at(point[0] as i32, point[2] as i32).unwrap_or(u32::MAX)]);
        }
        for screen in screens {
            places.maybe(camera.unproject_ground(screen, viewport));
            places.f(&camera.ray(screen, viewport)); places.f(&camera.pick_ray(screen, viewport));
            picks.u(&[province_pick::pick(&camera, screen, viewport, land, heights).unwrap().unwrap_or(u32::MAX)]);
            picks.maybe(province_pick::motion_ground_point(&camera, screen, viewport, land, heights).unwrap());
        }
        places.maybe(camera.visible_ground(viewport, margin)); places.maybe(camera.held_ground(viewport, margin, slack)); places.maybe(camera.reach(viewport, range, [low, high]));
        let mut moved = camera;
        moved.clamp_center(viewport);
        places.camera(moved);
        moved.pan(screens[0], screens[1], viewport);
        places.camera(moved);
        let mut held = camera;
        held.hold_free(&|x, z| HeightField { width: size.width, height: size.height, values: heights }.surface_height(x, z), margin);
        places.camera(held);
        places.camera(Camera::opening(size, own, viewport, (turn % 3 == 0).then_some(center[0])));
        let admission = Admission::held(camera, viewport, slack);
        for pair in points.chunks(2) {
            let low = std::array::from_fn(|at| pair[0][at].min(pair[1][at]));
            let high = std::array::from_fn(|at| pair[0][at].max(pair[1][at]));
            admits.u(&[admission.admits_box([low, high]) as u32, admission.admits([low[0], low[2], high[0], high[2]]) as u32]);
            admits.u(&[province_admission::admits_box([low, high], margin, &province_admission::side_planes(camera, viewport)) as u32]);
        }
        for view in province_admission::views(camera, viewport) { admits.f(&view.center) }
        for plane in province_admission::side_planes(camera, viewport) { admits.f(&plane) }
        for point in province_admission::water_footprint(camera, viewport) { admits.f(&point) }
        admits.f(&[province_admission::seam_shift(camera, viewport)]);
        let mut next = camera;
        for step in 0..4 {
            let (chosen, allowed) = hold.at(next, viewport);
            holds.camera(chosen); holds.f(&[allowed.pad, allowed.turn]);
            let (chosen, allowed) = free_hold.at_free_slack(next, viewport, pad + 1.0, lean);
            holds.camera(chosen); holds.f(&[allowed.pad, allowed.turn]);
            next.center[0] += margin * 0.1;
            if step == 1 { next.height *= 0.99 }
            if let Pose::Free(free) = &mut next.pose { free.yaw += lean * 0.3 }
        }
        let axis = Free::looking_at(points[0], points[1], Lens::MAP);
        views.f(&[axis.yaw, axis.pitch]);
    }
    for (name, bits) in [("camera views", views), ("camera places", places), ("camera picks", picks), ("camera admission", admits), ("camera holds", holds)] { out.put(name, &bits.0) }
    let cells = input.u();
    let mut pages = Bits::default();
    for _ in 0..cells {
        let (cell, limit, index) = ([input.u(), input.u()], input.u(), input.u());
        match CellPages::plan(cell, limit, "cells") {
            Err(why) => pages.0.extend(why.to_string().as_bytes()),
            Ok(plan) => {
                let (page, corner) = plan.locate(index);
                let (_, uv) = plan.uv(index);
                pages.u(&[plan.columns, plan.rows, page, corner[0], corner[1], plan.page_bytes() as u32, plan.cell_at(page, uv).unwrap_or(u32::MAX)]); pages.f(&uv);
            }
        }
    }
    out.put("cell pages", &pages.0);
}

fn geometry(out: &mut Out, geometry: &ProvinceGeometry, land: &content_reader_map::map::MapData) {
    let mut bits = Bits::default();
    let largest = land.province_ids.iter().copied().max().unwrap_or(0);
    for province in 0..=largest + 1 {
        bits.u(&[geometry.pixel_count(province).unwrap_or(u32::MAX)]);
        bits.i(&geometry.map_position(province).unwrap_or([i32::MIN; 2]));
        bits.l(&geometry.centers.centers.get(&province).copied().unwrap_or([i64::MIN; 2]));
    }
    bits.u(&[geometry.provinces() as u32, geometry.width]);
    out.put("province middles", &bits.0);
    let mut borders = Bits::default();
    for one in 0..=largest { for other in 0..=largest { if let Some(points) = geometry.borders.get(&(one, other)) {
        borders.u(&[one, other, points.len() as u32]);
        for point in points { borders.0.extend(point[0].to_le_bytes()); borders.0.extend(point[1].to_le_bytes()) }
    } } }
    out.put("province borders", &borders.0);
    let mut boxes = Bits::default();
    for (id, own) in province_admission::province_boxes(&ProvinceMap { width: land.width, height: land.height, ids: &land.province_ids }) { boxes.u(&[id]); boxes.f(&own) }
    out.put("province boxes", &boxes.0);
}

pub struct Read { layers: ResolvedLayers, land: content_reader_map::map::MapData, bitmaps: viewer_gpu::asset_bitmaps::AssetBitmaps, files: content_reader_key_names::terrain::DefaultMap, decode: content_reader_image::native::Decode }

fn read(out: &mut Out, game: &str, user: &str, cache: &str, cases: Option<&str>) -> io::Result<Read> {
    let options = layers::GatherOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache.into(), dlc_order: None };
    let mut layers = layers::gather(&options)?.layers;
    if let Ok(chosen) = std::env::var("M1_VISUAL") {
        use layers::content::visual;
        let choices: Vec<_> = chosen.split(',').map(|id| visual::Choice { id: id.into(), name: id.into() }).collect();
        let options = layers::ResolveOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache.into() };
        visual::apply(&mut layers, &options, &choices, &[], &false.into())?;
    }
    let keys = content_reader_settings::settings::read_keys(Path::new(user))?;
    let decode = keys.texture_decode();
    let loader = map_content::loader::Loader::new(&layers);
    let land = loader.map()?;
    let regions = content_reader_regions::regions::read(&layers)?;
    let (terrain, files) = loader.terrain()?;
    let rules = loader.defines()?;
    let size = MapSize::of(&land);
    let bitmaps = viewer_world::map_assets::load_asset_bitmaps(Some(&loader), &layers, size, &terrain, &files)?;
    let ids: Vec<u8> = land.province_ids.iter().flat_map(|id| id.to_le_bytes()).collect();
    out.put("province ids", &ids);
    out.lines("provinces", &land.definitions.values().map(|own| format!("{} {:?} {:?} {}", own.id, own.rgb, own.kind, own.continent)).collect::<Vec<_>>());
    out.lines("overlord colours", &land.country_colors.use_overlord_color.iter().map(|(name, own)| format!("{} {own}", String::from_utf8_lossy(name))).collect::<Vec<_>>());
    out.lines("regions", &regions.regions.values().map(|own| format!("{} {} {:?}", own.id, own.name_key, own.provinces)).collect::<Vec<_>>());
    let mut warnings: Vec<String> = regions.notes.clone();
    warnings.extend(terrain.skipped.iter().map(|reason| format!("Terrain content the game logs and reads past: {reason}.")));
    warnings.extend(bitmaps.warnings.iter().cloned());
    let (_, conflicts) = state_notes(&layers, &rules, &land)?;
    warnings.extend(conflicts);
    let mut ways = Vec::new();
    match loader.movement(&rules) {
        Ok(movement) => {
            let unavailable = movement.map.unavailable_edges();
            ways.push(format!("{} records", movement.map.records()));
            ways.extend(unavailable.iter().map(|((a, b), reason)| format!("{a}-{b}: {reason}")));
            if let Some(((a, b), reason)) = unavailable.iter().next() {
                warnings.push(format!("{} neighbouring province pairs have no content movement distance, so routes over them have no progress or ETA; the first is {a}-{b}: {reason}", unavailable.len()));
            }
        }
        Err(error) => {
            ways.push(format!("!{error}"));
            warnings.push(format!("Unit movement is unavailable for this content: {error}. Moving units stand at their province, and no route point or ETA is drawn."));
        }
    }
    out.lines("movement", &ways);
    values(out, &layers, &rules, &keys, user, &files, land.width, land.height, decode)?;
    warnings.sort();
    out.lines("warnings", &warnings);
    out.put("heights", &bitmaps.heightmap.indices);
    out.put("rivers", &bitmaps.rivers.indices);
    out.put("trees", &bitmaps.trees.indices);
    out.put("terrain", &bitmaps.terrain_indices);
    out.put("terrain atlas", &bitmaps.atlas_of_palette);
    out.put("towns may spread", bitmaps.spawn_city.as_bytes());
    let mut snow = vec![0u8; bitmaps.perm_snow.len().div_ceil(8)];
    for (at, &own) in bitmaps.perm_snow.iter().enumerate() { if own { snow[at >> 3] |= 1 << (at & 7) } }
    out.put("permanent snow", &snow);
    let tilt = stored_tilt(keys.f32_or_constructed(&["camera_tilt"], content_reader_settings::settings::constructed::CAMERA_TILT).unwrap());
    let art = content_reader_defines::defines::graphics_for(&rules, &layers);
    let defines = viewer_world::map_assets::graphics_define(&layers, "camera and map", &art, &rules, |rules| MapDefines::load(rules, tilt))?;
    out.put("camera defines", &defines_bits(&defines));
    geometry(out, &ProvinceGeometry::build(&land), &land);
    let mut audit = Vec::new();
    layers.artwork("shader source audit", |stack| { let mut lines = Vec::new(); viewer_gpu::shader_sources::check(stack, &mut lines).map(|()| audit = lines) })?;
    out.lines("shader audit", &audit);
    if let Some(cases) = cases {
        let mut input = Input { bytes: fs::read(cases)?, at: 0 };
        cameras(out, &mut input, defines, size, &land, &bitmaps.heightmap.indices);
    }
    Ok(Read { layers, land, bitmaps, files, decode })
}

/// The sentences that the Rust app's load tells of every map, out of its own source.
fn always_told() -> Vec<String> {
    let first = include_str!("../../../viewer-world/src/map_assets.rs");
    let source = include_str!("../../src/document.rs");
    [first, source].iter().flat_map(|text| text.split("warnings.push(").skip(1)).filter_map(|rest| {
        let rest = rest.trim_start().strip_prefix('"')?;
        let (told, behind) = rest.split_once('"')?;
        (behind.trim_start().starts_with(".into()") && !told.starts_with("No flag of the small set") && !told.starts_with("1 2D reflection texture") && !told.contains('\\')).then(|| told.to_owned())
    }).collect()
}

/// What else of the basis several parts read: how high layers are drawn, the settings, texts, crossings, names of files, shaders.
#[allow(clippy::too_many_arguments)]
fn values(out: &mut Out, layers: &ResolvedLayers, rules: &content_reader_defines::defines::Defines, keys: &content_reader_settings::settings::SettingsKeys, user: &str, files: &content_reader_key_names::terrain::DefaultMap, width: u32, height: u32, decode: content_reader_image::native::Decode) -> io::Result<()> {
    use content_reader_settings::settings::{Display, MapOptions, constructed, read_pdx};
    use viewer_world::map_assets::graphics_define;
    let art = content_reader_defines::defines::graphics_for(rules, layers);
    let counters = graphics_define(layers, "counters", &art, rules, viewer_counter_kit::CounterDefines::read);
    let counter = |read: fn(&viewer_counter_kit::CounterDefines) -> f32| counters.as_ref().map_or(f32::MAX, read);
    let models = graphics_define(layers, "unit models", &art, rules, viewer_unit_reads::model_admission::Gates::read);
    let model = |read: fn(&viewer_unit_reads::model_admission::Gates) -> f32| models.as_ref().map_or(f32::MAX, read);
    let weather = graphics_define(layers, "weather effects", &art, rules, viewer_weather_effects::weather_effects::CameraDefines::load).map_or(f32::MAX, |own| own.distance_cutoff.max(own.zoom_in_cutoff));
    let text = layers.graphics_define("floating map text", &art, rules, |rules| rules.fixed5("NGraphics", "PROVINCE_ANIM_TEXT_DISTANCE_CUTOFF")).map_or(f32::MAX, |value| value as f32 / 100_000.0);
    let labels = graphics_define(layers, "map labels", &art, rules, viewer_map_icons::labels::LabelDefines::load).map_or(f32::MAX, |own| own.dot_cutoff[1].max(own.text_cutoff[1]).max(own.capital_cutoff[0]).max(own.capital_cutoff[1]));
    let tilt = stored_tilt(keys.f32_or_constructed(&["camera_tilt"], constructed::CAMERA_TILT).unwrap());
    let camera = graphics_define(layers, "camera and map", &art, rules, |rules| MapDefines::load(rules, tilt))?;
    out.lines("limits", &[
        format!("counters {}", counter(|own| own.icons_cutoff)), format!("units {}", model(|own| own.units)), format!("ships {}", model(|own| own.ships)), format!("unit arrows {}", model(|own| own.arrows)),
        format!("land combats {}", counter(|own| own.land_combat_cutoff)), format!("naval combats {}", counter(|own| own.naval_combat_cutoff)), format!("naval missions {}", counter(|own| own.naval_mission_cutoff)),
        format!("bases {}", counter(|own| own.air_base_cutoff.max(own.naval_base_cutoff).max(own.radar_cutoff).max(own.facility_cutoff))),
        format!("map objects {}", camera.map_objects_cutoff), format!("sprawl {}", camera.sprawl_cutoff), format!("railways {}", camera.railway_cutoff), format!("weather {weather}"), format!("fog {}", camera.fog[0]),
        format!("map text {text}"), format!("labels {labels}"), format!("names {}", camera.country_names_cutoff),
    ]);
    let told = |value: Result<String, String>| value.unwrap_or_else(|why| format!("!{why}"));
    let speed = |key: &str, own: f32| keys.f32_or_constructed(&[key], own).unwrap();
    let audio = content_reader_settings::map_settings::game_audio(keys);
    let display = read_pdx(Path::new(user)).and_then(|pdx| Display::read(keys, pdx.as_ref().map(|pdx| pdx.items.as_slice()))).map(|_| "read".to_owned()).map_err(|error| error.to_string());
    let (_, unread) = MapOptions::read(keys);
    out.lines("settings", &[
        format!("names {} full {}", keys.bool_at(&["strategic_regions"]).unwrap_or(false), keys.bool_at(&["maprenderingoptions", "draw_map_full_res"]).unwrap_or(true)),
        format!("speeds {} {} {}", speed("zoom_speed", constructed::ZOOM_SPEED), speed("camera_speed", constructed::CAMERA_SPEED), speed("scroll_speed", constructed::SCROLL_SPEED)),
        format!("edges {}", keys.bool_or_constructed(&["corner_scrolling"], constructed::CORNER_SCROLLING).unwrap()),
        format!("sound {} {} {} {} {} {} {} {}", audio.master, audio.ambient, audio.units, audio.combat, audio.interface, audio.voice, audio.music, content_reader_settings::map_settings::game_dev_master(keys)),
        format!("display {}", told(display)),
        format!("keys {}", told(content_reader_settings::keybinds::read_layered(layers, Path::new(user)).map(|_| "read".to_owned()))),
        format!("unread {}", unread.join("; ")),
    ]);
    let texts = layers.artwork("map names", |stack| content_reader_localisation::localisation::read(stack, "english"))?;
    let mut all: Vec<(&str, &str)> = texts.iter().collect();
    all.sort();
    out.put("texts", all.iter().flat_map(|(key, text)| [key.as_bytes(), b"\0", text.as_bytes(), b"\n"].concat()).collect::<Vec<u8>>().as_slice());
    out.lines("adjacencies", &content_reader_map::adjacencies::read(layers)?.iter().map(|own| format!("{} {} {} {} {:?} {:?} {}", own.from, own.to, own.kind, own.through, own.start, own.stop, own.rule.as_ref().map_or("-".into(), |rule| String::from_utf8_lossy(rule)))).collect::<Vec<_>>());
    out.lines("files", &[files.definitions.clone(), files.provinces.clone(), files.terrain.clone(), files.rivers.clone(), files.heightmap.clone(), files.tree_definition.clone(), format!("{:?}", files.tree_indices), files.other.iter().map(|(key, file)| format!("{key}={file}")).collect::<Vec<_>>().join(";")]);
    let shown = layers.presentation();
    let (mut library, defines) = viewer_gpu::shader_sources::library(&shown, [width, height], decode);
    let mut names: Vec<String> = Vec::new();
    for (_, file) in viewer_gpu::shader_sources::PASSES { if !names.iter().any(|name| name == file) { names.push((*file).to_owned()) } }
    names.sort();
    names.extend(["gfx/FX/maparrow.lua", "gfx/FX/buttonstate.lua", "gfx/FX/text.lua", "gfx/FX/none.shader"].map(str::to_owned));
    out.lines("shader files", &names.iter().map(|name| match library.load(name.as_bytes(), &defines) {
        Ok(effect) => format!("{name} {} {}", effect.source.identity[..8].iter().map(|byte| format!("{byte:02x}")).collect::<String>(), effect.source.techniques.iter().map(|own| own.name.clone()).collect::<Vec<_>>().join(" ")),
        Err(why) => format!("{name} !{why}"),
    }).collect::<Vec<_>>());
    let mut models = Vec::new();
    for stack in [Some(shown.clone()), shown.without_overlays()].into_iter().flatten() {
        use content_reader_mesh::mesh::MeshProducts;
        let (roster, index) = (stack.descriptor_roster()?, stack.texture_index()?);
        models.push(format!("unreadable {}", roster.unreadable.join(" ")));
        models.extend(roster.mesh_definitions().iter().map(|(name, own)| format!("mesh {name} {}", own.file)));
        let mut names: Vec<&str> = roster.entity_names().collect();
        names.sort();
        models.extend(names.iter().map(|name| format!("entity {name}")));
        for (directory, file) in [("gfx/models/units", "infantry_diffuse.dds"), ("gfx/models/look", "look.tga"), ("", "none.dds"), ("gfx/models", "sky.dds")] { models.push(index.resolve(directory, file).unwrap_or_else(|why| format!("!{why}"))) }
    }
    out.lines("models", &models);
    out.lines("always told", &always_told());
    Ok(())
}

fn back(out: &mut Out, device: &wgpu::Device, queue: &wgpu::Queue, name: &str, texture: &wgpu::Texture, view: wgpu::TextureFormat) {
    let format = texture.format();
    let (block, _) = format.block_dimensions();
    let unit = format.block_copy_size(None).unwrap();
    let mut whole = format!("{:?} {:?} {}x{}x{} {}", format, view, texture.width(), texture.height(), texture.depth_or_array_layers(), texture.mip_level_count()).into_bytes();
    whole.push(b'\n');
    if !texture.usage().contains(wgpu::TextureUsages::COPY_SRC) { panic!("{name} cannot be read back") }
    for layer in 0..texture.depth_or_array_layers() { for mip in 0..texture.mip_level_count() {
        let (width, height) = ((texture.width() >> mip).max(1).div_ceil(block) * block, (texture.height() >> mip).max(1).div_ceil(block) * block);
        let row = width / block * unit;
        let padded = row.div_ceil(256) * 256;
        let rows = height / block;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(padded) * u64::from(rows), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(wgpu::TexelCopyTextureInfo { texture, mip_level: mip, origin: wgpu::Origin3d { x: 0, y: 0, z: layer }, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(rows) } },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 });
        queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |done| done.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let mapped = buffer.slice(..).get_mapped_range().unwrap();
        for line in mapped.chunks_exact(padded as usize) { whole.extend_from_slice(&line[..row as usize]) }
    } }
    out.put(name, &whole);
}

fn relief(out: &mut Out, read: &Read, quality: u8) -> io::Result<()> {
    let instance = shader_pipeline::gpu::instance();
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    let adapter = viewer_gpu::gpu_contract::select_adapter(&adapters, None)?;
    let (device, queue) = pollster::block_on(adapter.request_device(&viewer_gpu::gpu_contract::map_device_descriptor(&adapter))).map_err(io::Error::other)?;
    let reader = viewer_world::scene_content::TerrainReader::new(&read.layers, &read.files, &read.bitmaps, quality, read.decode)?;
    let heights = &read.bitmaps.heightmap;
    let made = std::sync::Mutex::new(BTreeMap::new());
    let (parts, mut warnings) = reader.read_into(heights, |label, texture, space: ColorSpace| {
        let bound = textures::upload(&device, &queue, label, texture, space)?;
        made.lock().unwrap().insert(label.to_owned(), bound);
        Ok(())
    }, |slopes| {
        let bound = textures::normal_map_texture(&device, &queue, "HeightNormal (world_normal.bmp)", [slopes.width, slopes.height], &slopes.pixels)?;
        made.lock().unwrap().insert("HeightNormal (world_normal.bmp)".to_owned(), bound);
        Ok(())
    })?;
    let mut made = made.into_inner().unwrap();
    let own = [heights.width, heights.height];
    let (size, texels) = match &parts.padded_heights { Some((size, texels)) => (*size, texels.as_slice()), None => (own, &heights.indices[..]) };
    made.insert("heightmap".into(), textures::data_texture(&device, &queue, "heightmap", size, wgpu::TextureFormat::R8Unorm, texels)?);
    made.insert("TerrainIDMap".into(), textures::terrain_id_texture(&device, &queue, own, &parts.terrain_indices, &parts.atlas_of_palette)?);
    if parts.padded_heights.is_some() { made.insert("unknown snow/mud hatch heights".into(), textures::data_texture(&device, &queue, "unknown snow/mud hatch heights", own, wgpu::TextureFormat::R8Unorm, &heights.indices)?); }
    made.insert("terrain null".into(), textures::data_texture(&device, &queue, "terrain null", [1, 1], wgpu::TextureFormat::Rgba8Unorm, &[0; 4])?);
    for (name, bound) in &made { back(out, &device, &queue, name, &bound.texture, bound.view_format) }
    warnings.sort();
    out.lines("relief warnings", &warnings);
    Ok(())
}

pub fn states(layers: &ResolvedLayers, defines: &content_reader_defines::defines::Defines, land: &content_reader_map::map::MapData) -> io::Result<content_reader_states::states::States> { Ok(state_notes(layers, defines, land)?.0) }
fn state_notes(layers: &ResolvedLayers, defines: &content_reader_defines::defines::Defines, land: &content_reader_map::map::MapData) -> io::Result<(content_reader_states::states::States, Vec<String>)> {
    let names = content_reader_key_names::key_name_products::key_names_source(content_reader_defines::defines::read);
    let (states, notes) = content_reader_states::states::read(layers, defines, &land.definitions, &names)?;
    Ok((states, notes.into_iter().map(|(_, message)| message).collect()))
}
pub fn unit_keys(units: &content_reader_script::sub_units::SubUnits) -> dashboard_tables::table_access::TokenKeys {
    let names: Vec<String> = units.registered().map(|name| String::from_utf8_lossy(name).into_owned()).collect();
    dashboard_tables::table_access::TokenKeys::new(&names)
}

fn uploads(out: &mut Out) -> io::Result<()> {
    use content_reader_image::dds::{MipLevel, Texture, TextureFormat::*};
    let instance = shader_pipeline::gpu::instance();
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    let adapter = viewer_gpu::gpu_contract::select_adapter(&adapters, None)?;
    let (device, queue) = pollster::block_on(adapter.request_device(&viewer_gpu::gpu_contract::map_device_descriptor(&adapter))).map_err(io::Error::other)?;
    let mut dice = facts::Dice(77);
    for turn in 0..60 {
        let format = [Bc1, Bc2, Bc3, Bc7 { srgb: false }, Rgba8, B5G6R5, B5G5R5A1][turn % 7];
        let faces = if turn % 5 == 0 { 6 } else if turn == 31 { 2 } else { 1 };
        let width = 1 + dice.below(70) as u32;
        let height = if faces == 6 && turn != 35 { width } else { 1 + dice.below(70) as u32 };
        let count = 1 + dice.below(u64::from(32 - width.max(height).leading_zeros()));
        let mut mips = Vec::new();
        for _ in 0..faces { let mut levels = Vec::new(); for level in 0..count {
            let (across, down) = ((width >> level).max(1), (height >> level).max(1));
            let bytes = match format { Bc1 => across.div_ceil(4) * down.div_ceil(4) * 8, Bc2 | Bc3 | Bc7 { .. } => across.div_ceil(4) * down.div_ceil(4) * 16, Rgba8 => across * down * 4, _ => across * down * 2 };
            let data: Vec<u8> = (0..bytes).map(|_| dice.next() as u8).collect();
            levels.push(MipLevel { width: across, height: down, data: data.into() });
        } mips.push(levels) }
        let texture = Texture { format, width, height, faces, mips };
        let space = if turn % 2 == 0 { ColorSpace::Srgb } else { ColorSpace::Linear };
        match textures::upload(&device, &queue, "made up", &texture, space) {
            Ok(bound) => back(out, &device, &queue, &format!("picture {turn}"), &bound.texture, bound.view_format),
            Err(why) => out.lines(&format!("picture {turn}"), &[why.to_string()]),
        }
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let tables = executable_tables::installed(Path::new(&args[1])).unwrap().tables;
    let mut out = Out::default();
    std::thread::scope(|scope| {
        std::thread::Builder::new().stack_size(1 << 28).spawn_scoped(scope, || executable_tables::scope(Some(tables), || {
            let done = match args[0].as_str() {
                "basis" => read(&mut out, &args[1], &args[2], &args[3], Some(&args[5])).map(|_| ()),
                "facts" => facts::facts(&mut out, &args[1], &args[2], &args[3]),
                "opening" => cost::opening(&mut out, &args[1], &args[2], &args[3]),
                "hours" | "cost" => hours::hours(&mut out, &args[1], &args[2], &args[3], &args[5], &args[6], args[0] == "cost"),
                "uploads" => uploads(&mut out),
                _ => { let mut none = Out::default(); read(&mut none, &args[1], &args[2], &args[3], None).and_then(|read| relief(&mut out, &read, args[5].parse().unwrap())) }
            };
            if let Err(why) = done { out.lines("refused", &[why.to_string()]) }
        })).unwrap().join().unwrap();
    });
    fs::write(&args[4], out.0).unwrap();
}
