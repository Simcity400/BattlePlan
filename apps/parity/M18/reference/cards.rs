//! Every card of an hour for the comparison with the Blood version: `--cards ASKS OUT` in place of the picture.
//!
//! ASKS has a line for each card, its parts between tabs: the name, the family, what it asks. A line `at X,Z,HEIGHT` asks for the cards of all
//! counters that the app itself shows from there; their asks go into the answer too, so that the other side can ask the same.
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use viewer_counter_products::map::counter_tooltips::{Batch, Style};
use viewer_counter_products::map::province_tooltips::{self, ModeHover, naval_accidents, naval_base, naval_mines};
use viewer_counter_products::map::{faction_theatre_tooltips, occupation_modifier_tooltips};
use viewer_foundation::perspective::Vision;
use viewer_foundation::tooltip_text::Tooltip;
use viewer_native_gui::counter_hovers::gui_authored::Authored;
use viewer_native_gui::counter_hovers::land::{CounterControl, CounterHover, Timing};
use viewer_native_gui::counter_hovers::{task_force, task_force_port};
use viewer_runtime::unit_handle::Unit;

use crate::document::Document;
use crate::Options;

type Told<T> = Result<T, String>;

const LAND: [&str; 9] = ["normal", "invalid", "attrition", "supply", "defending", "dig_in", "action", "no_orders", "leader"];

fn land_name(control: CounterControl) -> String {
    match control {
        CounterControl::Ability { country, ordinal } => format!("ability:{country}:{ordinal}"),
        CounterControl::Normal => LAND[0].into(),
        CounterControl::InvalidOrders => LAND[1].into(),
        CounterControl::Attrition => LAND[2].into(),
        CounterControl::Supply => LAND[3].into(),
        CounterControl::DefendingArea => LAND[4].into(),
        CounterControl::DigIn => LAND[5].into(),
        CounterControl::Action => LAND[6].into(),
        CounterControl::NoOrders => LAND[7].into(),
        CounterControl::LeaderEnroute => LAND[8].into(),
    }
}

fn land_control(word: &str) -> Told<CounterControl> {
    if let Some(rest) = word.strip_prefix("ability:") {
        let (country, ordinal) = rest.split_once(':').ok_or("an ability without its number")?;
        return Ok(CounterControl::Ability { country: number(country)?, ordinal: number(ordinal)? });
    }
    Ok(match LAND.iter().position(|name| *name == word).ok_or_else(|| format!("no control {word}"))? {
        0 => CounterControl::Normal,
        1 => CounterControl::InvalidOrders,
        2 => CounterControl::Attrition,
        3 => CounterControl::Supply,
        4 => CounterControl::DefendingArea,
        5 => CounterControl::DigIn,
        6 => CounterControl::Action,
        7 => CounterControl::NoOrders,
        _ => CounterControl::LeaderEnroute,
    })
}

fn number<T: std::str::FromStr>(word: &str) -> Told<T> {
    word.parse().map_err(|_| format!("`{word}` is no number"))
}
fn truth(word: &str) -> bool {
    word == "1"
}
fn maybe(word: &str) -> Option<bool> {
    (word != "-").then(|| truth(word))
}
fn bit(value: bool) -> &'static str {
    if value { "1" } else { "0" }
}
fn bit_or_none(value: Option<bool>) -> &'static str {
    value.map_or("-", bit)
}
fn ids(word: &str) -> Told<Arc<[u64]>> {
    word.split(',').filter(|part| !part.is_empty()).map(number).collect::<Told<Vec<u64>>>().map(Into::into)
}
fn joined(members: &[u64]) -> String {
    members.iter().map(u64::to_string).collect::<Vec<_>>().join(",")
}
fn units(word: &str) -> Told<Vec<Unit>> {
    word.split(',')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let id = number(&part[1..])?;
            Ok(match &part[..1] {
                "d" => Unit::Division(id),
                "g" => Unit::RailwayGun(id),
                _ => Unit::TaskForce(id),
            })
        })
        .collect()
}
fn routes(word: &str) -> Told<Vec<viewer_gpu::ribbon_content::TradeRouteLine>> {
    word.split(',')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let numbers = part.split(':').map(number::<u32>).collect::<Told<Vec<_>>>()?;
            let &[layer, country, class, other, client] = numbers.as_slice() else { return Err(format!("`{part}` is no trade route")) };
            Ok(viewer_gpu::ribbon_content::TradeRouteLine { layer: layer as u8, route: (country, class as u8, other), client })
        })
        .collect()
}
fn failed(why: impl Into<String>) -> io::Error {
    io::Error::other(why.into())
}

