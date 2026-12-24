mod cost;
mod pictures;
mod sky;

use content_reader_layers::{self as layers, ResolvedLayers};
use engine_executable::executable_tables;
use std::{collections::BTreeMap, fs, io, path::Path, sync::Arc};
use viewer_gpu::{camera::{Camera, Free, Lens, MapDefines, MapSize, Pose, stored_tilt}, province_admission::side_planes, province_map::HeightField};
use viewer_terrain::{terrain, terrain_shader::{Cover, Terrain}, trees};

#[derive(Default)]
pub struct Out(Vec<u8>);
impl Out {
    pub fn put(&mut self, name: &str, bytes: &[u8]) {
        self.0.extend((name.len() as u32).to_le_bytes());
        self.0.extend(name.as_bytes());
        self.0.extend((bytes.len() as u64).to_le_bytes());
        self.0.extend(bytes);
    }
    pub fn lines(&mut self, name: &str, lines: &[String]) { self.put(name, lines.join("\n").as_bytes()) }
    pub fn words(&mut self, name: &str, words: &[u32]) { self.put(name, bytemuck::cast_slice(words)) }
}
pub fn f(values: &[f32]) -> Vec<u32> { values.iter().map(|value| value.to_bits()).collect() }

pub struct Input { pub bytes: Vec<u8>, pub at: usize }
impl Input {
    pub fn open(path: &str) -> io::Result<Self> { Ok(Self { bytes: fs::read(path)?, at: 0 }) }
    pub fn u(&mut self) -> u32 { self.at += 4; u32::from_le_bytes(self.bytes[self.at - 4..self.at].try_into().unwrap()) }
    pub fn f(&mut self) -> f32 { f32::from_bits(self.u()) }
    pub fn many<const N: usize>(&mut self) -> [f32; N] { std::array::from_fn(|_| self.f()) }
    pub fn take(&mut self, count: usize) -> &[u8] { self.at += count; &self.bytes[self.at - count..self.at] }
    pub fn camera(&mut self, read: &Read) -> (Camera, [u32; 2]) {
        let center = self.many::<2>();
        let height = self.f();
        let free = self.u();
        let [yaw, pitch, roll, fov_y, near, far] = self.many::<6>();
        let size = [self.u(), self.u()];
        let pose = if free == 0 { Pose::Map } else { Pose::Free(Free { roll, ..Free::new(yaw, pitch, Lens { fov_y, near, far }) }) };
        (Camera { center, height, map: read.size, defines: read.defines, pose }, size)
    }
}

pub struct Read {
    pub layers: ResolvedLayers,
    pub land: Arc<content_reader_map::map::MapData>,
    pub bitmaps: viewer_gpu::asset_bitmaps::AssetBitmaps,
    pub files: content_reader_key_names::terrain::DefaultMap,
    pub decode: content_reader_image::native::Decode,
    pub size: MapSize,
    pub defines: MapDefines,
    pub rules: Arc<content_reader_defines::defines::Defines>,
    pub art_rules: Arc<content_reader_defines::defines::Defines>,
    pub effects: [Arc<shader_pipeline::library::Effect>; 5],
    pub regions: BTreeMap<u32, content_reader_regions::regions::StrategicRegion>,
}

fn read(game: &str, user: &str, cache: &str) -> io::Result<Read> {
    let options = layers::GatherOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache.into(), dlc_order: None };
    let mut layers = layers::gather(&options)?.layers;
    if let Ok(id) = std::env::var("M5_VISUAL") {
        let options = layers::ResolveOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache.into() };
        layers::content::visual::apply(&mut layers, &options, &[layers::content::visual::Choice { id, name: "a look".into() }], &[], &false.into())?;
    }
    let keys = content_reader_settings::settings::read_keys(Path::new(user))?;
    let decode = keys.texture_decode();
    let loader = map_content::loader::Loader::new(&layers);
    let land = loader.map()?;
    let regions = content_reader_regions::regions::read(&layers)?.regions;
    let (terrain, files) = loader.terrain()?;
    let rules = loader.defines()?;
    let art_rules = content_reader_defines::defines::graphics_for(&rules, &layers);
    let size = MapSize::of(&land);
    let bitmaps = viewer_world::map_assets::load_asset_bitmaps(Some(&loader), &layers, size, &terrain, &files)?;
    let tilt = stored_tilt(keys.f32_or_constructed(&["camera_tilt"], content_reader_settings::settings::constructed::CAMERA_TILT).unwrap());
    let defines = MapDefines::load(&rules, tilt)?;
    let effects = viewer_world::map_assets::Shaders::load(&layers, &rules, &art_rules, size, decode)?.m5_effects();
    Ok(Read { effects, land: land.into(), files, bitmaps, decode, size, defines, rules: rules.into(), art_rules: art_rules.into(), regions, layers })
}

