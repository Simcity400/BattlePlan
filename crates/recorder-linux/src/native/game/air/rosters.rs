pub(super) mod launch;

use super::{
    Array, Block, Game, HashSet, Recorded, Result, Rva, Snapshot, TableId, TableRows,
    cair_wing_layout,
};
use crate::native::game::cores::words;
use engine_native::{ccountry, cgame_state};
use engine_native_air::cace;
use engine_native_memory::{country_identity::Country, cpdx_array};
use engine_native_parts::{cair_group as group, cair_theatre as theatre};
use replay_data::{
    cadence,
    rows::{
        AceDeath, AirAcePortraitInputs, AirAcePresentation, AirAceRow, AirDailyRosterRow,
        AirTheatreGroupRow, AirTheatreMemberRow, AirTheatreRow,
    },
};

const THEATRE: Rva = Rva(0x44241f0);
const DAILY_COUNTRY_ROSTER: usize = 0x980;
const GROUP: Rva = Rva(0x4424188);
const THEATRE_COUNTRY: usize = 0x14;
const THEATRE_NAME: usize = 0x18;
const THEATRE_GROUPS: usize = 0x38;
const ACES: usize = 0x12a0;
pub(super) const ACE: Rva = Rva(0x44235f8);
pub(super) const ACE_OWNER: usize = 0xd0;
pub(super) const WING: usize = 0xd8;
const NAME: usize = 0xe0;
const SURNAME: usize = 0x100;
const CALLSIGN: usize = 0x120;
const PORTRAIT_GENDER: usize = 0x140;
const PORTRAIT_INDEX: usize = 0x144;
const GUI: Rva = Rva(0x47267e8);
const GAME_GUI: Rva = Rva(0x4420078);
const MALE_PORTRAITS: usize = 0x7f0;
const FEMALE_PORTRAITS: usize = 0x808;
const GRAPHICAL_CULTURE_2D: usize = 0x1028;
pub(super) const ALIVE: usize = 0x148;
const KILL_TYPE: usize = 0x14c;
const KILLER_ACE: usize = 0x150;
const KILLER_COUNTRY: usize = 0x158;
const HANDLED: usize = 0x15c;

impl Game {
    pub(in crate::native::game) fn air_rosters(
        &self,
        state: usize,
        countries: &[Country],
        links: Array,
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        self.fog(countries, links, hour, full, snapshot);
        self.raid_rosters(state, links, hour, full, snapshot);
        snapshot.scheduled(TableId::RaidIntelInputs, hour, full, || {
            self.raid_intelligence(state, countries, links)
        });
        snapshot.scheduled(TableId::RaidCountryInputs, hour, full, || {
            self.raid_launch_countries(state, countries)
        });
        snapshot.scheduled(TableId::AceRangeInputs, hour, full, || {
            self.ace_ranges(countries)
        });
        snapshot.scheduled(TableId::RaidFacilities, hour, full, || {
            self.raid_facilities(countries, links)
        });
        snapshot.scheduled(TableId::AirSortieModifierMetadata, hour, full, || {
            self.sortie_metadata()
        });
        snapshot.scheduled(TableId::AirAces, hour, full, || self.aces(countries));
        snapshot.scheduled(TableId::AirDailyRoster, hour, full, || {
            self.air_daily_roster(state, countries, links)
        });
        let ids = [
            TableId::AirTheatres,
            TableId::AirTheatreGroups,
            TableId::AirTheatreMembers,
        ];
        let rows = if cadence::should_walk(TableId::AirTheatres, hour, full) {
            self.air_theatres(countries, links)
        } else {
            Err(cadence::SKIPPED_REASON)
        };
        snapshot.group(ids, rows);
    }

    fn air_daily_roster(
        &self,
        state: usize,
        countries: &[Country],
        links: Array,
    ) -> Result<TableRows> {
        let slots = self.array(state, cgame_state::COUNTRIES, 8)?;
        let mut eligible = HashSet::new();
        for slot in words(self, self.array(state, DAILY_COUNTRY_ROSTER, 4)?)? {
            if (slot as i32) <= 0 {
                return Err("invalid native daily country slot");
            }
            let country = self.air_country(slots, slot)?;
            let canonical = self.air_slot(links, self.field(country, ccountry::ID)?)?;
            if canonical == 0 || self.air_country(slots, canonical)? != country {
                return Err("native daily country identity mismatch");
            }
            eligible.insert(canonical);
        }
        let mut rows: Vec<_> = countries
            .iter()
            .map(|country| AirDailyRosterRow {
                country: country.id,
                eligible: eligible.contains(&country.canonical_slot),
            })
            .collect();
        rows.sort_unstable_by_key(|row| row.country);
        Ok(TableRows::AirDailyRoster(rows))
    }

