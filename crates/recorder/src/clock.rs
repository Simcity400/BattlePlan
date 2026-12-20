use crate::controller::{Probe, probe_withheld};
use engine_native_memory::Memory;
use engine_native::cgame_state::{self, Clock};
use engine_native_politics::camera_root::{self, Camera};
use engine_native_air::command_inputs;
use serde_json::{Map, Value, json};
use std::{
    ffi::OsString,
    io::{self, BufRead, Write},
};

pub(crate) const USAGE: &str = "battleplan-cli dev clock --pid <game process id>
  Reads the game's clock read-only and prints JSON lines: {\"ready\":true,\"withheld\":{..}} once,
  then {\"clock\":{..}|null,\"withheld\":{..}} for each line read on stdin, until stdin ends.
  Each line also carries state_transfer_done: false while the game saves or loads.
  A field this build withholds is left out of clock and named in withheld with its reason;
  a withheld clock prints {\"ready\":false,\"withheld\":{\"clock\":..}} and fails.";

const PRESENTATION: [&str; 4] = ["paused", "eye", "look_at", "viewport"];

#[derive(Debug)]
pub(crate) struct Sample {
    clock: Clock,
    paused: Option<bool>,
    camera: Option<Camera>,
}

fn once(memory: &impl Memory, base: usize, presentation: bool) -> Option<Sample> {
    let clock = engine_allocation::advisory(|| cgame_state::read_clock(memory, base))?;
    let idler = presentation
        .then(|| command_inputs::in_game_idler(memory, base).ok().flatten())
        .flatten();
    let paused = idler.and_then(|idler| command_inputs::idler_paused(memory, idler).ok());
    let camera = idler
        .filter(|_| paused.is_some())
        .and_then(|idler| camera_root::read_camera(memory, idler));
    Some(Sample {
        clock,
        paused,
        camera,
    })
}

pub(crate) fn campaign_loaded(memory: &impl Memory, base: usize) -> bool {
    engine_allocation::advisory(|| cgame_state::read_clock(memory, base)).is_some()
        && matches!(command_inputs::in_game_idler(memory, base), Ok(Some(_)))
}

pub(crate) fn sample(memory: &impl Memory, base: usize, presentation: bool) -> Option<Sample> {
    let first = once(memory, base, presentation)?;
    let second = once(memory, base, presentation)?;
    (first.clock == second.clock && first.paused == second.paused).then_some(second)
}

fn withheld(presentation: Result<(), &str>) -> Map<String, Value> {
    match presentation {
        Ok(()) => Map::new(),
        Err(reason) => PRESENTATION
            .iter()
            .map(|field| (field.to_string(), reason.into()))
            .collect(),
    }
}

fn clock_json(sample: &Sample) -> Value {
    let c = &sample.clock;
    let mut clock = json!({
        "game_state": c.game_state,
        "hour": c.hour,
        "play_time": c.play_time,
        "seed": c.seed,
        "speed": c.speed,
        "tick_busy": c.tick_busy,
        "play_session_started_at": c.play_session_started_at,
    });
    if let Some(paused) = sample.paused {
        clock["paused"] = paused.into();
    }
    if let Some(camera) = sample.camera.filter(|camera| {
        camera
            .eye
            .iter()
            .chain(&camera.look_at)
            .all(|v| v.is_finite())
    }) {
        clock["eye"] = json!(camera.eye);
        clock["look_at"] = json!(camera.look_at);
        clock["viewport"] = json!(camera.viewport);
    }
    clock
}

fn sample_line(sample: Option<&Sample>, withheld: &Map<String, Value>) -> Value {
    json!({ "clock": sample.map(clock_json), "withheld": withheld })
}

fn ready_line(opened: Result<&Map<String, Value>, &str>) -> Value {
    match opened {
        Ok(withheld) => json!({ "ready": true, "withheld": withheld }),
        Err(reason) => json!({ "ready": false, "withheld": { "clock": reason } }),
    }
}

pub(crate) fn command(args: Vec<OsString>) -> Result<(), String> {
    let pid = match args.as_slice() {
        [flag, pid] if flag == "--pid" => pid.to_str().and_then(|pid| pid.parse::<u32>().ok()),
        _ => None,
    }
    .ok_or(USAGE)?;
    let mut out = io::stdout().lock();
    let mut emit = |line: Value| {
        writeln!(out, "{line}")
            .and_then(|()| out.flush())
            .map_err(|e| e.to_string())
    };
    let probe = match Probe::open_pid(pid) {
        Ok(probe) => probe,
        Err(error) => {
            if probe_withheld(&error) {
                emit(ready_line(Err(error.as_str())))?;
            }
            return Err(error);
        }
    };
    let sites = probe.presentation_sites();
    let presentation = sites.is_ok();
    let withheld = withheld(sites);
    emit(ready_line(Ok(&withheld)))?;
    for line in io::stdin().lock().lines() {
        line.map_err(|e| e.to_string())?;
        let mut line = sample_line(probe.clock(presentation).as_ref(), &withheld);
        match probe.state_transfer_done() {
            Ok(done) => line["state_transfer_done"] = done.into(),
            Err(reason) => line["withheld"]["state_transfer_done"] = reason.into(),
        }
        match probe.country() {
            Ok(country) => {
                line["country"] = country.map_or(Value::Null, |country| {
                    json!({ "name": country.name, "tag": country.tag, "cosmetic": country.cosmetic, "original_or_own": country.original_or_own, "group": country.group })
                });
            }
            Err(reason) => line["withheld"]["country"] = reason.into(),
        }
        emit(line)?;
    }
    Ok(())
}