struct Room<'a> {
    document: &'a Document,
    vision: Arc<Vision>,
    style: Style,
    rosters: Arc<province_tooltips::air_region::Sampler>,
    provinces: province_tooltips::Cache,
    tables: &'a viewer_playback::document::OverlayTables,
}

impl Room<'_> {
    fn batch<'f>(&'f self, frame: &'f replay_frame::frame::DecodedFrame) -> Batch<'f> {
        Batch::new(&self.document.counter_content, self.document.icons.raids.movement_reads(), frame, &self.vision, self.style)
    }

    fn mode(&self, word: &str, province: u32, wings: &str) -> Told<ModeHover> {
        let doc = self.document;
        let frame = doc.frame().map_err(|error| error.to_string())?;
        let sources = || {
            doc.content.counters.region(province).map_or_else(
                || Arc::new(Err("naval dominance sources not prepared".to_owned())),
                |region| Arc::new(doc.content.naval_dominance_sources(frame, self.vision.ours(), region)),
            )
        };
        if let Some(name) = word.strip_prefix("scripted:") {
            return Ok(ModeHover::Scripted(name.to_owned()));
        }
        if let Some(why) = word.strip_prefix("unbuilt:") {
            return Ok(ModeHover::Unbuilt(why.to_owned()));
        }
        Ok(match word {
            "location" => ModeHover::Location { category: false },
            "states" => ModeHover::Location { category: true },
            "air" => ModeHover::StrategicAir(Arc::new(ids(wings)?.to_vec())),
            "navy" => ModeHover::StrategicNavy(sources()),
            "sea" => ModeHover::SeaRegion(sources()),
            "region" => ModeHover::Region,
            "nothing" => ModeHover::Nothing,
            "manpower" => ModeHover::Manpower,
            "infrastructure" => ModeHover::Infrastructure(doc.map_modes.infrastructure.hover_level(frame, province)),
            "diplomacy" => {
                let [very_good, very_bad] = doc.map_modes.defines.opinion_thresholds();
                ModeHover::Diplomacy { very_good, very_bad }
            }
            "ideology" => ModeHover::Ideology,
            "operatives" => ModeHover::Operatives,
            "occupation" => ModeHover::Occupation,
            "marker" => ModeHover::OccupationMarker,
            "resources" => ModeHover::Resources,
            _ => return Err(format!("no mode {word}")),
        })
    }

    fn answer(&mut self, parts: &[&str]) -> Told<Tooltip> {
        let document = self.document;
        let current = document.playback.current();
        let viewer_playback::map_source::Current::Frame(frame) = current else { return Err("the hour has no frame".into()) };
        let content = &document.counter_content;
        let part = |at: usize| parts.get(at).copied().ok_or_else(|| format!("part {at} of the ask is missing"));
        Ok(match part(0)? {
            "land" => {
                let members = ids(part(6)?)?;
                let timing = members.iter().map(|&id| self.tables.counters().hover_timing(id)).collect();
                self.batch(frame).build(&CounterHover {
                    control: land_control(part(1)?)?,
                    authored: Authored::from_words(part(7)?)?,
                    rect: [0.0; 4],
                    remaining: None,
                    ours: truth(part(3)?),
                    coarse: truth(part(4)?),
                    hidden: truth(part(5)?),
                    railway_gun: truth(part(2)?),
                    members,
                    timing,
                })
            }
            "force" => self.batch(frame).build_task_force(&task_force::Hover {
                control: match part(1)? {
                    "normal" => task_force::Control::Normal,
                    "invalid" => task_force::Control::InvalidOrders,
                    "no_orders" => task_force::Control::NoOrders,
                    "supply" => task_force::Control::Supply,
                    "carrier" => task_force::Control::Carrier,
                    "pride" => task_force::Control::Pride,
                    other => return Err(format!("a task force at sea has no control {other}")),
                },
                unit_hit: 0,
                rect: [0.0; 4],
                hit: None,
                authored: Authored::from_words(part(6)?)?,
                supported: true,
                ours: truth(part(2)?),
                coarse: truth(part(3)?),
                hidden: truth(part(4)?),
                members: ids(part(5)?)?,
            }),
            "port" => self.batch(frame).build_task_force_port(&task_force_port::Hover {
                control: match part(1)? {
                    "normal" => task_force_port::Control::Normal,
                    "invalid" => task_force_port::Control::InvalidOrders,
                    "no_orders" => task_force_port::Control::NoOrders,
                    "carrier" => task_force_port::Control::Carrier,
                    "pride" => task_force_port::Control::Pride,
                    "spotting" => task_force_port::Control::Spotting,
                    "unbound" => task_force_port::Control::Unbound,
                    other => return Err(format!("a task force in a port has no control {other}")),
                },
                unit_hit: 0,
                rect: [0.0; 4],
                supported: true,
                hit: None,
                members: ids(part(2)?)?,
                metadata: task_force_port::Metadata {
                    country: number(part(3)?)?,
                    visibility: number(part(4)?)?,
                    enemy: match part(5)? {
                        "-" => Err("nobody can say".into()),
                        word => Ok(truth(word)),
                    },
                    hold_fire: maybe(part(6)?),
                    idle: maybe(part(7)?),
                    no_regions: maybe(part(8)?),
                    pride: maybe(part(9)?),
                },
                authored: Authored::from_words(part(10)?)?,
            }),
            "base" => self.batch(frame).build_air_base(number(part(1)?)?, number(part(2)?)?, &ids(part(3)?)?),
            "harbour" => naval_base::build(content, frame, &self.vision, number(part(1)?)?, truth(part(2)?)),
            "theatre" => faction_theatre_tooltips::build(content, frame, number(part(1)?)?, number(part(2)?)?),
            "location" => self.batch(frame).build_location(number(part(1)?)?),
            "mines" => naval_mines::build(content, frame, &self.vision, number(part(1)?)?, false),
            "accidents" => naval_accidents::build(content, frame, &self.vision, number(part(1)?)?),
            "occupation" => {
                let (state, token) = (number(part(1)?)?, part(2)?);
                let found = document.icons.occupation.as_ref().map_err(Clone::clone).and_then(|content| content.definitions.find(token)?.ok_or_else(|| format!("active definition {token} is absent")));
                match found {
                    Ok(definition) => occupation_modifier_tooltips::build(content, frame, state, &definition.clone(), self.vision.ours()),
                    Err(why) => {
                        let mut text = Tooltip::default();
                        text.refused.insert(format!("occupation badge {token}: {why}"), 1);
                        text
                    }
                }
            }
            "province" => {
                let province = number(part(1)?)?;
                let mode = self.mode(part(2)?, province, part(4)?)?;
                let selected = Arc::new(units(part(3)?)?);
                let routes = routes(parts.get(5).copied().unwrap_or_default())?;
                content.province_hover.get().prepare_temperature(frame);
                loop {
                    let text = self.provinces.request(content, document.icons.raids.movement_reads(), frame, province, &self.vision, self.style.nato, &selected, &self.rosters, &mode, &routes, || {});
                    if !self.provinces.pending() {
                        break (*text).clone();
                    }
                    self.provinces.wait();
                }
            }
            other => return Err(format!("no family {other}")),
        })
    }
}