    fn air_theatres(&self, countries: &[Country], links: Array) -> Result<[TableRows; 3]> {
        let mut theatres = Vec::new();
        let mut groups = Vec::new();
        let mut members = Vec::new();
        for country in countries {
            for (ordinal, pointer) in self
                .pointers(country.pointer, ccountry::AIR_THEATRES)?
                .into_iter()
                .enumerate()
            {
                let id = self.reference(pointer, THEATRE, theatre::TYPE)?;
                let owner = self.field(pointer, THEATRE_COUNTRY)?;
                if self.air_slot(links, owner)? != country.canonical_slot {
                    return Err("native air theatre owner differs from country roster");
                }
                theatres.push(AirTheatreRow {
                    id,
                    owner,
                    ordinal: ordinal as u32,
                    name: self.text(pointer + THEATRE_NAME)?,
                });
                for (index, child) in self
                    .pointers(pointer, THEATRE_GROUPS)?
                    .into_iter()
                    .enumerate()
                {
                    let group = self.reference(child, GROUP, group::TYPE)?;
                    if self.field::<u64>(child, group::THEATRE_HANDLE)? != id {
                        return Err("native air group parent differs from theatre");
                    }
                    groups.push(AirTheatreGroupRow {
                        id: group,
                        theatre: id,
                        ordinal: index as u32,
                        name: self.text(child + group::NAME)?,
                    });
                    let wings = self.array(child, group::WINGS, 8)?;
                    for ordinal in 0..wings.count {
                        let slot = wings
                            .element(ordinal, 8)
                            .ok_or("invalid native air group slot")?;
                        let wing: u64 = self.field(slot, 0)?;
                        if wing as u32 != cair_wing_layout::TYPE {
                            return Err("native air theatre member has the wrong reference type");
                        }
                        members.push(AirTheatreMemberRow {
                            group,
                            wing,
                            ordinal,
                        });
                    }
                }
            }
        }
        theatres.sort_unstable_by_key(|row| row.id);
        groups.sort_unstable_by_key(|row| row.id);
        members.sort_unstable_by_key(|row| (row.group, row.wing));
        Ok([
            TableRows::AirTheatres(theatres),
            TableRows::AirTheatreGroups(groups),
            TableRows::AirTheatreMembers(members),
        ])
    }

    fn aces(&self, countries: &[Country]) -> Result<TableRows> {
        let mut rows = Vec::new();
        for country in countries {
            for (index, pointer) in self
                .pointers(country.pointer, ACES)?
                .into_iter()
                .enumerate()
            {
                let body = Block::<{ HANDLED + 1 }>::read(self, pointer)?;
                let id = body.field(cace::REFERENCE)?;
                if id == 0
                    || body.pointer(0)? != self.site(ACE)?
                    || body.pointer(ACE_OWNER)? != country.pointer
                {
                    return Err("native ace identity or roster owner mismatch");
                }
                let alive = body.field(ALIVE)?;
                let handled = body.field(HANDLED)?;
                if alive > 1 || handled > 1 {
                    return Err("native ace alive or handled flag invalid");
                }
                let death = if alive == 0 {
                    Some(AceDeath {
                        killer_ace: body.field(KILLER_ACE)?,
                        killer_country: body.field(KILLER_COUNTRY)?,
                    })
                } else {
                    None
                };
                rows.push(AirAceRow {
                    id,
                    country: country.id,
                    ordinal: index as u32,
                    aircraft_type_mask: body.field(cace::AIRCRAFT_TYPE_MASK)?,
                    assigned_wing: body.field(WING)?,
                    alive,
                    handled,
                    kill_type: body.field(KILL_TYPE)?,
                    death,
                    name: body.text(self, pointer, NAME)?,
                    surname: body.text(self, pointer, SURNAME)?,
                    callsign: body.text(self, pointer, CALLSIGN)?,
                    presentation: Recorded::Value(
                        self.ace_presentation(country, pointer, &body).ok(),
                    ),
                });
            }
        }
        rows.sort_unstable_by_key(|row| row.id);
        Ok(TableRows::AirAces(rows))
    }

    fn ace_presentation(
        &self,
        country: &Country,
        ace: usize,
        body: &Block<{ HANDLED + 1 }>,
    ) -> Result<AirAcePresentation> {
        let gender = body.field(PORTRAIT_GENDER)?;
        let pool_index = body.field(PORTRAIT_INDEX)?;
        let definition = match self.pointer(ace, launch::ACE_TYPE)? {
            0 => None,
            pointer => Some(self.text(pointer + cace::TYPE_NAME)?),
        };
        Ok(AirAcePresentation {
            gender,
            pool_index,
            definition,
            portrait: self.ace_portrait(country, gender, pool_index).ok(),
        })
    }

    fn ace_portrait(
        &self,
        country: &Country,
        gender: u8,
        index: i32,
    ) -> Result<AirAcePortraitInputs> {
        let gui = self.pointer(self.site(GUI)?, 0)?;
        self.check(gui, GAME_GUI, "native ace portrait GUI mismatch")?;
        let offset = if gender == 0 {
            MALE_PORTRAITS
        } else {
            FEMALE_PORTRAITS
        };
        let pools = self.array(gui, offset, cpdx_array::STRIDE)?;
        let selected = |slot| -> Result<Option<Vec<u8>>> {
            let at = pools
                .element(slot, cpdx_array::STRIDE)
                .ok_or("native ace portrait country missing")?;
            let portraits = self.array(at, 0, 32)?;
            if portraits.count == 0 {
                return Ok(None);
            }
            let ordinal = u32::try_from(index % portraits.count as i32)
                .map_err(|_| "negative native ace portrait index")?;
            let entry = portraits
                .element(ordinal, 32)
                .ok_or("native ace portrait missing")?;
            self.text(entry).map(Some)
        };
        let mut inputs = AirAcePortraitInputs {
            cached: selected(country.canonical_slot)?,
            ..Default::default()
        };
        if inputs.cached.is_none() {
            inputs.culture = Some(self.text(country.pointer + GRAPHICAL_CULTURE_2D)?);
            inputs.fallback = selected(0).ok().flatten();
        }
        Ok(inputs)
    }
}
