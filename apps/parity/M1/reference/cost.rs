use crate::{hours::Content, Out};
use content_reader_key_names::key_name_products::KeyNamesExt;
use content_reader_layers as layers;
use content_reader_mesh::mesh::MeshProducts;
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;
use std::{collections::BTreeMap, hint::black_box, io, path::Path};
use viewer_foundation::{allegiance::{self, NativeRelations}, border_power, building_facts::{SiteSlots, SlotAdmission, admit_slot}, color_inheritance, country_index::CountryIndex, division_panel, movement_timing::Etas, perspective::{Choice, Country, Vision}, resource_origins, visibility::{Relations, template_reveal}};
use viewer_gpu::{camera::{Camera, Hold, MapDefines, MapSize, Pose, Slack, stored_tilt}, province_admission::{self, Admission}, province_geometry::ProvinceGeometry, province_map::ProvinceMap, province_pick};

const ROUNDS: usize = 15;

#[link(name = "kernel32")]
unsafe extern "system" { fn GetCurrentProcess() -> isize; fn GetProcessTimes(process: isize, created: *mut u64, ended: *mut u64, kernel: *mut u64, user: *mut u64) -> i32; }
fn spent() -> u64 {
    let (mut created, mut ended, mut kernel, mut user) = (0, 0, 0, 0);
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut ended, &mut kernel, &mut user) };
    (kernel + user) / 10
}
fn ticks() -> u64 { unsafe { std::arch::x86_64::_rdtsc() } }

pub struct Clock(std::time::Instant, u64);
impl Clock {
    pub fn new() -> Self { Self(std::time::Instant::now(), ticks()) }
    pub fn line(&self) -> String { let passed = self.0.elapsed().as_micros(); format!("ticks|{}|{passed}|0", ticks() - self.1) }
}

fn taken(lines: &mut Vec<String>, name: &str, mut work: impl FnMut() -> usize) {
    let (mut first, mut best, mut sum) = (0, u64::MAX, 0);
    for round in 0..ROUNDS {
        let begun = ticks();
        sum = black_box(work());
        let took = ticks() - begun;
        if round == 0 { first = took }
        best = best.min(took);
    }
    lines.push(format!("{name}|{first}|{best}|{sum}"));
}
fn once<T>(lines: &mut Vec<String>, name: &str, work: impl FnOnce() -> T) -> T {
    let (before, begun) = (spent(), ticks());
    let made = black_box(work());
    let took = ticks() - begun;
    lines.push(format!("{name}|{took}|{}|0", spent() - before));
    made
}

