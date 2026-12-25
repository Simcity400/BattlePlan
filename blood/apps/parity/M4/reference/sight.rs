use crate::{Files, Out, maybe};
use replay_data::rows::{TableId, tables};
use replay_frame::frame::DecodedFrame;
use std::{collections::BTreeMap, io};
use viewer_foundation::{
    country_index::CountryIndex,
    perspective::{Choice, Country, Resolution, SharingUnknown, Sight, Vision},
    tables::{Limitations, Perspective, note_truncated_perspective},
    visibility::FogContent,
};

const NO_CONTENT: &str = "fog content (topology or NIntel defines) failed to load";

pub struct Content {
    pub fog: FogContent,
    last: u32,
}

impl Content {
    pub fn read(files: &Files) -> io::Result<Self> {
        Ok(Self { fog: FogContent::load(&files.layers, &files.land, &files.defines)?, last: files.land.definitions.keys().copied().max().unwrap() })
    }
}

fn how(resolution: &Resolution) -> String {
    match resolution {
        Resolution::Recorded => "recorded".into(),
        Resolution::Requested => "requested".into(),
        Resolution::NoPlayer => "no player".into(),
        Resolution::Absent(tag) => format!("absent {tag}"),
    }
}

fn unknown(value: Result<bool, SharingUnknown>) -> String {
    match value {
        Ok(value) => value.to_string(),
        Err(why) => format!("!{} {}", why.describe(), why.clause()),
    }
}

fn number(sight: Sight) -> u8 {
    match sight {
        Sight::Full => 2,
        Sight::Partial => 1,
        Sight::None => 0,
    }
}

pub fn told(out: &mut Out, at: &str, frame: &DecodedFrame, content: &Content) -> io::Result<()> {
    let index = CountryIndex::read(frame);
    let empty = BTreeMap::new();
    let slots: Vec<u32> = index.as_ref().map_or(&empty, |index| index.tags()).keys().copied().collect();
    let turns = frame.hour.unsigned_abs() as usize;
    let mut rounds = vec![(Country::Recorded, true, true)];
    if !slots.is_empty() {
        rounds.push((Country::Slot { slot: slots[turns % slots.len()], tag: String::new() }, true, true));
        rounds.push((Country::Slot { slot: slots[turns / 7 % 8 % slots.len()], tag: String::new() }, true, true));
        rounds.push((Country::Tag("ger".into()), true, true));
        rounds.push((Country::Recorded, false, true));
        rounds.push((Country::Recorded, true, false));
    }
    for (round, (country, fog, known)) in rounds.into_iter().enumerate() {
        let name = format!("{at} sight {round}");
        let read = index.as_ref().map_err(|why| io::Error::other(why.to_string())).and_then(|index| Ok((index, Vision::read(frame, index.links(), index.tags(), &Choice { country, fog }, if known { Ok(&content.fog) } else { Err(NO_CONTENT) })?)));
        match read {
            Ok((index, seen)) => vision(out, &name, frame, index, &seen, &slots, content.last, turns),
            Err(why) => out.lines(&format!("{name} refused"), &[format!("!{why}")]),
        }
    }
    Ok(())
}

