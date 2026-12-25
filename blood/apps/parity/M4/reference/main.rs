mod marks;
mod sight;
mod units;
mod ways;
mod whole;

use content_reader_layers::{self as layers, ResolvedLayers};
use engine_executable::executable_tables;
use replay::campaign::recorded::{Recorded, Which};
use replay_data::rows::TableId;
use replay_frame::frame::DecodedFrame;
use std::{fs, io, path::Path};

pub struct Out {
    text: String,
    full: bool,
}

impl Out {
    pub fn lines(&mut self, name: &str, lines: &[String]) {
        let mut sum = 0xcbf2_9ce4_8422_2325u64;
        for line in lines {
            for byte in line.bytes().chain([10]) {
                sum = (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
            }
        }
        self.text.push_str(&format!("{name}: {} {sum:016x}\n", lines.len()));
        if self.full {
            for line in lines {
                self.text.push_str(&format!("  {line}\n"));
            }
        }
    }
}

pub fn maybe<T: std::fmt::Display>(value: Option<T>) -> String {
    value.map_or("-".into(), |value| value.to_string())
}

pub struct Files {
    pub layers: ResolvedLayers,
    pub land: content_reader_map::map::MapData,
    pub defines: content_reader_defines::defines::Defines,
}

fn files(game: &str, user: &str, cache: &str) -> io::Result<Files> {
    let options = layers::GatherOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache.into(), dlc_order: None };
    let layers = layers::gather(&options)?.layers;
    let loader = map_content::loader::Loader::new(&layers);
    let (land, defines) = (loader.map()?, loader.defines()?);
    Ok(Files { layers, land, defines })
}

fn read_hours(path: &str) -> io::Result<Vec<(u32, i32)>> {
    Ok(fs::read_to_string(path)?
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(run, hour)| (run.parse().unwrap(), hour.trim().parse().unwrap()))
        .collect())
}

fn each_hour(recording: &str, hours: &str, tables: &[TableId], mut ask: impl FnMut(&str, &DecodedFrame) -> io::Result<()>) -> io::Result<()> {
    let recorded = Recorded::open_as(Path::new(recording), Which::Newest)?;
    for (run, hour) in read_hours(hours)? {
        let span = *recorded.index.iter().find(|span| span.run.0 == run && span.first_hour <= hour && hour <= span.last_hour).unwrap();
        ask(&format!("{run} {hour}"), &recorded.frame(&span, hour, tables)?)?;
    }
    Ok(())
}

fn run(args: &[String], out: &mut Out) -> io::Result<()> {
    if args[0] == "whole" {
        return whole::told(out, &args[5], &args[3]);
    }
    let files = files(&args[1], &args[2], &args[3])?;
    match args[0].as_str() {
        "sight" => {
            let content = sight::Content::read(&files)?;
            each_hour(&args[5], &args[6], sight::TABLES, |at, frame| sight::told(out, at, frame, &content))
        }
        "units" => {
            let (sight, rules) = (sight::Content::read(&files)?, units::Rules::read(&files)?);
            each_hour(&args[5], &args[6], units::TABLES, |at, frame| units::told(out, at, frame, &sight, &rules))
        }
        "moves" => {
            let land = ways::Land::read(&files)?;
            each_hour(&args[5], &args[6], &TableId::ALL, |at, frame| ways::told(out, at, frame, &land))
        }
        "clock" => {
            let mut clock = units::clock::Clock::default();
            let (sight, rules, land) = (sight::Content::read(&files)?, units::Rules::read(&files)?, ways::Land::read(&files)?);
            units::clock::side(&mut clock, &args[5], &read_hours(&args[6])?, &files)?;
            let recorded = Recorded::open_as(Path::new(&args[5]), Which::Newest)?;
            for (run, hour) in read_hours(&args[7])? {
                let span = *recorded.index.iter().find(|span| span.run.0 == run && span.first_hour <= hour && hour <= span.last_hour).unwrap();
                clock.time("frame: the rows of 60 tables at a new hour", || rows_read(&recorded.frame(&span, hour, units::TABLES).unwrap()));
            }
            each_hour(&args[5], &args[7], &TableId::ALL, |_, frame| {
                units::clock::units(&mut clock, frame, &sight, &rules)?;
                ways::clocked(&mut clock, frame, &land)
            })?;
            clock.tell(&mut out.text);
            Ok(())
        }
        "glides" => {
            let (rules, mut held) = (units::Rules::read(&files)?, units::Gliding::default());
            each_hour(&args[5], &args[6], units::TABLES, |at, frame| held.told(out, at, frame, &rules))
        }
        "marks" => marks::told(out, &args[5], &read_hours(&args[6])?),
        other => Err(io::Error::other(format!("{other} is no command"))),
    }
}

fn rows_read(frame: &DecodedFrame) -> u64 {
    viewer_foundation::tables::rows::<replay_data::rows::tables::Divisions>(frame).map_or(0, |held| held.rows().len() as u64)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    replay_combat::install();
    let tables = executable_tables::installed(Path::new(&args[1])).unwrap().tables;
    let mut out = Out { text: String::new(), full: args.len() > 7 };
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(1 << 28)
            .spawn_scoped(scope, || executable_tables::scope(Some(tables), || {
                if let Err(why) = run(&args, &mut out) {
                    out.text.push_str(&format!("refused: {why}\n"));
                }
            }))
            .unwrap()
            .join()
            .unwrap();
    });
    fs::write(&args[4], out.text).unwrap();
}
