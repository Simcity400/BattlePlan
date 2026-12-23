
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

use replay_data::{
    rows::CharacterPortraitRow, rows::LeaderPortraitRow, rows::ShipModelRow, rows::portrait_entry,
    rows::tables,
};
use replay_frame::frame::DecodedFrame;

use viewer_foundation::tables::rows;

#[derive(Clone, Debug, Default)]
pub struct RecordedOrder {
    mixed: BTreeMap<u64, (u32, u32)>,
    naval: BTreeMap<u64, (u32, u32)>,
    naval_rosters: BTreeMap<u32, Vec<u64>>,
}

impl RecordedOrder {
    pub fn read(frame: &DecodedFrame) -> io::Result<Option<Self>> {
        let order = rows::<tables::ProvinceUnitOrder>(frame)?;
        if !order.is_complete() {
            return Ok(None);
        }
        Ok(Some(Self::from_rows(order.rows())))
    }

    pub fn from_rows(provinces: &[replay_data::rows::ProvinceUnitOrderRow]) -> Self {
        let mut out = Self::default();
        for row in provinces {
            for (ordinal, unit) in row.mixed.iter().enumerate() {
                out.mixed
                    .entry(*unit)
                    .or_insert((row.province, ordinal as u32));
            }
            for (ordinal, unit) in row.naval.iter().enumerate() {
                out.naval
                    .entry(*unit)
                    .or_insert((row.province, ordinal as u32));
            }
            if !row.naval.is_empty() {
                out.naval_rosters.insert(row.province, row.naval.clone());
            }
        }
        out
    }

    pub fn mixed(&self, unit: u64, province: u32) -> Option<u32> {
        self.mixed
            .get(&unit)
            .filter(|(at, _)| *at == province)
            .map(|(_, ordinal)| *ordinal)
    }

    pub fn naval(&self, unit: u64, province: u32) -> Option<u32> {
        self.naval
            .get(&unit)
            .filter(|(at, _)| *at == province)
            .map(|(_, ordinal)| *ordinal)
    }

    pub fn naval_roster(&self, province: u32) -> &[u64] {
        self.naval_rosters.get(&province).map_or(&[], Vec::as_slice)
    }
}

pub const CAPITAL_FLAG: u64 = 1 << 6;
pub(crate) const CARRIER_FLAG: u64 = 1 << 22;
pub(crate) const MISSILE_CARRIER_FLAG: u64 = 1 << 37;
pub const FORMATION_CAPITAL_MASK: u64 = 0x40_0040;

pub fn is_carrier(row: &ShipModelRow) -> Option<bool> {
    let counter = row.counter.as_ref()?;
    let mask = CARRIER_FLAG | MISSILE_CARRIER_FLAG;
    Some(row.formation_flags & mask != 0 || counter.positive_equipment_flags & mask != 0)
}

pub fn first_carrier_has_air_base(roster: &[&ShipModelRow]) -> Option<bool> {
    for ship in roster {
        if is_carrier(ship)? {
            return Some(
                ship.counter
                    .as_ref()
                    .is_some_and(|c| c.carrier_air_base != 0),
            );
        }
    }
    Some(false)
}

pub fn is_capital(row: &ShipModelRow) -> Option<bool> {
    let carrier = is_carrier(row)?;
    Some(row.formation_flags & CAPITAL_FLAG != 0 || carrier)
}

#[derive(Clone, Copy, Debug)]
pub struct Hull<'a> {
    pub strength: i64,
    pub model: &'a ShipModelRow,
}

pub fn better_hull(
    a: &Hull<'_>,
    b: &Hull<'_>,
    equipment: Result<&content_reader_key_names::equipment::Database, &str>,
) -> Result<bool, String> {
    let air = |hull: &Hull<'_>| {
        hull.model
            .counter
            .as_ref()
            .map(|c| c.carrier_air_base)
            .ok_or_else(|| format!("ship {} counter operands are unrecorded", hull.model.ship))
    };
    let (air_a, air_b) = (air(a)?, air(b)?);
    if (air_a == 0) != (air_b == 0) {
        return Ok(air_a != 0);
    }
    if a.strength != b.strength {
        return Ok(a.strength > b.strength);
    }
    match (a.model.variant, b.model.variant) {
        (_, 0) => Ok(true),
        (0, _) => Ok(false),
        (x, y) if x == y => Ok(false),
        _ => preferred_variant(a.model, b.model, equipment),
    }
}