pub fn card() -> io::Result<(wgpu::Device, wgpu::Queue)> {
    let instance = shader_pipeline::gpu::instance();
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    let adapter = viewer_gpu::gpu_contract::select_adapter(&adapters, None)?;
    pollster::block_on(adapter.request_device(&viewer_gpu::gpu_contract::map_device_descriptor(&adapter))).map_err(io::Error::other)
}

fn land(out: &mut Out, read: &Read, input: &mut Input) -> io::Result<()> {
    let count = input.u();
    let from = input.at;
    let (mut copies, mut blocks) = (Vec::new(), Vec::new());
    for _ in 0..count {
        let (camera, size) = input.camera(read);
        let offsets = terrain::wrap_copies(camera, size);
        copies.push(offsets.len() as u32);
        copies.extend(f(&offsets));
        let cover = terrain::blocks(camera, size);
        blocks.push(cover.len() as u32);
        for own in cover {
            let snap = own.snap.iter().enumerate().fold(0, |bits, (edge, set)| bits | u32::from(*set) << edge);
            blocks.extend([own.origin[0], own.origin[1], own.step, own.offset.to_bits(), snap]);
        }
    }
    out.words("copies", &copies);
    out.words("squares", &blocks);
    input.at = from;
    let (device, queue) = card()?;
    let map = [read.size.width, read.size.height];
    let effect = Arc::clone(&read.effects[0]);
    let workers = viewer_runtime::parallel::Workers::default();
    let mut shown = Terrain::new(&device, &queue, &effect, &read.bitmaps.heightmap.indices, map, 1, &workers)?;
    out.lines("coast refusal", &shown.coast_refusal().map(|why| format!("Map coasts: 1 refused coarse-terrain shore cap, so zoomed-out coasts can show the sea floor: {why}")).into_iter().collect::<Vec<_>>());
    let mut heights = Vec::new();
    for turn in 0..count {
        let (camera, size) = input.camera(read);
        if turn % 4 != 0 { continue }
        let cover: Cover = terrain::cover_for(camera, size);
        for (offset, list) in shown.m5_cut(&device, &cover)? {
            heights.extend([offset.to_bits(), list.len() as u32]);
            for (own, pairs) in list {
                let mut sum = 0xcbf2_9ce4_8422_2325u64;
                for word in pairs.chunks_exact(4) { sum = (sum ^ u64::from(u32::from_le_bytes(word.try_into().unwrap()))).wrapping_mul(0x100_0000_01b3) }
                heights.extend(own);
                heights.extend([sum as u32, (sum >> 32) as u32]);
            }
        }
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        queue.submit([]);
    }
    out.words("heights", &heights);
    Ok(())
}

pub fn tree_assets(read: &Read, warnings: &mut Vec<String>) -> io::Result<(trees::TreeField, trees::TreeAssets)> {
    let image = trees::TreeImage { width: read.bitmaps.trees.width, height: read.bitmaps.trees.height, indices: &read.bitmaps.trees.indices };
    let heights = HeightField { width: read.size.width, height: read.size.height, values: &read.bitmaps.heightmap.indices };
    let field = trees::generate(&image, &heights)?;
    let assets = read.layers.artwork("trees", |stack| {
        warnings.clear();
        trees::TreeAssets::load(stack, read.decode, &field.palettes, &read.bitmaps.rivers, warnings)
    })?;
    Ok((field, assets))
}

