use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use engine_dlc::{cdlc_manager, cdlc_manager::mounts_match};
use engine_executable::build::hash_executable;
use engine_native_memory::{capture_text::Owned as Descriptor, walk::Outcome};
use engine_native::cprovince::definition::{MovementCensus, read_movement_census};
use content_reader_layers::content::{GatherOptions, gather};
use content_reader_map::movement::MovementMap;
use serde_json::{Value, json};

use crate::windows::{self, Process, ProcessMemory};
use recorder_platform::games::{Discovery, choose_game};

pub const USAGE: &str =
    "battleplan-cli dev movement-oracle [--user-dir <directory>] [--report <file.json>] [--show <n>]";

pub fn command(args: Vec<OsString>) -> Result<(), String> {
    let started = Instant::now();
    let mut user = None;
    let mut report_path = None;
    let mut show = 20_usize;
    let mut args = args.into_iter();
    while let Some(option) = args.next() {
        if option == "--help" || option == "-h" {
            println!("{USAGE}");
            return Ok(());
        }
        let value = args.next().ok_or(USAGE)?;
        match option.to_str() {
            Some("--user-dir") if user.is_none() => user = Some(PathBuf::from(value)),
            Some("--report") if report_path.is_none() => report_path = Some(PathBuf::from(value)),
            Some("--show") => {
                show = value
                    .to_str()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--show requires a count")?
            }
            _ => return Err(USAGE.into()),
        }
    }
    let process = loop {
        let game = match choose_game(&windows::game_processes()?) {
            Discovery::One(game) => game,
            Discovery::None => return Err("no hoi4.exe is running; load a save first".into()),
            Discovery::Several(several) => return Err(several.to_string()),
        };
        if let Some(process) = Process::open_selected(&game, false)? {
            break process;
        }
    };
    let pid = process.pid;
    engine_executable::executable_tables::initialize_executable(&process.path)
        .map_err(|error| format!("Cannot prepare game tables: {error}"))?;
    let file = fs::read(&process.path).map_err(|e| e.to_string())?;
    let exe = hash_executable(file.as_slice()).map_err(|e| e.to_string())?;
    let name = process
        .path
        .file_name()
        .ok_or("game executable has no name")?;
    let base = windows::modules(pid)?
        .into_iter()
        .find(|module| module.path.file_name() == Some(name))
        .ok_or("game module not found")?
        .base;
    engine_sites::install_file(&file, &exe.sha256, base, engine_executable::fixed_tokens::check)
        .map_err(|w| w.to_string())?
        .layouts()
        .map_err(|withheld| format!("the movement oracle is withheld: {withheld}"))?;
    let user = match user {
        Some(user) => user,
        None => crate::directories::resolve_user_directory()?,
    };
    let content = gather(&GatherOptions {
        game_dir: process
            .path
            .parent()
            .ok_or("game executable has no folder")?
            .to_owned(),
        user_dir: user.clone(),
        cache_dir: crate::directories::cache_directory(),
        dlc_order: None,
    })
    .map_err(|e| e.to_string())?;
    println!(
        "Content: {} files, user {}, {} mods.",
        content.stats.files,
        user.display(),
        content.mods.len()
    );
    let memory = ProcessMemory(&process.handle);
    let mut mounts =
        vec![Descriptor::default(); cdlc_manager::observe_counts(&memory, base).mounts];
    let outcome = cdlc_manager::observe_search_path_owned(&memory, base, &mut mounts, true);
    verify_content_order(
        content.unproven_note().as_deref(),
        outcome,
        &mounts,
        &content.expected_mounts,
    )?;
    let defines = content_reader_defines::defines::read(&content.layers).map_err(|e| e.to_string())?;
    let map = MovementMap::read(&content.layers, &defines)
        .map_err(|e| format!("movement map refused: {e}"))?;
    let census =
        read_movement_census(&memory, base).map_err(|e| format!("game province census: {e}"))?;
    let report = compare(&census, &map);
    report.print(show);
    let report_path = match report_path {
        Some(path) => path,
        None => crate::directories::default_capture_directory()
            .join("movement_oracle")
            .join(format!(
                "movement-oracle-{}.json",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_err(|e| e.to_string())?
                    .as_secs()
            )),
    };
    if let Some(parent) = report_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut value = report.json();
    value["process"] = json!({"pid": pid, "path": process.path, "module_base": base});
    fs::write(
        &report_path,
        serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("{}: {e}", report_path.display()))?;
    println!(
        "Report: {} ({:.1} s)",
        report_path.display(),
        started.elapsed().as_secs_f64()
    );
    report.outcome()
}

