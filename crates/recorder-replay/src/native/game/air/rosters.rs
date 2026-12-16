use super::{Block, Game, Recorded, Result, Rva, Snapshot, TableId, TableRows, cair_wing_layout};
use engine_native::ccountry;
use engine_native_air::cace;
use engine_native_memory::country_identity::Country;
use engine_native_parts::{cair_group as group, cair_theatre as theatre};
use replay_data::{
    cadence,
    rows::{AceDeath, AirAceRow, AirTheatreGroupRow, AirTheatreMemberRow, AirTheatreRow},
};

const THEATRE: Rva = Rva(0x44241f0);
const GROUP: Rva = Rva(0x4424188);
const THEATRE_COUNTRY: usize = 0x14;
const THEATRE_NAME: usize = 0x18;
const THEATRE_GROUPS: usize = 0x38;
const ACES: usize = 0x12a0;
const ACE: Rva = Rva(0x44235f8);
const ACE_OWNER: usize = 0xd0;
const WING: usize = 0xd8;
const NAME: usize = 0xe0;
const SURNAME: usize = 0x100;
const CALLSIGN: usize = 0x120;
const ALIVE: usize = 0x148;
const KILL_TYPE: usize = 0x14c;
const KILLER_ACE: usize = 0x150;
const KILLER_COUNTRY: usize = 0x158;
const HANDLED: usize = 0x15c;

impl Game {
    pub(in crate::native::game) fn air_rosters(
        &self,
        countries: &[Country],
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        snapshot.scheduled(TableId::AirAces, hour, full, || self.aces(countries));
        let ids = [
            TableId::AirTheatres,
            TableId::AirTheatreGroups,
            TableId::AirTheatreMembers,
        ];
        let rows = if cadence::should_walk(TableId::AirTheatres, hour, full) {
            self.air_theatres(countries)
        } else {
            Err(cadence::SKIPPED_REASON)
        };
        snapshot.group(ids, rows);
    }

    fn air_theatres(&self, countries: &[Country]) -> Result<[TableRows; 3]> {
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
                if owner != country.id {
                    return Err("native air theatre owner differs from country roster");
                }
                theatres.push(AirTheatreRow {
                    id,
                    owner,
                    ordinal: ordinal as u32,
                    name: self.text(pointer + THEATRE_NAME)?,
                });
                for (index, child) in self.pointers(pointer, THEATRE_GROUPS)?.into_iter().enumerate() {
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
                        let slot = wings.element(ordinal, 8).ok_or("invalid native air group slot")?;
                        let wing: u64 = self.field(slot, 0)?;
                        if wing as u32 != cair_wing_layout::TYPE {
                            return Err("native air theatre member has the wrong reference type");
                        }
                        members.push(AirTheatreMemberRow { group, wing, ordinal });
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
            for (index, pointer) in self.pointers(country.pointer, ACES)?.into_iter().enumerate() {
                let body = Block::<{ HANDLED + 1 }>::read(self, pointer)?;
                let id = body.field(cace::REFERENCE)?;
                if id == 0 || body.pointer(0)? != self.site(ACE)? || body.pointer(ACE_OWNER)? != country.pointer {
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
                    presentation: Recorded::NotRecorded,
                });
            }
        }
        rows.sort_unstable_by_key(|row| row.id);
        Ok(TableRows::AirAces(rows))
    }
}
