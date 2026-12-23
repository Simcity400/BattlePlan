use replay_data::rows::{Recorded, tables};
use replay_frame::frame::DecodedFrame;
use std::io;
use viewer_runtime::unit_handle::Unit;

const TANK: u64 = 0x4;
const VEHICLE: u64 = 0x18;
pub const RECENT: f64 = 0.4;

pub const FLEET: &str = "select_fleet";

pub(crate) const COMBAT_VOICE_WITHHELD: &str = "selection voice-over: the in-combat voice choice is withheld, as the side value the game compares is not resolved";

pub fn division_effects(mask: u64, separate_counter: bool) -> impl Iterator<Item = &'static str> {
    let unit = if mask & TANK != 0 {
        "select_tank"
    } else if mask & VEHICLE != 0 {
        "select_vehicle"
    } else {
        "select_army"
    };
    separate_counter.then_some("select_general").into_iter().chain([unit])
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Queued {
    pub effects: Vec<&'static str>,
    pub voice: Option<Result<String, &'static str>>,
    pub refused: Vec<String>,
}

pub fn queued(
    frame: &DecodedFrame,
    added: &[Unit],
    ours: u32,
    mask: &dyn Fn(&str) -> Option<u64>,
) -> io::Result<Queued> {
    let mut queued = Queued::default();
    if added.iter().any(|unit| matches!(unit, Unit::RailwayGun(_))) {
        queued.effects.push("select_railway_gun");
    }
    if added.iter().any(|unit| matches!(unit, Unit::TaskForce(_))) {
        queued.effects.push(FLEET);
    }
    let divisions: Vec<u64> = added
        .iter()
        .filter_map(|unit| match unit {
            Unit::Division(handle) => Some(*handle),
            _ => None,
        })
        .collect();
    let Some(&first) = divisions.first() else {
        return Ok(queued);
    };
    let rows = frame.complete::<tables::Divisions>()?;
    let icons = frame.complete::<tables::DivisionTemplateIcons>()?;
    let inputs = frame.complete::<tables::ArmyIconInputs>()?;
    for handle in divisions {
        let Some(division) = rows.iter().find(|row| row.id == handle) else {
            queued.refused.push(format!("selection sound: division {handle} has no Divisions row"));
            continue;
        };
        let Some(name) = icons
            .iter()
            .find(|row| row.template == division.template)
            .map(|row| String::from_utf8_lossy(&row.priority_unit_name).into_owned())
        else {
            queued.refused.push(format!("selection sound: division {handle}'s template has no DivisionTemplateIcons row"));
            continue;
        };
        let Some(mask) = mask(&name) else {
            queued.refused.push(format!("selection sound: sub-unit {name} has no type mask"));
            continue;
        };
        let Some(separate) = inputs.iter().find(|row| row.division == handle).map(|row| row.separate_counter != 0) else {
            queued.refused.push(format!("selection sound: division {handle} has no ArmyIconInputs row"));
            continue;
        };
        for effect in division_effects(mask, separate) {
            if !queued.effects.contains(&effect) {
                queued.effects.push(effect);
            }
        }
    }
    queued.voice = Some(voice(frame, first, ours));
    Ok(queued)
}

fn voice(frame: &DecodedFrame, division: u64, ours: u32) -> Result<String, &'static str> {
    let combats = frame.complete::<tables::LandCombats>().map_err(|_| "selection voice-over: LandCombats is not recorded at this hour")?;
    if combats.iter().any(|combat| combat.attackers.contains(&division) || combat.defenders.contains(&division)) {
        return Err(COMBAT_VOICE_WITHHELD);
    }
    let countries = frame.complete::<tables::Countries>().map_err(|_| "selection voice-over: Countries is not recorded at this hour")?;
    let country = countries.iter().find(|row| row.canonical_slot == ours).ok_or("selection voice-over: the viewing country has no Countries row")?;
    let boundary = frame
        .complete::<tables::ReservedCountryNaming>()
        .ok()
        .and_then(|rows| match rows.first()?.dynamic_tag_boundary {
            Recorded::Value(Some(boundary)) => Some(boundary),
            _ => None,
        })
        .ok_or("selection voice-over: the country database's dynamic-tag boundary is not recorded")?;
    let tag = if i64::from(ours) >= i64::from(boundary) {
        let appearance = frame
            .complete::<tables::CountryAppearance>()
            .map_err(|_| "selection voice-over: CountryAppearance is not recorded at this hour")?
            .iter()
            .find(|row| row.country == country.id)
            .ok_or("selection voice-over: the viewing country has no CountryAppearance row")?;
        match (&appearance.original_tag_reference, &appearance.original_tag) {
            (Recorded::Value(Some(reference)), Recorded::Value(Some(original))) if *reference > 0 => original.as_slice(),
            (Recorded::Value(Some(_)), _) => country.tag.as_slice(),
            _ => return Err("selection voice-over: the dynamic country's original tag is not recorded"),
        }
    } else {
        country.tag.as_slice()
    };
    let tag = std::str::from_utf8(tag).map_err(|_| "selection voice-over: the speaking country's tag is not UTF-8")?;
    Ok(format!("{tag}_infantry_idle"))
}

#[derive(Default)]
pub struct Recent(Vec<(String, f64)>);

impl Recent {
    pub fn admit<'a>(&mut self, now: f64, queued: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
        self.0.retain(|(_, started)| now - started < RECENT);
        let mut played: Vec<&'a str> = Vec::new();
        for effect in queued {
            if played.contains(&effect) || self.0.iter().any(|(recent, _)| recent == effect) {
                continue;
            }
            self.0.push((effect.to_owned(), now));
            played.push(effect);
        }
        played
    }
}

#[derive(Default)]
pub struct VoiceGate(Option<f64>);

impl VoiceGate {
    pub fn admit(&mut self, now: f64, cool_down: f64) -> bool {
        if self.0.is_some_and(|last| now - last < cool_down) {
            return false;
        }
        self.0 = Some(now);
        true
    }
}
