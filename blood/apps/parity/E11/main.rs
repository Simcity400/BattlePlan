#![allow(warnings)]
mod calls;
mod pages;
mod recorded;
mod tables;
mod trace;
mod world;

use std::{error::Error, io::Write as _, path::Path};

fn install(game: &str, base: usize) -> Result<(), Box<dyn Error>> {
    let file = std::fs::read(game)?;
    let build = engine_executable::build::hash_executable(file.as_slice())?;
    engine_sites::install_file(&file, &build.sha256, base, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())?;
    engine_executable::executable_tables::enter(Some(engine_executable::executable_tables::initialize_executable(Path::new(game))?));
    Ok(())
}

/// How many stretches of memory and how long the list of calls is, the stretches, each with address and length, and the list.
fn put_game(to: &mut impl std::io::Write, pages: &pages::Pages, list: &str) -> std::io::Result<()> {
    let stretches = pages.stretches();
    to.write_all(&(stretches.len() as u64).to_le_bytes())?;
    to.write_all(&(list.len() as u64).to_le_bytes())?;
    for (address, bytes) in &stretches { to.write_all(&address.to_le_bytes())?; to.write_all(&(bytes.len() as u64).to_le_bytes())?; to.write_all(bytes)? }
    to.write_all(list.as_bytes())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words[..] {
        ["tables", out] => { let mut text = String::new(); tables::write(&mut text); std::fs::write(out, text)? }
        ["made", game, first, count, input, out] => {
            let base = 0x7ff6_0000_0000_usize;
            install(game, base)?;
            let (first, count): (u64, u64) = (first.parse()?, count.parse()?);
            let (mut input, mut out) = (std::io::BufWriter::new(std::fs::File::create(input)?), std::io::BufWriter::new(std::fs::File::create(out)?));
            input.write_all(&(base as u64).to_le_bytes())?;
            for seed in first..first + count {
                let mut kept = calls::Kept::default();
                let mut world = world::make(base, seed);
                for part in 0..2 {
                    if part == 1 { world.go_on() }
                    let mut text = format!("game {seed}.{part}\n");
                    for line in &world.calls { calls::call(&world, base, line, &mut kept, &mut text) }
                    out.write_all(text.as_bytes())?;
                    put_game(&mut input, &world.pages, &format!("game {seed}.{part}\n{}\n", world.calls.join("\n")))?;
                }
            }
        }
        ["recorded", game, trace, captures, input, out] => recorded::run(game, trace, captures.parse()?, input, out)?,
        _ => return Err("usage: events tables OUT | made GAME FIRST COUNT INPUT OUT | recorded GAME TRACE CAPTURES INPUT OUT".into()),
    }
    Ok(())
}