fn preferred_variant(
    a: &ShipModelRow,
    b: &ShipModelRow,
    equipment: Result<&content_reader_key_names::equipment::Database, &str>,
) -> Result<bool, String> {
    let (a, b) = (variant_packet(a)?, variant_packet(b)?);
    let definition = |index: Option<i32>| -> Result<(i32, Option<usize>), String> {
        let index = index.ok_or("current variant definition index is unreadable")?;
        if index == -1 {
            return Ok((0, None));
        }
        let ordinal = index
            .checked_sub(1)
            .and_then(|index| usize::try_from(index).ok())
            .ok_or_else(|| {
                format!("current variant definition index {index} is not a real definition")
            })?;
        let equipment = equipment.map_err(str::to_owned)?;
        if let Some(reason) = &equipment.lost {
            return Err(format!(
                "equipment definition content is incomplete: {reason}"
            ));
        }
        equipment
            .equipment
            .get(ordinal)
            .map(|definition| (definition.depth, Some(ordinal)))
            .ok_or_else(|| {
                format!(
                    "current variant definition index {index} is absent from recorded equipment"
                )
            })
    };
    let ((a_depth, a_index), (b_depth, _)) = (
        definition(a.definition_index)?,
        definition(b.definition_index)?,
    );
    if a_depth != b_depth {
        return Ok(a_depth > b_depth);
    }
    let score = |packet: &replay_data::rows::HullVariantInputs| -> Result<i32, String> {
        Ok(packet
            .module_count
            .ok_or("current variant module count is unreadable")?
            .wrapping_add(
                packet
                    .upgrade_level_sum
                    .ok_or("current variant upgrade level sum is unreadable")?,
            )
            .wrapping_add(
                packet
                    .module_priority_sum
                    .ok_or("current variant module priority sum is unreadable")?,
            ))
    };
    let (a_score, b_score) = (score(a)?, score(b)?);
    if a_score != b_score {
        let plane = match a_index {
            Some(index) => plane_definition(equipment.map_err(str::to_owned)?, index)?,
            None => false,
        };
        if plane {
            return Ok(a.version.ok_or("current variant version is unreadable")?
                > b.version.ok_or("current variant version is unreadable")?);
        }
        return Ok(a_score > b_score);
    }
    Ok(a.organisation_marker
        .ok_or("current variant organisation marker is unreadable")?
        > b.organisation_marker
            .ok_or("current variant organisation marker is unreadable")?)
}

fn variant_packet(model: &ShipModelRow) -> Result<&replay_data::rows::HullVariantInputs, String> {
    model
        .hull_variant
        .require("ShipModels.hull_variant")?
        .as_ref()
        .ok_or_else(|| {
            format!(
                "ship {} current variant operands are unreadable",
                model.ship
            )
        })
}

