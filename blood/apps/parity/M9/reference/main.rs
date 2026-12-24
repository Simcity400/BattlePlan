use content_reader_layers::{self as layers, ResolvedLayers};
use content_reader_mesh::mesh::MeshProducts as _;
use engine_executable::executable_tables;
use std::{collections::BTreeSet, fs, io, path::Path};
use viewer_models::{ModelLibrary, m9};

pub struct Read {
    pub layers: ResolvedLayers,
    pub decode: content_reader_image::native::Decode,
}

fn read(game: &str, user: &str, cache: &str) -> io::Result<Read> {
    let options = layers::GatherOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache.into(), dlc_order: None };
    let mut layers = layers::gather(&options)?.layers;
    if let Ok(id) = std::env::var("M9_VISUAL") {
        let options = layers::ResolveOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache.into() };
        layers::content::visual::apply(&mut layers, &options, &[layers::content::visual::Choice { id, name: "a look".into() }], &[], &false.into())?;
    }
    let decode = content_reader_settings::settings::read_keys(Path::new(user))?.texture_decode();
    Ok(Read { layers, decode })
}

/// Every entity and mesh that the files declare, in one of `parts` shares.
fn share(read: &Read, part: usize, parts: usize) -> io::Result<Vec<String>> {
    let roster = read.layers.descriptor_roster()?;
    let names: BTreeSet<String> = roster.entity_names().map(str::to_owned).chain(roster.mesh_definitions().keys().cloned()).collect();
    Ok(names.into_iter().enumerate().filter(|(at, _)| at % parts == part).map(|(_, name)| name).collect())
}

/// `models` and `poses`: what the files say of every model, and how each stands at six moments in some dozen ways of playing.
fn models(read: &Read, part: usize, parts: usize, poses: bool, only: Option<&str>) -> io::Result<Vec<String>> {
    let names = match only { Some(name) => vec![name.to_owned()], None => share(read, part, parts)? };
    let roster = read.layers.descriptor_roster()?;
    let mut out = Vec::new();
    for names in names.chunks(40) {
        let mut warnings = Vec::new();
        let library = ModelLibrary::load(&read.layers, read.decode, roster.descriptor_job().view(), names, &mut warnings)?;
        for slot in 0..library.meshes.len() { if poses { m9::poses(&library, slot, &mut out) } else { m9::describe(&library, slot, &mut out) } }
        out.extend(warnings.into_iter().map(|(_, why)| format!("said {why}")));
    }
    Ok(out)
}

fn run(args: &[String]) -> io::Result<Vec<String>> {
    let read = read(&args[2], &args[3], &args[4])?;
    match args[1].as_str() {
        "models" | "poses" => models(&read, args[6].parse().unwrap(), args[7].parse().unwrap(), args[1] == "poses", args.get(8).map(String::as_str)),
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
