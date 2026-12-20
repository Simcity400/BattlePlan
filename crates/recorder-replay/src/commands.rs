use replay_capture_spool::commands;
use replay_recording::control::ControlRecord;
use serde_json::json;
use std::{ffi::OsString, path::Path};

mod coverage;

const USAGE: &str =
    "battleplan-cli dev commands <recording.battleplan> [--branch <id>] [--events]";

pub fn player_commands(args: Vec<OsString>) -> Result<(), String> {
    let Some(path) = args.first() else {
        return Err(USAGE.into());
    };
    let mut branch = None;
    let mut events = false;
    let mut rest = args[1..].iter();
    while let Some(arg) = rest.next() {
        if arg == "--events" {
            events = true;
        } else if arg == "--branch" {
            branch = Some(
                rest.next()
                    .and_then(|arg| arg.to_str())
                    .and_then(|arg| arg.parse::<u64>().ok())
                    .ok_or(USAGE)?,
            );
        } else {
            return Err(USAGE.into());
        }
    }
    let replay =
        replay::campaign::recorded::Recorded::open_path_cli(Path::new(path)).map_err(|error| error.to_string())?;
    let branches: Vec<_> = replay
        .branches
        .iter()
        .filter(|item| branch.is_none_or(|id| item.id == id))
        .map(|item| item.id)
        .collect();
    if branch.is_some() && branches.is_empty() {
        return Err("command branch is absent".into());
    }
    for branch in branches {
        let analysis = commands::analyze(&replay.sessions, &replay.controls, branch)
            .map_err(|error| error.to_string())?;
        println!(
            "{}",
            json!({ "branch": branch, "metric": "player-issued synchronized gameplay orders per observed unpaused real minute", "analysis": analysis, "origin_scope": "APM counts player-issued gameplay orders during unpaused play. Paused orders are separate counts and paused time is excluded. AI-country orders and automatic maintenance are excluded. Autonomous execution of a battle plan adds no player orders. Exact APM requires complete provenance; confirmed_orders_per_minute remains available with ambiguous kinds listed separately. Missing capture coverage withholds both rates. Local camera and keyboard activity are not replicated." })
        );
        if events {
            for control in replay.controls.iter() {
                if let ControlRecord::PlayerCommands { session, packet } = control {
                    if packet.branch != branch {
                        continue;
                    }
                    let batch = packet.unpack().map_err(|error| error.to_string())?;
                    println!(
                        "{}",
                        json!({ "session": session, "branch": branch, "world": packet.world, "capture": packet.capture, "packet": packet.ordinal, "lost": packet.lost, "kinds": batch.kinds, "actors": batch.actors, "departures": batch.departures, "events": batch.events, "coverage": batch.spans, "clock": batch.clock })
                    );
                }
            }
        }
    }
    Ok(())
}

pub fn inspect(args: &[OsString], usage: fn() -> String) -> Result<(), String> {
    if let [path] = args {
        return crate::replay_io::inspect(Path::new(path));
    }
    if let [path, option] = args && option == "--coverage" {
        return coverage::write(Path::new(path), &mut std::io::stdout().lock())
            .map_err(|error| format!("{}: {error}", Path::new(path).display()));
    }
    let (path, options) = args.split_first().ok_or_else(usage)?;
    let (mut needle, mut hour, mut branch) = (None, None, None);
    for pair in options.chunks(2) {
        let [option, value] = pair else {
            return Err(usage());
        };
        let value = value.to_str().ok_or_else(usage)?;
        let slot = match option.to_str() {
            Some("--characters") => &mut needle,
            Some("--hour") => &mut hour,
            Some("--branch") => &mut branch,
            _ => return Err(usage()),
        };
        if slot.replace(value).is_some() {
            return Err(usage());
        }
    }
    let (Some(needle), Some(hour), Some(branch)) = (needle, hour, branch) else {
        return Err(usage());
    };
    crate::replay_io::inspect_characters(
        Path::new(path),
        needle,
        hour.parse()
            .map_err(|_| "--hour requires an engine i32 hour".to_string())?,
        branch
            .parse()
            .map_err(|_| "--branch requires a u64 branch id".to_string())?,
    )
}
