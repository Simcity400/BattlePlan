use std::path::Path;
use std::sync::atomic::AtomicBool;

use app_agent::envelope::Failure;
use app_agent::request::Request;
use app_state::session::{Recording, default_branch};
use naval_record::Source;
use naval_setup::report::Report;
use naval_setup::search::{Free, Goal, Limits, Progress};
use naval_setup::setup::{Setup, Side};
use naval_setup::share::{self, Shared};
use serde_json::{Value, json};

use crate::data;
use crate::io::Reader;
use crate::shell::simulator::{self, Bench, Folders};

const VERSUS: &str = " vs ";

struct Opened {
    bench: Bench,
    recording: Option<(Recording, Reader)>,
}

impl std::ops::Deref for Opened {
    type Target = Bench;

    fn deref(&self) -> &Bench {
        &self.bench
    }
}

fn unread(why: impl std::fmt::Display) -> Failure {
    Failure::failed("simulator.unread", format!("The game's ships could not be read: {why}"))
}

fn open(request: &Request) -> Result<Opened, Failure> {
    let (game, user) = super::resolved_install_dirs(request.data.as_deref());
    if game.as_os_str().is_empty() || user.as_os_str().is_empty() {
        return Err(Failure::unavailable("simulator.noGame", "No game folder is set.").hint("Choose the folders in Settings."));
    }
    let recording = if request.get("recording").is_some() {
        let path = super::recording_of(request)?;
        Some(crate::io::open(&path, &Default::default()).map_err(|why| data::open_failure(&path, &why, data::Unopened::of_file(&path)))?)
    } else if request.get("hour").is_some() {
        return Err(Failure::usage("args.missing", "--hour needs --recording, the recording to read at that hour."));
    } else {
        None
    };
    let cache = dashboard_core::config::Config::content_cache_dir_in(&super::user_folders(request.data.as_deref())).map_err(unread)?;
    let bench = simulator::open(&Folders { game, user, cache }, recording.as_ref().map(|(_, reader)| reader)).map_err(unread)?;
    Ok(Opened { bench, recording })
}

struct Recorded<'a> {
    reader: &'a Reader,
    branch: u64,
    last: i32,
    asked: Option<i32>,
}

impl Recorded<'_> {
    fn read<T>(&self, read: impl FnOnce(&Source<'_>) -> T) -> Result<T, Failure> {
        simulator::from_recording(Some(self.reader), self.branch, read).map_err(|why| Failure::failed("data.unreadable", why))
    }
}

impl Opened {
    fn recorded(&self, request: &Request) -> Result<Recorded<'_>, Failure> {
        let (recording, reader) = self.recording.as_ref().ok_or_else(|| Failure::usage("args.missing", "`battle N` needs --recording, the recording that holds the battle."))?;
        let main = default_branch(&recording.branches);
        let read = main.and_then(|main| Some((main, timeline::Span::new(main.extent.first, main.extent.last)?)));
        let (main, span) = read.ok_or_else(|| Failure::failed("data.unreadable", "The recording holds no history."))?;
        let asked = super::when_of(request, "hour")?;
        if let Some(hour) = asked.filter(|hour| !span.contains(*hour)) {
            return Err(data::outside(hour, main.id, span));
        }
        Ok(Recorded { reader, branch: main.id, last: span.last(), asked })
    }
}

fn battle(request: &Request, opened: &Opened, wanted: &str) -> Result<Setup, Failure> {
    let held = opened.recorded(request)?;
    let battles = held.read(naval_record::battles)?.value;
    let battle = wanted.trim().parse().ok().and_then(|at: usize| battles.get(at));
    let battle = battle.ok_or_else(|| Failure::usage("simulator.battle", format!("The recording has {} naval battles, numbered from 0.", battles.len())))?;
    let hour = held.asked.unwrap_or(battle.start_hour);
    let mut fought = held.read(|source| naval_record::battle(source, &battle.id, hour))?.map_err(|why| Failure::failed("data.unreadable", why))?;
    opened.lab.settle(&mut fought.setup, &fought.bonuses);
    Ok(fought.setup)
}