fn plane_definition(
    equipment: &content_reader_key_names::equipment::Database,
    index: usize,
) -> Result<bool, String> {
    let mut chain = Vec::new();
    let mut current = index;
    loop {
        if chain.contains(&current) {
            return Err("equipment plane classifier has an archetype cycle".into());
        }
        let definition = equipment
            .equipment
            .get(current)
            .ok_or("equipment plane classifier archetype is absent")?;
        chain.push(current);
        match definition.archetype {
            Some(next) if next != current => current = next,
            _ => break,
        }
    }
    Ok(chain.into_iter().rev().any(|index| {
        equipment.category(&equipment.equipment[index]) & engine_executable::native_values::equipment_type::PLANE_MASK
            != 0
    }))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HullIcon {
    Resolved(Option<Vec<u8>>),
    Ambiguous,
    Unrecorded,
}

pub fn hull_icon<'a>(
    ships: impl IntoIterator<Item = Hull<'a>>,
    equipment: Result<&content_reader_key_names::equipment::Database, &str>,
) -> HullIcon {
    let mut best: Vec<Hull<'a>> = Vec::new();
    for ship in ships {
        if ship.model.counter.is_none() {
            return HullIcon::Unrecorded;
        }
        if best.is_empty() {
            best.push(ship);
            continue;
        }
        let mut next: Vec<Hull<'a>> = Vec::new();
        let push = |hull: Hull<'a>, next: &mut Vec<Hull<'a>>| {
            if !next.iter().any(|h| h.model.ship == hull.model.ship) {
                next.push(hull);
            }
        };
        for current in &best {
            match better_hull(&ship, current, equipment) {
                Ok(true) => push(ship, &mut next),
                Ok(false) => push(*current, &mut next),
                Err(_) => {
                    push(*current, &mut next);
                    push(ship, &mut next);
                }
            }
        }
        best = next;
    }
    let names: BTreeSet<Option<Vec<u8>>> = best
        .iter()
        .map(|hull| {
            let valid = hull
                .model
                .counter
                .as_ref()
                .is_some_and(|c| c.definition_valid != 0);
            (valid && !hull.model.fallback_sprite.is_empty())
                .then(|| hull.model.fallback_sprite.clone())
        })
        .collect();
    match names.len() {
        0 => HullIcon::Resolved(None),
        1 => HullIcon::Resolved(names.into_iter().next().flatten()),
        _ => HullIcon::Ambiguous,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CarrierBase {
    pub access: bool,
    pub kind: i32,
    pub stationed: Option<bool>,
}

pub fn task_force_carrier(
    roster: &[&ShipModelRow],
    base: &impl Fn(u64) -> Option<CarrierBase>,
) -> BTreeSet<u32> {
    let mut states: BTreeSet<(u32, bool)> = BTreeSet::from([(0, true)]);
    for ship in roster {
        let Some(carrier) = is_carrier(ship) else {
            return BTreeSet::new();
        };
        let air = ship.counter.as_ref().map_or(0, |c| c.carrier_air_base);
        if !carrier || air == 0 {
            continue;
        }
        let Some(info) = base(air) else {
            return BTreeSet::new();
        };
        if !info.access {
            continue;
        }
        let (stationed, unstationed) = if info.kind != 0 { (4, 3) } else { (2, 1) };
        let mut next = BTreeSet::new();
        for (value, scanning) in states {
            if !scanning {
                next.insert((value, false));
                continue;
            }
            if info.stationed != Some(false) {
                next.insert((stationed, false));
            }
            if info.stationed != Some(true) {
                next.insert((unstationed, true));
            }
        }
        states = next;
    }
    states.into_iter().map(|(value, _)| value).collect()
}

pub fn counter_carrier(members: &[BTreeSet<u32>]) -> BTreeSet<u32> {
    let mut out = BTreeSet::from([0]);
    for member in members {
        if member.is_empty() {
            return BTreeSet::new();
        }
        out = out
            .iter()
            .flat_map(|a| member.iter().map(move |b| *a.max(b)))
            .collect();
    }
    out
}

pub fn carrier_icon(value: u32) -> Option<(&'static str, u32)> {
    match value {
        1 | 2 => Some((AIR_BASE_ICON, u32::from(value == 2))),
        3 | 4 => Some((ROCKET_SITE_ICON, u32::from(value == 4))),
        _ => None,
    }
}

pub const AIR_BASE_ICON: &str = "GFX_mapicon_air_base";
pub const ROCKET_SITE_ICON: &str = "GFX_mapicon_rocket_site";

pub fn port_carrier(members: &[BTreeSet<u32>]) -> BTreeSet<Option<(&'static str, u32)>> {
    let mut states: BTreeSet<[bool; 4]> = BTreeSet::from([[false, true, false, true]]);
    for member in members {
        if member.is_empty() {
            return BTreeSet::new();
        }
        let mut next = BTreeSet::new();
        for state in &states {
            if !state[1] {
                next.insert(*state);
                continue;
            }
            for value in member {
                let mut s = *state;
                match value {
                    1 | 2 => {
                        s[0] = true;
                        s[1] = *value == 1;
                    }
                    3 | 4 => {
                        s[2] = true;
                        s[3] = *value == 3;
                    }
                    _ => {}
                }
                next.insert(s);
            }
        }
        states = next;
    }
    states
        .into_iter()
        .map(|[air, first, rocket, third]| {
            (air || rocket).then_some((
                if air { AIR_BASE_ICON } else { ROCKET_SITE_ICON },
                u32::from(!(first || third)),
            ))
        })
        .collect()
}

pub fn leader_category(category: i32) -> u32 {
    match category {
        2 => 2,
        3 => 4,
        _ => 1,
    }
}

pub(crate) const HQ_PORTRAIT_SIZE: u32 = 1;
pub const UNKNOWN_LEADER_PORTRAIT: &str = "GFX_leader_unknown";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Portrait {
    Sprite(Vec<u8>),
    File(Vec<u8>),
    FallbackIfUnresolved(Box<Portrait>),
    Unrecorded(&'static str),
}

pub fn hq_portrait(
    leader: Option<&LeaderPortraitRow>,
    category: Option<i32>,
    character: Option<&CharacterPortraitRow>,
    tag: Option<&[u8]>,
) -> Portrait {
    let Some(leader) = leader else {
        return Portrait::Sprite(UNKNOWN_LEADER_PORTRAIT.as_bytes().to_vec());
    };
    if leader.character != 0 {
        let Some(character) = character else {
            return Portrait::Unrecorded("character row");
        };
        let Some(category) = category else {
            return Portrait::Unrecorded("leader category");
        };
        return match portrait_entry(
            &character.portraits,
            leader_category(category),
            HQ_PORTRAIT_SIZE,
        ) {
            Some(entry) if entry.is_set != 0 && entry.kind == 0 => {
                Portrait::Sprite(entry.identity.clone())
            }
            Some(entry) if entry.is_set != 0 && entry.kind == 1 => {
                Portrait::File(entry.identity.clone())
            }
            _ => Portrait::Unrecorded("generated culture portrait"),
        };
    }
    if !leader.portrait_c0.is_empty() {
        return Portrait::FallbackIfUnresolved(Box::new(Portrait::File(
            leader.portrait_c0.clone(),
        )));
    }
    if !leader.portrait_e0.is_empty() {
        return match tag.filter(|tag| !tag.is_empty()) {
            Some(tag) => Portrait::FallbackIfUnresolved(Box::new(Portrait::File(
                viewer_foundation::unit_rules::leader_directory_path(tag, &leader.portrait_e0)
                    .expect("a non-empty tag and picture always build a path"),
            ))),
            None => Portrait::Unrecorded("leader picture directory"),
        };
    }
    if !leader.portrait_100.is_empty() {
        return Portrait::FallbackIfUnresolved(Box::new(Portrait::Sprite(
            leader.portrait_100.clone(),
        )));
    }
    Portrait::Sprite(UNKNOWN_LEADER_PORTRAIT.as_bytes().to_vec())
}