#[expect(clippy::too_many_arguments, reason = "one question of the oracle")]
fn vision(out: &mut Out, name: &str, frame: &DecodedFrame, index: &CountryIndex, seen: &Vision, slots: &[u32], last: u32, turns: usize) {
    out.lines(&format!("{name} who"), &[format!("{} {} {} {} {} {} {}", seen.ours(), how(seen.resolution()), seen.fog(), maybe(seen.undecided()), maybe(seen.visibility_gap()), seen.truncated().join(","), seen.revealed_provinces())]);
    let provinces: Vec<String> = (0..=last)
        .map(|province| {
            let holder = seen.province_controller(province);
            format!("{} {} {} {}", maybe(seen.province_byte(province)), maybe(holder), maybe(seen.sees_air_base(province, holder.unwrap_or(0))), maybe(seen.sees_province_object(province, false)))
        })
        .collect();
    out.lines(&format!("{name} provinces"), &provinces);
    let mut lines = Vec::new();
    for &slot in slots.iter().chain([&99_999]) {
        let range = seen.air_count_range(slot, 37, 77, frame.hour).map_or("-".into(), |(range, known)| format!("{} {} {known}", range[0], range[1]));
        lines.push(format!("{slot} {} {} {} {range} {} {} {}", maybe(seen.air_port_level(slot)), maybe(seen.sees_air_port_detail(slot)), maybe(seen.naval_port_detail(slot)), unknown(seen.shares_vision_proven(slot)), unknown(seen.shares_vision_or_fog(slot)), unknown(seen.at_war_proven(slot))));
        lines.push(format!("{} {}", unknown(seen.sees_combat([Some(slot), Some(slots[turns / 3 % slots.len()])].into_iter(), None)), unknown(seen.turns_naval_progress([Some(slot), Some(slots[0]), None].into_iter()))));
    }
    out.lines(&format!("{name} countries"), &lines);
    let slot = |raw: u32| index.slot(raw).unwrap_or(0);
    let divisions: Vec<String> = frame
        .complete::<tables::Divisions>()
        .map(|rows| rows.iter().map(|row| format!("{} {} {} {}", row.id, number(seen.sees_land(row.id, slot(row.roster_owner), row.province)), number(seen.sees_land(row.id, slot(row.logical_owner), row.province)), maybe(seen.land_byte_known(row.id, slot(row.logical_owner), row.province)))).collect())
        .unwrap_or_default();
    out.lines(&format!("{name} divisions"), &divisions);
    let forces: Vec<String> = frame
        .complete::<tables::TaskForces>()
        .map(|rows| rows.iter().map(|row| format!("{} {} {} {}", row.id, number(seen.sees_navy(row.id, slot(row.logical_owner))), seen.navy_byte(row.id, slot(row.logical_owner)), maybe(seen.navy_byte_known(row.id, slot(row.logical_owner))))).collect())
        .unwrap_or_default();
    out.lines(&format!("{name} forces"), &forces);
    out.lines(&format!("{name} notes"), &notes(frame, index, seen));
}

fn notes(frame: &DecodedFrame, index: &CountryIndex, seen: &Vision) -> Vec<String> {
    let mut lines = Limitations::default();
    let tag = index.tags().get(&seen.ours()).cloned().unwrap_or_else(|| format!("country slot {}", seen.ours()));
    lines.note_perspective(&Perspective { tag, resolution: seen.resolution().clone(), fog: seen.fog() });
    let mut told = lines.into_lines();
    if seen.fog() {
        let mut sight = Limitations::default();
        sight.note_fog_on_sight(frame);
        if let Some(table) = seen.undecided() {
            sight.note_undecided_sight(table);
        }
        if let Some(input) = seen.visibility_gap() {
            sight.note_visibility_gap(input);
        }
        for table in seen.truncated() {
            note_truncated_perspective(&mut sight, table);
        }
        told.extend(sight.into_lines());
    }
    told.push((seen.fog() && seen.visibility_gap().is_none()).to_string());
    told
}

pub const TABLES: &[TableId] = &[
    TableId::CountryLinks, TableId::Countries, TableId::CountryAppearance, TableId::LocalPlayer, TableId::FactionMembers, TableId::WarRelations, TableId::RelationLinks, TableId::Subjects, TableId::UnitIntel,
    TableId::CountryVisibility, TableId::CountryIntel, TableId::CountryCounterInputs, TableId::ReservedCountryNaming, TableId::Provinces, TableId::Divisions, TableId::DivisionMovement, TableId::RadarCoverage,
    TableId::SimulationFeatures, TableId::StateVisibility, TableId::States, TableId::Fleets, TableId::TaskForces, TableId::StationedUnits, TableId::LandTheatres, TableId::TheatreAreas, TableId::VolunteerHosts,
];