fn saved(text: &str) -> Result<Option<Shared>, Failure> {
    let unread = |why: String| Failure::usage("simulator.setup", why).hint("Pass a code that starts with BPN1, or a JSON file from `simulator setup`.");
    if text.contains(VERSUS) && !Path::new(text).is_file() {
        return Ok(None);
    }
    if text.trim_start().starts_with("BPN") {
        return share::decode(text).map(Some).map_err(|error| unread(error.to_string()));
    }
    let path = Path::new(text);
    if !path.is_file() && path.extension().is_none_or(|kind| !kind.eq_ignore_ascii_case("json")) {
        return Ok(None);
    }
    let bytes = std::fs::read(path).map_err(|error| unread(format!("{text}: {error}")))?;
    let value: Value = serde_json::from_slice(&bytes).map_err(|error| unread(format!("{text}: {error}")))?;
    if let Ok(shared) = serde_json::from_value::<Shared>(value.clone()) {
        return Ok(Some(shared));
    }
    serde_json::from_value::<Setup>(value).map(|setup| Some(Shared::Battle(Box::new(setup)))).map_err(|error| unread(format!("{text}: {error}")))
}

fn fleet(opened: &Opened, wanted: &str) -> Result<Side, Failure> {
    let wanted = wanted.trim();
    if let Some((_, side)) = opened.catalogue.enemies.iter().find(|(name, _)| name.eq_ignore_ascii_case(wanted)) {
        return Ok(side.clone());
    }
    match saved(wanted)? {
        Some(Shared::Fleet(side)) => return Ok(*side),
        Some(Shared::Battle(_) | Shared::Design(_)) => return Err(Failure::usage("simulator.setup", format!("{wanted} does not hold a fleet."))),
        None => {}
    }
    let year = match wanted.split_once(':') {
        Some((tag, year)) => year.parse().ok().map(|year| (tag, year)),
        None => opened.catalogue.years.first().map(|&year| (wanted, year)),
    };
    let (tag, year) = year.ok_or_else(|| Failure::usage("simulator.navy", format!("{wanted} is not a country and start year, such as GER:1936.")))?;
    opened.lab.navy(tag, year).map(|navy| navy.side).map_err(|error| Failure::usage("simulator.navy", error.to_string()))
}

fn named(request: &Request, opened: &Opened, wanted: &str) -> Result<Shared, Failure> {
    if let Some(at) = wanted.strip_prefix("battle ") {
        return Ok(Shared::Battle(Box::new(battle(request, opened, at)?)));
    }
    let Some((own, enemy)) = wanted.split_once(VERSUS) else { return Ok(Shared::Fleet(Box::new(fleet(opened, wanted)?))) };
    Ok(Shared::Battle(Box::new(Setup { sides: [fleet(opened, own)?, fleet(opened, enemy)?], ..Setup::default() })))
}

pub fn setup(request: &Request) -> Result<Value, Failure> {
    let wanted = request.str("setup").unwrap_or_default();
    let held = match saved(wanted)? {
        Some(held) => held,
        None => named(request, &open(request)?, wanted)?,
    };
    Ok(json!({ "held": value(&held)?, "code": code(&held)? }))
}

fn fought(request: &Request, opened: &Opened) -> Result<Setup, Failure> {
    let wanted = request.str("setup").unwrap_or_default();
    let held = match saved(wanted)? {
        Some(held) => held,
        None => named(request, opened, wanted)?,
    };
    let Shared::Battle(setup) = held else { return Err(Failure::usage("simulator.setup", "That holds a fleet or a design, not a battle.")) };
    let missing = opened.catalogue.missing(&setup);
    if !missing.is_empty() {
        return Err(Failure::usage("simulator.missing", format!("The game and mods don't have {}.", missing.join(", "))));
    }
    Ok(*setup)
}

fn value<T: serde::Serialize>(held: &T) -> Result<Value, Failure> {
    serde_json::to_value(held).map_err(|error| Failure::internal(error.to_string()))
}

fn code(held: &Shared) -> Result<String, Failure> {
    share::encode(held).map_err(|error| Failure::internal(error.to_string()))
}

pub fn catalogue(request: &Request) -> Result<Value, Failure> {
    let opened = open(request)?;
    let mut all = value(&*opened.catalogue)?;
    let only = request.list("fields");
    if let Some(held) = all.as_object_mut() {
        if opened.recording.is_some() {
            let recorded = opened.recorded(request)?;
            let hour = recorded.asked.unwrap_or(recorded.last);
            let (listed, _) = recorded.read(|source| simulator::listed(source, recorded.branch, hour))?;
            held.insert("recorded".into(), value(&listed)?);
        }
        held.retain(|key, _| only.is_empty() || only.contains(key));
    }
    Ok(all)
}