fn put(out: &mut String, name: &str, ask: &str, text: &Tooltip) {
    use std::fmt::Write as _;
    let _ = write!(out, "\n== {name}\nask: {ask}\ntitle: {}\n{}\n", text.title, text.body);
    for (reason, count) in &text.refused {
        let _ = writeln!(out, "refused {count}: {reason}");
    }
}

/// `places guns|battles|forces|theatres COUNT HEIGHT` as lines `at X,Z,HEIGHT`: over the units of that kind, spread over all of them.
fn places(document: &Document, line: &str) -> io::Result<Vec<String>> {
    use replay_data::rows::tables;
    let words: Vec<&str> = line.split(' ').collect();
    let &[_, kind, count, height] = words.as_slice() else { return Err(failed(format!("`{line}` names no places"))) };
    let count: usize = number(count).map_err(failed)?;
    let frame = document.frame()?;
    let mut provinces: Vec<u32> = match kind {
        "guns" => frame.complete::<tables::RailwayGunCounterInputs>()?.iter().map(|row| row.province).collect(),
        "battles" => frame.complete::<tables::LandCombats>()?.iter().map(|row| row.province).collect(),
        "forces" => frame.complete::<tables::TaskForces>()?.iter().map(|row| row.province).collect(),
        "theatres" => frame.complete::<tables::FactionTheatres>()?.iter().filter_map(|row| row.regions.first().and_then(|region| document.content.counter_content.region_of.iter().find(|(_, held)| *held == region)).map(|(&province, _)| province)).collect(),
        other => return Err(failed(format!("no places {other}"))),
    };
    provinces.sort_unstable();
    provinces.dedup();
    let step = provinces.len().div_ceil(count.max(1)).max(1);
    Ok(provinces.iter().step_by(step).filter_map(|&province| document.content.counters.anchor(province, viewer_runtime::unit_rules::STANDSTILL)).map(|[x, _, z]| format!("at {x},{z},{height}")).collect())
}