fn forest(out: &mut Out, read: &Read, input: &mut Input) -> io::Result<()> {
    let mut warnings = Vec::new();
    let (field, assets) = tree_assets(read, &mut warnings)?;
    out.put("trees", bytemuck::cast_slice(&field.instances));
    out.words("tree buckets", &field.buckets.iter().flat_map(|own| [u32::from(own.palette), own.tile[0], own.tile[1], own.pitch[0], own.pitch[1], own.range.start, own.range.end - own.range.start]).collect::<Vec<_>>());
    out.put("tree kinds", &field.palettes);
    out.put("tree mask", &assets.mask.data);
    out.lines("tree warnings", &warnings);
    let geometry = trees::geometry(&assets)?;
    out.put("tree vertices", bytemuck::cast_slice(&geometry.vertices));
    out.words("tree triangles", &geometry.indices);
    out.lines("tree forms", &geometry.lods.iter().map(|(palette, (distances, forms))| format!("{palette} {:?} {}", f(distances), (0..*forms).map(|form| { let range = &geometry.ranges[&(*palette, form)]; format!("{}+{}", if range.is_empty() { 0 } else { range.start }, range.end - range.start) }).collect::<Vec<_>>().join(" "))).collect::<Vec<_>>());
    let (device, queue) = card()?;
    let effect = Arc::clone(&read.effects[3]);
    let mut pass = trees::TreePass::new(&device, 1, &queue, viewer_gpu::gpu_contract::SCENE_FORMAT, &assets, &effect)?;
    pass.upload(&device, geometry, &field)?;
    let mut batches = Vec::new();
    let count = input.u();
    for _ in 0..count {
        let (camera, size) = input.camera(read);
        let offsets = terrain::wrap_copies(camera, size);
        batches.extend(f(&[trees::tree_fade(&camera.defines, camera.height)]));
        for list in pass.m5_batches(trees::TreeFrame { camera, offsets: &offsets, planes: side_planes(camera, size) }) {
            batches.push(list.len() as u32);
            for (slot, indices, instances) in list { batches.extend([slot as u32, indices.start, indices.end - indices.start, instances.start, instances.end - instances.start]) }
        }
    }
    out.words("tree batches", &batches);
    Ok(())
}

pub fn snow_cells(read: &Read) -> io::Result<map_snow::SnowCells> { map_snow::SnowCells::new(&read.land, &read.bitmaps.perm_snow) }

fn snow(out: &mut Out, read: &Read, recording: &str, hours: &str, given: &str) -> io::Result<()> {
    let cells = snow_cells(read)?;
    out.words("snow grid", &[cells.dimensions()[0], cells.dimensions()[1], cells.largest()]);
    let winter = map_snow::winter::Winter::load(&read.layers, &read.rules, &read.land, &read.regions)?;
    let mut words = f(&[winter.defines.per_province[0], winter.defines.per_province[1], winter.defines.total[0], winter.defines.total[1]]);
    for records in &winter.records { words.push(records.len() as u32); for own in records { words.extend([own.province, own.weight.to_bits()]) } }
    out.words("winter", &words);
    let document = map_snow::winter::read_post_effects(&read.layers)?;
    let (heights, boxes) = map_snow::winter::volumes(&document, |name| !name.ends_with('t'))?;
    let mut lines: Vec<String> = heights.iter().map(|own| format!("{} {} {:?}", own.day, own.night, f(&[own.height, own.fade_distance]))).collect();
    lines.extend(boxes.iter().map(|own| format!("{} {} {} {} {:?} {:?} {:?}", own.day, own.night, own.day_winter.as_deref().unwrap_or("-"), own.night_winter.as_deref().unwrap_or("-"), f(&own.position), f(&own.size), f(&[own.fade_distance]))));
    out.lines("volumes", &lines);
    use replay_data::rows::{Recorded as Value, TableId, tables};
    let recorded = replay::campaign::recorded::Recorded::open_as(Path::new(recording), replay::campaign::recorded::Which::Newest)?;
    let mut rows = Vec::<u32>::new();
    for line in fs::read_to_string(hours)?.lines().filter(|line| !line.trim().is_empty()) {
        let (run, hour) = line.split_once(' ').unwrap();
        let (run, hour): (u32, i32) = (run.parse().unwrap(), hour.trim().parse().unwrap());
        let span = *recorded.index.iter().find(|span| span.run.0 == run && span.first_hour <= hour && hour <= span.last_hour).unwrap();
        for missing in [0, 97] {
            let mut frame = recorded.frame(&span, hour, &[TableId::WeatherProvinces])?;
            if missing != 0 {
                let Ok(all) = frame.complete::<tables::WeatherProvinces>() else { rows.push(0); continue };
                let all: Vec<_> = all.iter().filter(|row| row.id % missing != 5).cloned().collect();
                frame.tables[TableId::WeatherProvinces.index()] = replay_frame::frame::TableView::Truncated { rows: replay_data::rows::TableRows::WeatherProvinces(all.into()), missing: 0 }.into();
            }
            let at = format!("{run} {hour} {missing}");
            let own: Vec<_> = match &*frame.tables[TableId::WeatherProvinces.index()] {
                replay_frame::frame::TableView::Complete(replay_data::rows::TableRows::WeatherProvinces(rows)) | replay_frame::frame::TableView::Truncated { rows: replay_data::rows::TableRows::WeatherProvinces(rows), .. } => rows.to_vec(),
                _ => Vec::new(),
            };
            let complete = matches!(&*frame.tables[TableId::WeatherProvinces.index()], replay_frame::frame::TableView::Complete(_));
            rows.extend([1, u32::from(complete), own.len() as u32]);
            for row in &own { rows.extend([row.id, row.snow as u32, (row.snow >> 32) as u32, u32::from(row.display_snow) | u32::from(row.display_mud) << 8]) }
            let display = own.iter().find(|row| row.id == 0).and_then(|row| match &row.display { Value::Value(Some(display)) => Some(display), _ => None });
            match display {
                None => rows.push(0),
                Some(display) => { rows.extend([1, display.refresh_interval as u32, (display.refresh_interval >> 32) as u32, display.refresh_identity as u32, (display.refresh_identity >> 32) as u32, display.edges.len() as u32]); rows.extend(display.edges.iter().map(|&edge| u32::from(edge))) }
            }
            let grid = map_snow::grid_from_cells(&cells, &frame)?;
            let texels: Vec<u8> = grid.texels.iter().copied().collect();
            let unknown: Vec<u8> = grid.unknown.iter().copied().collect();
            out.put(&format!("{at} snow"), &texels);
            out.put(&format!("{at} unknown"), &unknown);
            let known: Vec<Option<i64>> = grid.province_snow.iter().copied().collect();
            out.words(&format!("{at} factors"), &winter.records.iter().map(|records| map_snow::winter::snow_factor(records, &known, winter.defines).map_or(7, f32::to_bits)).collect::<Vec<_>>());
        }
    }
    fs::write(given, bytemuck::cast_slice(&rows))
}

