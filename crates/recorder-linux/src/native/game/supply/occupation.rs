mod garrisons;
mod resistance;

use super::super::{COUNTRY, STATE, cores};
use super::{Array, Block, Country, Game, Result, Snapshot};
use engine_intelligence::ccountry_collaboration_data as collaboration;
use engine_native::{ccountry, cgame_state};
use engine_occupation::{
    ccountry_occupation_data as data, ccountry_occupation_status as status, coccupation_law,
    pdx_robin_hood_table as table,
};
use engine_sites::Rva;
use replay_data::{
    cadence,
    rows::{
        CountryCollaborationRow, OccupationGroupLaw, OccupationSettingsRow, Recorded,
        StateOccupationLawRow, TableId, TableRows,
    },
};
use std::collections::HashSet;

pub(in crate::native::game) const OCCUPATION: Rva = Rva(0x4430450);
pub(in crate::native::game) const GARRISON: Rva = Rva(0x4430568);
pub(in crate::native::game) const OCCUPIED_COUNTRY: Rva = Rva(0x4430508);
pub(in crate::native::game) const OCCUPATION_STATUS: usize = 0xfa8;
pub(in crate::native::game) const OCCUPATION_OWNER: usize = 0x20;
pub(in crate::native::game) const OCCUPATION_TABLE: usize = 0x40;
pub(in crate::native::game) const DEFAULT_GARRISON: usize = 0x70;

const OCCUPATION_SECONDARY: Rva = Rva(0x44304a8);
const LAW_DATABASE: Rva = Rva(0x454d580);
const LAW_DATABASE_TYPE: Rva = Rva(0x44736f8);
const LAW: Rva = Rva(0x447d980);
const COLLABORATION: Rva = Rva(0x44299a8);
const RELATION: Rva = Rva(0x4429a08);
const FALLBACK_LAW: usize = 0x40;
const DEFAULT_LAW: usize = 0x108;
const OCCUPIED_ROSTER: usize = 0x58;
const LAW_TABLE: usize = 0xa8;
const STATE_ID: usize = 0x48;
const COLLABORATION_STATUS: usize = 0xfb0;
const COLLABORATION_OWNER: usize = 0x38;
const OUTGOING: usize = 0x20;
const INCOMING: usize = 0x40;

const DAILY: [TableId; 5] = [
    TableId::OccupationSettings,
    TableId::StateOccupationLaws,
    TableId::StateGarrisons,
    TableId::StateAssignedManpower,
    TableId::CountryOccupationReserveManpower,
];

pub(super) fn capture(
    game: &Game,
    state: usize,
    countries: &[Country],
    links: Array,
    hour: i32,
    full: bool,
    snapshot: &mut Snapshot,
) {
    let states = game.slots(state, cgame_state::STATES);
    snapshot.record(
        TableId::StateResistance,
        states
            .as_deref()
            .map_err(|&reason| reason)
            .and_then(|states| resistance::capture(game, state, states, countries, links)),
    );
    snapshot.scheduled(TableId::CountryCollaboration, hour, full, || {
        collaborations(game, countries, links)
    });
    if !cadence::should_walk(TableId::OccupationSettings, hour, full) {
        snapshot
            .unavailable
            .extend(DAILY.map(|id| (id, cadence::SKIPPED_REASON)));
        return;
    }
    let owners = countries
        .iter()
        .map(|&country| status_pointer(game, country).map(|pointer| (country.id, pointer)))
        .collect::<Result<Vec<_>>>();
    let owners = match owners {
        Ok(owners) => owners,
        Err(reason) => {
            snapshot.unavailable.extend(DAILY.map(|id| (id, reason)));
            return;
        }
    };
    snapshot.record(
        TableId::CountryOccupationReserveManpower,
        garrisons::reserve(game, &owners),
    );
    let groups = groups(game, &owners, links);
    snapshot.record(
        TableId::OccupationSettings,
        settings(game, &owners, groups.as_deref().ok()),
    );
    let groups = groups.as_deref().map_err(|&reason| reason);
    snapshot.record(
        TableId::StateOccupationLaws,
        groups.and_then(|groups| laws(game, groups)),
    );
    let garrisons = groups.and_then(|groups| garrisons::capture(game, groups, &states?));
    snapshot.group(
        [TableId::StateGarrisons, TableId::StateAssignedManpower],
        garrisons,
    );
}