/// The asks of all counters that the app shows from a place.
fn shown(report: &viewer_counter_kit::CounterReport) -> Vec<(CounterHover, String)> {
    report
        .land_hovers
        .iter()
        .map(|hover| {
            let authored = hover.authored.as_ref().map_or_else(|| "-".to_owned(), Authored::words);
            let ask = format!("land\t{}\t{}\t{}\t{}\t{}\t{}\t{authored}", land_name(hover.control), bit(hover.railway_gun), bit(hover.ours), bit(hover.coarse), bit(hover.hidden), joined(&hover.members));
            (hover.clone(), ask)
        })
        .collect()
}

pub(crate) fn write(options: &Options, document: &Document, paths: &[PathBuf; 2]) -> io::Result<()> {
    let asks = std::fs::read_to_string(&paths[0])?;
    let overlay = |place: &str| -> io::Result<_> {
        let at = place.split(',').map(number::<f32>).collect::<Told<Vec<_>>>().map_err(failed)?;
        let &[x, z, height] = at.as_slice() else { return Err(failed(format!("`{place}` is no x,z,height"))) };
        let camera = viewer_gpu::camera::Placement { center: [x, z], height, pose: viewer_gpu::camera::Pose::Map };
        document.hour()?.dump_overlay(
            camera.on(viewer_gpu::camera::MapSize::of(&document.map), document.map_defines),
            options.size,
            1.0,
            &options.perspective,
            Default::default(),
            options.counter_settings(&document.game_options),
            &options.map_mode,
        )
    };
    let mut whole = overlay("2816,1024,1500")?;
    whole.present(0.0)?;
    whole.tables().counters().fill_routes(&document.content.counters, document.content.movement.as_deref());
    let vision = Arc::clone(&whole.counters.perspective);
    let style = Style { nato: false, diagnostics: true };
    let mut room = Room { document, vision, style, rosters: document.playback.roster_sampler(), provinces: Default::default(), tables: whole.tables() };
    let frame = document.frame()?;
    let mut out = String::new();
    let mut lines = Vec::new();
    for line in asks.lines().filter(|line| !line.is_empty()) {
        if line.starts_with("places ") {
            lines.extend(places(document, line)?.into_iter().map(|place| (place, line)));
        } else {
            lines.push((line.to_owned(), ""));
        }
    }
    for (look, (line, survey)) in lines.iter().enumerate() {
        if let Some(count) = line.strip_prefix("routes ") {
            room.style = Style { nato: false, diagnostics: true };
            let count: usize = number(count).map_err(failed)?;
            let drawn = document.hour()?.trade_route_lines(room.vision.ours());
            let lines = &drawn.field.trade_route_lines;
            let step = lines.len().div_ceil(count.max(1)).max(1);
            for (turn, at) in (0..lines.len()).step_by(step).enumerate() {
                let words = (0..1 + turn % 3).map(|more| &lines[(at + more * more) % lines.len()]).map(|line| format!("{}:{}:{}:{}:{}", line.layer, line.route.0, line.route.1, line.route.2, line.client)).collect::<Vec<_>>().join(",");
                let province = document.content.map.definitions.keys().copied().nth(1 + turn * 97).unwrap_or(1);
                let ask = format!("province\t{province}\t{}\t\t\t{words}", ["location", "region", "resources"][turn % 3]);
                let text = room.answer(&ask.split('\t').collect::<Vec<_>>()).map_err(failed)?;
                put(&mut out, &format!("route {count} look {look} {turn}"), &ask, &text);
            }
            continue;
        }
        if let Some(place) = line.strip_prefix("at ") {
            room.style = Style { nato: false, diagnostics: true };
            let mut from = overlay(place)?;
            from.present(0.0)?;
            // A route and a counter can bring us to the same place more than once.
            // Keep each visit even when its coordinates and all its cards are identical.
            let place = format!("{place} look {look} {survey}").trim_end().to_owned();
            for (at, (hover, ask)) in shown(&from.counters).into_iter().enumerate() {
                put(&mut out, &format!("seen from {place} land {at}"), &ask, &room.batch(frame).build(&hover));
            }
            let report = &from.counters;
            for (at, hover) in report.task_force_hovers.iter().filter(|hover| hover.supported).enumerate() {
                let control = match hover.control {
                    task_force::Control::Normal => "normal",
                    task_force::Control::InvalidOrders => "invalid",
                    task_force::Control::NoOrders => "no_orders",
                    task_force::Control::Supply => "supply",
                    task_force::Control::Carrier => "carrier",
                    task_force::Control::Pride => "pride",
                };
                let authored = hover.authored.as_ref().map_or_else(|| "-".to_owned(), Authored::words);
                let ask = format!("force\t{control}\t{}\t{}\t{}\t{}\t{authored}", bit(hover.ours), bit(hover.coarse), bit(hover.hidden), joined(&hover.members));
                put(&mut out, &format!("seen from {place} force {at}"), &ask, &room.batch(frame).build_task_force(hover));
            }
            for (at, hover) in report.task_force_port_hovers.iter().filter(|hover| hover.supported && hover.has_tooltip()).enumerate() {
                let control = match hover.control {
                    task_force_port::Control::Normal => "normal",
                    task_force_port::Control::InvalidOrders => "invalid",
                    task_force_port::Control::NoOrders => "no_orders",
                    task_force_port::Control::Carrier => "carrier",
                    task_force_port::Control::Pride => "pride",
                    task_force_port::Control::Spotting => "spotting",
                    task_force_port::Control::Unbound => "unbound",
                };
                let authored = hover.authored.as_ref().map_or_else(|| "-".to_owned(), Authored::words);
                let meta = &hover.metadata;
                let enemy = meta.enemy.as_ref().map_or("-", |&enemy| bit(enemy));
                let ask = format!("port\t{control}\t{}\t{}\t{}\t{enemy}\t{}\t{}\t{}\t{}\t{authored}", joined(&hover.members), meta.country, meta.visibility, bit_or_none(meta.hold_fire), bit_or_none(meta.idle), bit_or_none(meta.no_regions), bit_or_none(meta.pride));
                put(&mut out, &format!("seen from {place} port {at}"), &ask, &room.batch(frame).build_task_force_port(hover));
            }
            for (at, &(province, kind)) in report.air_base_hits.values().enumerate() {
                put(&mut out, &format!("seen from {place} base {at}"), &format!("base\t{province}\t{kind}\t"), &room.batch(frame).build_air_base(province, kind, &[]));
            }
            for (at, hit) in report.faction_pin_hovers.iter().enumerate() {
                let (faction, ordinal) = hit.theatre;
                put(&mut out, &format!("seen from {place} theatre {at}"), &format!("theatre\t{faction}\t{ordinal}"), &faction_theatre_tooltips::build(&document.counter_content, frame, faction, ordinal));
            }
            continue;
        }
        let (name, ask) = line.split_once('\t').ok_or_else(|| failed(format!("`{line}` has no ask")))?;
        room.style = Style { nato: name.starts_with("nato "), diagnostics: !name.starts_with("plain ") };
        let text = room.answer(&ask.split('\t').collect::<Vec<_>>()).map_err(|why| failed(format!("{name}: {why}")))?;
        put(&mut out, name, ask, &text);
    }
    std::fs::write(&paths[1], out)
}