fn verify_content_order(
    order_note: Option<&str>,
    outcome: Outcome,
    observed: &[Descriptor],
    expected: &[String],
) -> Result<(), String> {
    let refuse = |reason: String| Err(format!("content load order unverified: {reason}"));
    if let Some(note) = order_note {
        return refuse(note.to_owned());
    }
    match outcome {
        Outcome::Rows { len } if mounts_match(&observed[..len], expected) => Ok(()),
        Outcome::Rows { len } => refuse(format!(
            "the game's {len} successful mounts differ from the content stack's {} in membership or priority order",
            expected.len()
        )),
        Outcome::Truncated { len, unread_rows } => refuse(format!(
            "the game's search path grew while read ({len} read, {unread_rows} unread)"
        )),
        Outcome::Unavailable { reason } => refuse(format!("game search path {reason}")),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Difference {
    province: u32,
    entry: Option<usize>,
    field: &'static str,
    game: String,
    content: String,
}

#[derive(Debug, Default)]
struct Report {
    census_records: u32,
    content_records: usize,
    provinces: usize,
    entries: usize,
    unreadable: Vec<(u32, &'static str)>,
    counts: BTreeMap<&'static str, usize>,
    differences: Vec<Difference>,
}

impl Report {
    fn differ(
        &mut self,
        province: u32,
        entry: Option<usize>,
        field: &'static str,
        game: impl ToString,
        content: impl ToString,
    ) {
        *self.counts.entry(field).or_default() += 1;
        self.differences.push(Difference {
            province,
            entry,
            field,
            game: game.to_string(),
            content: content.to_string(),
        });
    }

    fn total(&self) -> usize {
        self.counts.values().sum()
    }

    fn print(&self, show: usize) {
        println!(
            "Movement oracle: {} game records, {} content records; {} provinces and {} neighbour entries compared.",
            self.census_records, self.content_records, self.provinces, self.entries
        );
        println!(
            "Unreadable provinces: {}; differences: {}.",
            self.unreadable.len(),
            self.total()
        );
        for (field, count) in &self.counts {
            println!("  {field}: {count}");
        }
        for (province, reason) in self.unreadable.iter().take(show) {
            println!("  unreadable province {province}: {reason}");
        }
        for difference in self.differences.iter().take(show) {
            println!(
                "  province {}{} {}: game {} / content {}",
                difference.province,
                difference
                    .entry
                    .map_or(String::new(), |entry| format!(" entry {entry}")),
                difference.field,
                difference.game,
                difference.content
            );
        }
    }

    fn json(&self) -> Value {
        json!({
            "census_records": self.census_records,
            "content_records": self.content_records,
            "provinces_compared": self.provinces,
            "entries_compared": self.entries,
            "unreadable": self.unreadable.iter().map(|(province, reason)| json!({"province": province, "reason": reason})).collect::<Vec<_>>(),
            "difference_counts": self.counts,
            "differences_total": self.total(),
            "differences": self.differences.iter().map(|d| json!({"province": d.province, "entry": d.entry, "field": d.field, "game": d.game, "content": d.content})).collect::<Vec<_>>(),
        })
    }

    fn outcome(&self) -> Result<(), String> {
        if self.total() == 0 && self.unreadable.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "movement oracle failed: {} differences, {} unreadable provinces",
                self.total(),
                self.unreadable.len()
            ))
        }
    }
}

fn compare(census: &MovementCensus, map: &MovementMap) -> Report {
    let mut report = Report {
        census_records: census.records,
        content_records: map.records(),
        ..Default::default()
    };
    if census.records as usize != map.records() {
        report.differ(0, None, "record_count", census.records, map.records());
    }
    for (index, result) in census.provinces.iter().enumerate() {
        let province = index as u32 + 1;
        let definition = match result {
            Ok(definition) => definition,
            Err(reason) => {
                report.unreadable.push((province, reason));
                continue;
            }
        };
        let Some(derived) = map.neighbour_records(province) else {
            report.differ(province, None, "province", "present", "unknown");
            continue;
        };
        let derived: Vec<_> = derived.collect();
        report.provinces += 1;
        match map.terrain(province) {
            Some(terrain) => {
                if terrain.flags != definition.terrain_flags {
                    report.differ(
                        province,
                        None,
                        "terrain_flags",
                        definition.terrain_flags,
                        terrain.flags,
                    );
                }
                if terrain.index != definition.terrain_index {
                    report.differ(
                        province,
                        None,
                        "terrain_index",
                        definition.terrain_index,
                        terrain.index,
                    );
                }
            }
            None => report.differ(
                province,
                None,
                "unclaimed_terrain",
                format!(
                    "flags {} ordinal {}",
                    definition.terrain_flags, definition.terrain_index
                ),
                "not derived: no definition row claims this record",
            ),
        }
        if definition.neighbours.len() != derived.len() {
            report.differ(
                province,
                None,
                "neighbour_count",
                definition.neighbours.len(),
                derived.len(),
            );
        }
        for (entry, (game, content)) in definition.neighbours.iter().zip(&derived).enumerate() {
            report.entries += 1;
            let at = Some(entry);
            if game.id != content.to {
                report.differ(province, at, "neighbour_id", game.id, content.to);
                continue;
            }
            if Some(game.crossing_kind) != content.kind {
                report.differ(
                    province,
                    at,
                    "crossing_kind",
                    game.crossing_kind,
                    content
                        .kind
                        .map_or_else(|| "unavailable".into(), |kind| kind.to_string()),
                );
            }
            if game.flag != u8::from(content.no_midpoint) {
                report.differ(
                    province,
                    at,
                    "midpoint_flag",
                    game.flag,
                    u8::from(content.no_midpoint),
                );
            }
            match content.distance {
                Some(distance) if distance == game.distance => {}
                Some(distance) => report.differ(province, at, "distance", game.distance, distance),
                None => {
                    let pair = (province.min(content.to), province.max(content.to));
                    let reason = map
                        .unavailable_edges()
                        .get(&pair)
                        .map_or("no reason recorded", String::as_str);
                    report.differ(
                        province,
                        at,
                        "distance",
                        game.distance,
                        format!("unavailable: {reason}"),
                    );
                }
            }
            if game.crossing != content.crossing {
                report.differ(
                    province,
                    at,
                    "crossing_point",
                    format!("{:?}", game.crossing),
                    format!("{:?}", content.crossing),
                );
            }
        }
    }
    report
}