fn fields(recording: &str, hours: &str, given: &str) -> io::Result<()> {
    use replay_data::rows::TableId;
    let recorded = replay::campaign::recorded::Recorded::open_as(Path::new(recording), replay::campaign::recorded::Which::Newest)?;
    let mut out = Vec::<u32>::new();
    for line in fs::read_to_string(hours)?.lines().filter(|line| !line.trim().is_empty()) {
        let (run, hour) = line.split_once(' ').unwrap();
        let (run, hour): (u32, i32) = (run.parse().unwrap(), hour.trim().parse().unwrap());
        let span = *recorded.index.iter().find(|span| span.run.0 == run && span.first_hour <= hour && hour <= span.last_hour).unwrap();
        let field = map_products::display::weather_field(&recorded.frame(&span, hour, &[TableId::WeatherRegions])?)?;
        out.extend([hour as u32, field.kinds.len() as u32]);
        for (region, kind) in field.kinds.iter() { out.extend([*region, *kind as u32]) }
    }
    fs::write(given, bytemuck::cast_slice(&out))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let tables = executable_tables::installed(Path::new(&args[1])).unwrap().tables;
    let mut out = Out::default();
    std::thread::scope(|scope| {
        std::thread::Builder::new().stack_size(1 << 28).spawn_scoped(scope, || executable_tables::scope(Some(tables), || {
            let done = read(&args[1], &args[2], &args[3]).and_then(|read| match args[0].as_str() {
                "land" => land(&mut out, &read, &mut Input::open(&args[5])?),
                "trees" => forest(&mut out, &read, &mut Input::open(&args[5])?),
                "cost" => cost::cost(&mut out, &read, &mut Input::open(&args[5])?, &args[6], &args[7]),
                "fields" => fields(&args[5], &args[6], &args[7]),
                "snow" => snow(&mut out, &read, &args[5], &args[6], &args[7]),
                "weather" => sky::weather(&mut out, &read, &mut Input::open(&args[5])?),
                "pictures" => pictures::pictures(&mut out, &read, &mut Input::open(&args[5])?, &args[6], args.get(7).map(String::as_str)),
                "rows" => pictures::rows(&mut out, &read, &mut Input::open(&args[5])?, &args[6], args.get(7).map(String::as_str)),
                other => Err(io::Error::other(format!("no command {other}"))),
            });
            if let Err(why) = done { out.lines("refused", &[why.to_string()]) }
        })).unwrap().join().unwrap();
    });
    fs::write(&args[4], out.0).unwrap();
}