fn canonical(game: &Game, links: Array, id: u32) -> Result<u32> {
    let address = links
        .element(id, 4)
        .ok_or("native occupation country link missing")?;
    let slot = game.field(address, 0)?;
    if slot == 0 || slot >= links.count {
        return Err("native occupation country link invalid");
    }
    Ok(slot)
}

fn collaborations(game: &Game, countries: &[Country], links: Array) -> Result<TableRows> {
    let mut incoming = HashSet::new();
    let mut outgoing = Vec::new();
    for country in countries {
        let pointer = game.pointer(country.pointer, COLLABORATION_STATUS)?;
        game.check(
            pointer,
            COLLABORATION,
            "native collaboration status type mismatch",
        )?;
        if game.pointer(pointer, COLLABORATION_OWNER)? != country.pointer {
            return Err("native collaboration owner mismatch");
        }
        for source in cores::words(game, game.array(pointer, INCOMING, 4)?)? {
            let source = canonical(game, links, source)?;
            if source == country.canonical_slot
                || !incoming.insert((source, country.canonical_slot))
            {
                return Err("duplicate or self-referencing native collaboration");
            }
        }
        for entry in game.pointers(pointer, OUTGOING)? {
            game.check(
                entry,
                RELATION,
                "native collaboration relation type mismatch",
            )?;
            outgoing.push(CountryCollaborationRow {
                source: country.id,
                target: game.field(entry, collaboration::TARGET_COUNTRY)?,
                progress: game.field(entry, collaboration::PROGRESS)?,
            });
        }
    }
    for row in &outgoing {
        let pair = (
            canonical(game, links, row.source)?,
            canonical(game, links, row.target)?,
        );
        if !incoming.remove(&pair) {
            return Err("native collaboration missing a unique incoming link");
        }
    }
    if !incoming.is_empty() {
        return Err("native collaboration missing an outgoing relation");
    }
    outgoing.sort_unstable_by_key(|row| (row.source, row.target));
    Ok(TableRows::CountryCollaboration(outgoing))
}

fn status_pointer(game: &Game, country: Country) -> Result<usize> {
    let pointer = game.pointer(country.pointer, OCCUPATION_STATUS)?;
    game.check(
        pointer,
        OCCUPATION,
        "native occupation status type mismatch",
    )?;
    game.check(
        pointer + status::SECONDARY_BASE,
        OCCUPATION_SECONDARY,
        "native secondary occupation status type mismatch",
    )?;
    if game.pointer(pointer, OCCUPATION_OWNER)? != country.pointer {
        return Err("native occupation owner mismatch");
    }
    Ok(pointer)
}

struct Group {
    controller: u32,
    occupied: u32,
    pointer: usize,
}

fn group(game: &Game, parent: usize, pointer: usize) -> Result<u32> {
    game.check(
        pointer,
        OCCUPIED_COUNTRY,
        "native occupied-country type mismatch",
    )?;
    if game.pointer(pointer, data::PARENT_STATUS)? != parent {
        return Err("native occupied-country parent mismatch");
    }
    game.field(pointer, data::OCCUPIED_COUNTRY)
}

fn scope_country(game: &Game, pointer: usize) -> Result<u32> {
    let country = game.pointer(pointer, data::OCCUPIED_COUNTRY_POINTER)?;
    game.check(country, COUNTRY, "native occupied-country scope mismatch")?;
    game.field(country, ccountry::ID)
}

