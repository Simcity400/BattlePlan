mod cost;
mod crowd;
mod input;
mod pictures;

use content_reader_layers::{self as layers, ResolvedLayers};
use content_reader_mesh::mesh::MeshProducts as _;
use engine_executable::executable_tables;
use std::{collections::BTreeSet, fs, io, path::Path, sync::Arc};
use viewer_gpu::camera::{MapDefines, MapSize, stored_tilt};
use viewer_models::{ModelLibrary, m9};

pub struct Read {
    pub layers: ResolvedLayers,
    pub decode: content_reader_image::native::Decode,
    pub size: MapSize,
    pub defines: MapDefines,
    /// Only what draws needs it.
    pub ground: Option<Ground>,
}
pub struct Ground {
    pub bitmaps: viewer_gpu::asset_bitmaps::AssetBitmaps,
    pub files: content_reader_key_names::terrain::DefaultMap,
    pub effects: [Arc<shader_pipeline::library::Effect>; 5],
}

pub fn card() -> io::Result<(wgpu::Device, wgpu::Queue)> {
    let instance = shader_pipeline::gpu::instance();
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    let adapter = viewer_gpu::gpu_contract::select_adapter(&adapters, None)?;
    pollster::block_on(adapter.request_device(&viewer_gpu::gpu_contract::map_device_descriptor(&adapter))).map_err(io::Error::other)
}

fn read(game: &str, user: &str, cache: &str, draws: bool) -> io::Result<Read> {
    let options = layers::GatherOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache.into(), dlc_order: None };
    let mut layers = layers::gather(&options)?.layers;
    if let Ok(id) = std::env::var("M9_VISUAL") {
        let options = layers::ResolveOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache.into() };
        layers::content::visual::apply(&mut layers, &options, &[layers::content::visual::Choice { id, name: "a look".into() }], &[], &false.into())?;
    }
    let keys = content_reader_settings::settings::read_keys(Path::new(user))?;
    let decode = keys.texture_decode();
    let loader = map_content::loader::Loader::new(&layers);
    let size = MapSize::of(&loader.map()?);
    let rules = loader.defines()?;
    let ground = if draws {
        let (terrain, files) = loader.terrain()?;
        let art_rules = content_reader_defines::defines::graphics_for(&rules, &layers);
        let bitmaps = viewer_world::map_assets::load_asset_bitmaps(Some(&loader), &layers, size, &terrain, &files)?;
        let effects = viewer_world::map_assets::Shaders::load(&layers, &rules, &art_rules, size, decode)?.m5_effects();
        Some(Ground { bitmaps, files, effects })
    } else { None };
    let tilt = stored_tilt(keys.f32_or_constructed(&["camera_tilt"], content_reader_settings::settings::constructed::CAMERA_TILT).unwrap());
    let defines = MapDefines::load(&rules, tilt)?;
    Ok(Read { ground, size, defines, decode, layers })
}

/// Every entity and mesh that the files declare, in one of `parts` shares.
fn share(read: &Read, part: usize, parts: usize) -> io::Result<Vec<String>> {
    let roster = read.layers.presentation().descriptor_roster()?;
    let names: BTreeSet<String> = roster.entity_names().map(str::to_owned).chain(roster.mesh_definitions().keys().cloned()).collect();
    Ok(names.into_iter().enumerate().filter(|(at, _)| at % parts == part).map(|(_, name)| name).collect())
}

/// `models` and `poses`: what the files say of every model, and how each stands at six moments in some dozen ways of playing.
fn models(read: &Read, part: usize, parts: usize, what: &str, only: Option<&str>) -> io::Result<Vec<String>> {
    let names = match only { Some(name) => vec![name.to_owned()], None => share(read, part, parts)? };
    let roster = read.layers.presentation().descriptor_roster()?;
    let mut out = Vec::new();
    for names in names.chunks(40) {
        let mut warnings = Vec::new();
        let library = ModelLibrary::load(read.layers.presentation(), read.decode, roster.descriptor_job().view(), names, &mut warnings)?;
        for slot in 0..library.meshes.len() { if what != "poses" { m9::describe(&library, slot, &mut out) } if what != "models" { m9::poses(&library, slot, &mut out) } }
        out.extend(warnings.into_iter().map(|(_, why)| format!("said {why}")));
    }
    Ok(out)
}

fn run(args: &[String]) -> io::Result<Vec<String>> {
    let read = read(&args[2], &args[3], &args[4], ["pictures", "wall", "cost"].contains(&args[1].as_str()))?;
    match args[1].as_str() {
        "models" | "poses" | "every" => models(&read, args[6].parse().unwrap(), args[7].parse().unwrap(), &args[1], args.get(8).map(String::as_str)),
        "crowds" => crowd::crowds(&read, &mut input::Input::open(&args[6])?),
        "ways" => Ok(crowd::ways(&read, &mut input::Input::open(&args[6])?)),
        "table" => crowd::table(&read, &mut input::Input::open(&args[6])?),
        "cost" => cost::cost(&read, &mut input::Input::open(&args[6])?),
        "pictures" | "wall" => pictures::pictures(&read, &mut input::Input::open(&args[6])?, &args[7], args.get(8).map(String::as_str), args[1] == "wall"),
        other => Err(io::Error::other(format!("no command {other}"))),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let tables = executable_tables::installed(Path::new(&args[2])).unwrap().tables;
    let work = std::thread::Builder::new().stack_size(1 << 28).spawn(move || {
        let lines = executable_tables::scope(Some(tables), || run(&args)).unwrap_or_else(|why| vec![format!("refused {why}")]);
        fs::write(&args[5], lines.join("\n")).unwrap();
    });
    work.unwrap().join().unwrap();
}