pub fn run(request: &Request) -> Result<Value, Failure> {
    let opened = open(request)?;
    let setup = fought(request, &opened)?;
    let most = request.int("battles").and_then(|most| u32::try_from(most).ok()).unwrap_or(naval_lab::simulate::MOST_BATTLES);
    let mut last: Option<Report> = None;
    let stop = AtomicBool::new(false);
    opened.lab.simulate(&setup, most, &stop, |report| last = Some(report)).map_err(unread)?;
    let mut out = value(&last)?;
    if let Some(held) = out.as_object_mut()
        && !request.flag("full")
    {
        for heavy in ["hours", "losses", "settings"] {
            held.remove(heavy);
        }
    }
    Ok(json!({ "report": out, "code": code(&Shared::Battle(Box::new(setup)))? }))
}

fn goal(text: Option<&str>) -> Goal {
    match text {
        Some("win-chance") => Goal::WinChance,
        Some("fewest-losses") => Goal::FewestLosses,
        Some("capitals-sunk") => Goal::CapitalsSunk,
        Some("convoys-sunk") => Goal::ConvoysSunk,
        Some("cheapest-win") => Goal::CheapestWin,
        _ => Goal::Trade,
    }
}

pub fn search(request: &Request) -> Result<Value, Failure> {
    let opened = open(request)?;
    let setup = fought(request, &opened)?;
    let side = u8::from(request.str("side") == Some("enemy"));
    let wanted = request.list("change");
    let may = |name: &str, usual: bool| if wanted.is_empty() { usual } else { wanted.iter().any(|held| held == name) };
    let usual = Free::default();
    let free = Free {
        numbers: may("numbers", usual.numbers),
        designs: may("designs", usual.designs),
        orders: may("orders", usual.orders),
        doctrine: may("doctrine", usual.doctrine),
        research: may("research", usual.research),
        admiral: may("admiral", usual.admiral),
        spirits: may("spirits", usual.spirits),
    };
    let mut limits: Limits = opened.lab.limits(&setup, side).map_err(unread)?;
    for (name, held) in request.pairs("most") {
        let refused = || Failure::usage("simulator.setup", format!("--most takes whole numbers for production, experience, year and admiral, not {name}={held}."));
        let most: i32 = held.parse().map_err(|_| refused())?;
        match name.as_str() {
            "production" => limits.production = i64::from(most) * naval_setup::SCALE,
            "experience" => limits.navy_experience = i64::from(most) * naval_setup::SCALE,
            "year" => limits.year = most,
            "admiral" => limits.admiral_level = most,
            _ => return Err(refused()),
        }
    }
    let mut enemies = Vec::new();
    for wanted in request.list("against") {
        let held = opened.catalogue.enemies.iter().find(|(name, _)| name.eq_ignore_ascii_case(&wanted));
        enemies.push(held.cloned().ok_or_else(|| Failure::usage("simulator.setup", format!("{wanted} is not a ready-made enemy.")))?);
    }
    let request = naval_setup::search::Request {
        admirals: setup.sides[usize::from(side)].admirals.clone(),
        side,
        goal: goal(request.str("goal")),
        free,
        limits,
        enemies,
        fleets: request.int("fleets").and_then(|fleets| u32::try_from(fleets).ok()).unwrap_or(500),
        setup,
    };
    let mut last: Option<Progress> = None;
    let stop = AtomicBool::new(false);
    opened.lab.search(&opened.catalogue, &request, &stop, |progress| last = Some(progress)).map_err(unread)?;
    let Some(progress) = last else { return Err(Failure::internal("the search gave no answer")) };
    let Some(yours) = &progress.yours else { return Err(Failure::usage("simulator.noShips", progress.problems.join(" "))) };
    let mut best = Vec::new();
    for found in &progress.best {
        let mut next = request.setup.clone();
        next.sides[usize::from(side)] = found.side.clone();
        best.push(json!({ "score": value(&found.score)?, "against": value(&found.against)?, "changes": value(&found.changes)?, "experience": found.experience, "code": code(&Shared::Battle(Box::new(next)))? }));
    }
    Ok(json!({ "tried": progress.tried, "battles": progress.battles, "yours": value(yours)?, "best": best }))
}