pub fn opening(out: &mut Out, game: &str, user: &str, cache: &str) -> io::Result<()> {
    let mut lines = Vec::new();
    let clock = Clock::new();
    let own = &mut lines;
    once(own, "mount: tables of the game's program", || engine_executable::executable_tables::installed(Path::new(game)).is_ok());
    let layers = once(own, "mount", || -> io::Result<_> {
        black_box(engine_executable::executable_tables::installed(Path::new(game))?);
        Ok(layers::gather(&layers::GatherOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache.into(), dlc_order: None })?.layers)
    })?;
    let layers = &layers;
    let decode = content_reader_settings::settings::read_keys(Path::new(user))?.texture_decode();
    let loader = map_content::loader::Loader::new(layers);
    let rules = once(own, "rules and names", || loader.defines().and_then(|rules| layers.key_names(content_reader_defines::defines::read).map(|_| rules)))?;
    let (land, geometry) = once(own, "provinces", || loader.map().map(|land| { let geometry = ProvinceGeometry::build(&land); (land, geometry) }))?;
    let regions = once(own, "regions", || content_reader_regions::regions::read(layers))?;
    let size = MapSize::of(&land);
    let (_, files, bitmaps) = once(own, "land", || -> io::Result<_> {
        let (terrain, files) = loader.terrain()?;
        let bitmaps = viewer_world::map_assets::load_asset_bitmaps(Some(&loader), layers, size, &terrain, &files)?;
        Ok((terrain, files, bitmaps))
    })?;
    let texts = once(own, "texts", || layers.artwork("map names", |stack| content_reader_localisation::localisation::read(stack, "english")))?;
    once(own, "adjacencies", || content_reader_map::adjacencies::read(layers))?;
    let shown = layers.presentation();
    let models = once(own, "models", || -> io::Result<_> { Ok((shown.descriptor_roster()?, shown.texture_index()?)) })?;
    let states = once(own, "states", || crate::states(layers, &rules, &land))?;
    let movement = once(own, "movement", || loader.movement(&rules).is_ok());
    let boxes = once(own, "province boxes", || province_admission::province_boxes(&ProvinceMap { width: land.width, height: land.height, ids: &land.province_ids }).len());
    let sites = once(own, "building sites", || -> io::Result<usize> {
        let types = content_reader_key_names::buildings::read(layers, content_reader_defines::defines::read)?;
        let positions = content_reader_map::positions::read_buildings(layers)?;
        let slots = SiteSlots::build(&positions, &types, |x: f32, z: f32| viewer_gpu::province_map::province_at(&land, x, z), |spawn, position, province| admit_slot(spawn, position, province, &land, states.definitions(), &models.0) == SlotAdmission::Admitted);
        black_box(&slots);
        Ok(positions.len())
    })?;
    once(own, "shader files", || {
        let (mut library, defines) = viewer_gpu::shader_sources::library(&shown, [land.width, land.height], decode);
        let names: std::collections::BTreeSet<&str> = viewer_gpu::shader_sources::PASSES.iter().map(|(_, file)| *file).collect();
        names.iter().filter(|name| library.load(name.as_bytes(), &defines).is_ok()).count()
    });
    black_box((&texts, movement, boxes, sites, &geometry, &regions, &files));
    let tilt = stored_tilt(content_reader_settings::settings::read_keys(Path::new(user))?.f32_or_constructed(&["camera_tilt"], content_reader_settings::settings::constructed::CAMERA_TILT).unwrap());
    looks(own, MapDefines::load(&rules, tilt)?, size, &land, &bitmaps.heightmap.indices);
    lines.push(clock.line());
    out.lines("cost", &lines);
    Ok(())
}

fn looks(lines: &mut Vec<String>, defines: MapDefines, size: MapSize, land: &content_reader_map::map::MapData, heights: &[u8]) {
    let viewport = [1600, 900];
    for height in [2400.0f32, 700.0, 150.0] {
        let camera = Camera { center: [2900.0, 1400.0], height, map: size, defines, pose: Pose::Map };
        let slack = Slack { pad: 24.0, turn: 0.0 };
        taken(lines, &format!("view of a picture, {height}"), || black_box(camera).frustum_planes(viewport).len() + usize::from(black_box(camera).inverse(viewport).is_some()));
        taken(lines, &format!("ground in sight, {height}"), || usize::from(black_box(camera).visible_ground(viewport, 8.0).is_some()) + usize::from(black_box(camera).held_ground(viewport, 8.0, slack).is_some()));
        taken(lines, &format!("sixteen picks, {height}"), || (0..16).map(|at| province_pick::pick(&black_box(camera), [50.0 + at as f32 * 100.0, 30.0 + at as f32 * 55.0], viewport, land, heights).unwrap().unwrap_or(0) as usize).sum());
        taken(lines, &format!("ten thousand boxes, {height}"), || {
            let admission = Admission::held(black_box(camera), viewport, slack);
            (0..10_000).filter(|at| { let (x, z) = ((at % 100) as f32 * 56.0, (at / 100) as f32 * 20.0); admission.admits([x, z, x + 30.0, z + 12.0]) }).count()
        });
        let mut hold = Hold::default();
        taken(lines, &format!("held camera, {height}"), || { let (chosen, _) = hold.at(black_box(camera), viewport); usize::from(chosen.height == height) });
    }
}