fn groups(game: &Game, owners: &[(u32, usize)], links: Array) -> Result<Vec<Group>> {
    let mut rows = Vec::new();
    for &(controller, status) in owners {
        table::visit(game, status + OCCUPATION_TABLE, |entry| {
            let occupied = group(game, status, entry.value)?;
            if canonical(game, links, occupied)? != entry.key {
                return Err("native occupation key differs from occupied country slot");
            }
            rows.push(Group {
                controller,
                occupied,
                pointer: entry.value,
            });
            Ok(())
        })?;
    }
    let key = |row: &Group| (row.controller, row.occupied);
    rows.sort_unstable_by_key(key);
    if rows.windows(2).any(|pair| key(&pair[0]) == key(&pair[1])) {
        return Err("duplicate native occupied country");
    }
    Ok(rows)
}

fn law(game: &Game, pointer: usize) -> Result<Vec<u8>> {
    game.check(pointer, LAW, "native occupation law type mismatch")?;
    game.text(pointer + coccupation_law::NAME)
}

fn fallback(game: &Game) -> Result<Vec<u8>> {
    let db = game.pointer(game.site(LAW_DATABASE)?, 0)?;
    game.check(
        db,
        LAW_DATABASE_TYPE,
        "native occupation law database type mismatch",
    )?;
    law(game, game.pointer(db, FALLBACK_LAW)?)
}

fn group_laws(game: &Game, country: u32, groups: &[Group]) -> Result<Vec<OccupationGroupLaw>> {
    let start = groups.partition_point(|row| row.controller < country);
    groups[start..]
        .iter()
        .take_while(|row| row.controller == country)
        .map(|row| {
            let pointer = game.pointer(row.pointer, data::GROUP_LAW)?;
            Ok(OccupationGroupLaw {
                occupied: row.occupied,
                scope_country: scope_country(game, row.pointer).ok(),
                law: (pointer != 0).then(|| law(game, pointer)).transpose()?,
            })
        })
        .collect()
}

fn occupied(game: &Game, status: usize) -> Result<Vec<u32>> {
    game.pointers(status, OCCUPIED_ROSTER)?
        .into_iter()
        .map(|pointer| {
            group(game, status, pointer)?;
            scope_country(game, pointer)
        })
        .collect()
}

fn settings(game: &Game, owners: &[(u32, usize)], groups: Option<&[Group]>) -> Result<TableRows> {
    let fallback = fallback(game).ok();
    let mut rows = Vec::with_capacity(owners.len());
    for &(country, status) in owners {
        let default = game.pointer(status, DEFAULT_LAW)?;
        rows.push(OccupationSettingsRow {
            country,
            garrison_template: game.garrison_template(game.pointer(status, DEFAULT_GARRISON)?)?,
            default_law_present: u8::from(default != 0),
            law: if default == 0 {
                Vec::new()
            } else {
                law(game, default)?
            },
            occupied: Recorded::Value(occupied(game, status).ok()),
            group_laws: Recorded::Value(
                groups.and_then(|groups| group_laws(game, country, groups).ok()),
            ),
            fallback_law: Recorded::Value(fallback.clone()),
        });
    }
    Ok(TableRows::OccupationSettings(rows))
}

fn laws(game: &Game, groups: &[Group]) -> Result<TableRows> {
    let mut rows = Vec::new();
    for group in groups {
        table::visit(game, group.pointer + LAW_TABLE, |entry| {
            rows.push(StateOccupationLawRow {
                controller: group.controller,
                occupied: group.occupied,
                state: entry.key,
                name: law(game, entry.value)?,
            });
            Ok(())
        })?;
    }
    let key = |row: &StateOccupationLawRow| (row.controller, row.occupied, row.state);
    rows.sort_unstable_by_key(key);
    if rows.windows(2).any(|pair| key(&pair[0]) == key(&pair[1])) {
        return Err("duplicate native state occupation law");
    }
    Ok(TableRows::StateOccupationLaws(rows))
}