pub fn hour(lines: &mut Vec<String>, at: &str, frame: &DecodedFrame, index: &CountryIndex, content: &Content, land: &content_reader_map::map::MapData) {
    let links = index.links();
    let raws: Vec<u32> = links.keys().copied().collect();
    let ours = allegiance::perspective(frame, links).unwrap().unwrap_or(1);
    let mut told = |name: &str, work: &mut dyn FnMut() -> usize| taken(lines, &format!("{name}|{at}"), work);
    told("country index", &mut || CountryIndex::read(frame).unwrap().tags().len());
    for fog in [true, false] {
        told(if fog { "sight with fog" } else { "sight without fog" }, &mut || Vision::read(frame, links, index.tags(), &Choice { country: Country::Recorded, fog }, Ok(&content.fog)).map_or(0, |seen| if fog { seen.revealed_provinces() } else { seen.ours() as usize }));
    }
    told("wars and sides", &mut || {
        let native = NativeRelations::read(frame, links).unwrap();
        black_box(&native);
        allegiance::war_table(frame, links, ours).map_or(0, |table| table.len()) + Relations::read(frame, links).map_or(0, |relations| allegiance::counter_table(&relations, links, ours).len())
    });
    told("overlords", &mut || color_inheritance::inheritance(land, frame, links).map_or(0, |own| own.subjects.len() + own.with_status.len()));
    let moving: Vec<u64> = frame.complete::<tables::DivisionMovement>().unwrap().iter().filter(|row| row.path_total != 0).map(|row| row.division).collect();
    told("arrivals of all that move", &mut || {
        let etas = Etas::read(frame, Some(&content.movement)).unwrap();
        moving.iter().filter(|&&division| etas.estimate(division).is_ok()).count() + moving.iter().filter(|&&division| etas.progress(division).is_ok()).count()
    });
    told("resources of all states", &mut || resource_origins::Hour::new(frame, &content.resources).map_or(0, |hour| hour.states().filter_map(|state| hour.icon(state).ok().flatten()).map(|icon| icon.rows.len()).sum()));
    let turn = frame.hour.unsigned_abs() as usize;
    let names: BTreeMap<u64, String> = frame.complete::<tables::DivisionTemplates>().map(|rows| rows.iter().map(|row| (row.template, String::from_utf8_lossy(&row.name).into_owned())).collect()).unwrap_or_default();
    let name = |id: u64| names.get(&id).cloned().ok_or_else(|| format!("template {id} has no name"));
    told("templates of four countries", &mut || (0..4).map(|at| template_reveal::entries(frame, links, raws[(turn + at * 5) % raws.len()], raws[(turn / 5 + at) % raws.len()], true, &content.templates, &name).map_or(0, |own| own.len())).sum());
    let asked: Vec<(u8, u64, u32, u32)> = frame.complete::<tables::DivisionPanelSources>().map(|rows| rows.iter().step_by(97).take(8).map(|row| (row.kind, row.owner, row.ordinal, row.node.as_ref().and_then(|node| node.values.first()).map_or(7, |value| value.key))).collect()).unwrap_or_default();
    let units: Vec<u64> = frame.complete::<tables::Divisions>().map(|rows| rows.iter().step_by(53).take(8).map(|row| row.id).collect()).unwrap_or_default();
    told("sixteen lines of a division", &mut || asked.iter().filter(|own| division_panel::operand(frame, own.0, own.1, own.2, own.3).is_ok()).count() + units.iter().filter(|&&unit| division_panel::held_bonus(frame, unit, 1).is_ok()).count());
    let states = frame.complete::<tables::States>().unwrap();
    let inputs = border_power::Inputs { members: &content.members, neighbors: &content.neighbors, border: &content.border };
    told("border of four states", &mut || {
        let by_id: BTreeMap<_, _> = states.iter().map(|row| (row.id, row)).collect();
        let countries: BTreeMap<_, _> = frame.complete::<tables::Countries>().unwrap().iter().map(|row| (row.canonical_slot, row)).collect();
        states.iter().step_by(191).take(4).filter(|row| border_power::power(&inputs, frame, row.controller, links, row.id, &by_id, &countries).is_ok()).count()
    });
}
