use super::{Array, Block, Game, Recorded, Result, Snapshot, TableId, TableRows};
use crate::native::game::{Country, STATE, cores::words, diplomacy, modifiers::Modifiers};
use engine_executable::modifier_keys::AIR_VOLUNTEER_CAPACITY;
use engine_map_air::radar_group;
use engine_native::{ccountry, crelation::status, modifier_accumulator};
use engine_native_parts::{cdiplomacy_status_layout, cradars_pool};
use engine_sites::Rva;
use replay_data::rows::{RadarCoverageRow, SentVolunteerRow, VolunteerHostRow};

const RADARS_POOL: usize = 0x10d0;
const RADARS: Rva = Rva(0x4484a90);
pub(super) const VOLUNTEER_HOSTS: usize = 0x13e8;
const VOLUNTEER_TALLIES: usize = 0x1400;

impl Game {
    pub(super) fn fog(
        &self,
        countries: &[Country],
        links: Array,
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        snapshot.scheduled(TableId::RadarCoverage, hour, full, || {
            self.radar(countries, links)
        });
        snapshot.scheduled(TableId::VolunteerHosts, hour, full, || {
            self.volunteer_hosts(countries, links)
        });
        snapshot.scheduled(TableId::SentVolunteers, hour, full, || {
            self.sent_volunteers(countries)
        });
    }

    pub(super) fn air_slot(&self, links: Array, country: u32) -> Result<u32> {
        if country == 0 {
            return Ok(0);
        }
        let entry = links
            .element(country, 4)
            .ok_or("native air country outside roster")?;
        self.field(entry, 0)
    }

    fn radar(&self, countries: &[Country], links: Array) -> Result<TableRows> {
        let mut rows = Vec::new();
        for country in countries {
            let pool = country.pointer + RADARS_POOL;
            let body = Block::<{ cradars_pool::COUNTRY + 4 }>::read(self, pool)?;
            if body.pointer(0)? != self.site(RADARS)?
                || self.air_slot(links, body.field(cradars_pool::COUNTRY)?)?
                    != country.canonical_slot
            {
                return Err("native radar pool type or country mismatch");
            }
            let groups = Array::from_header(body.field(cradars_pool::GROUPS)?, 8)
                .ok_or("invalid native radar group roster")?;
            for (ordinal, group) in self.read_slots(groups)?.into_iter().enumerate() {
                if group == 0 || self.pointer(group, radar_group::PARENT)? != pool {
                    return Err("native radar group parent mismatch");
                }
                let host = self.pointer(group, radar_group::STATE)?;
                let state = if host == 0 {
                    None
                } else {
                    self.check(host, STATE, "native radar state type mismatch")?;
                    Some(self.field(host, super::STATE_ID)?)
                };
                let provinces = words(self, self.array(group, radar_group::PROVINCES, 4)?)?;
                if provinces.contains(&0) {
                    return Err("native radar group contains province zero");
                }
                rows.push(RadarCoverageRow {
                    country: country.id,
                    ordinal: ordinal as u32,
                    state,
                    provinces,
                    radius: radar_group::symbol(self, group, host).map(|symbol| symbol.radius),
                });
            }
        }
        Ok(TableRows::RadarCoverage(rows))
    }

    fn sent_volunteers(&self, countries: &[Country]) -> Result<TableRows> {
        let mut rows = Vec::new();
        for country in countries {
            let sent = self.array(country.pointer, ccountry::SENT_VOLUNTEERS, 8)?;
            for ordinal in 0..sent.count {
                let address = sent
                    .element(ordinal, 8)
                    .ok_or("native sent volunteer missing")?;
                rows.push(SentVolunteerRow {
                    country: country.id,
                    ordinal,
                    division: self.field(address, 0)?,
                });
            }
        }
        Ok(TableRows::SentVolunteers(rows))
    }

    fn volunteer_hosts(&self, countries: &[Country], links: Array) -> Result<TableRows> {
        let mut rows = Vec::new();
        for country in countries {
            let hosts = self.array(country.pointer, VOLUNTEER_HOSTS, 4)?;
            let tallies = self.array(country.pointer, VOLUNTEER_TALLIES, 4)?;
            if hosts.count != tallies.count {
                return Err("native volunteer hosts and tallies differ in length");
            }
            for position in 0..hosts.count {
                let host = self.field(
                    hosts
                        .element(position, 4)
                        .ok_or("native volunteer host missing")?,
                    0,
                )?;
                let count = tallies
                    .element(position, 4)
                    .ok_or("native volunteer tally missing")?;
                rows.push(VolunteerHostRow {
                    country: country.id,
                    position,
                    host,
                    deployed_divisions: self.field(count, 0)?,
                    air_capacity_modifier: Recorded::Value(
                        self.volunteer_capacity(country.pointer, host, links).ok(),
                    ),
                });
            }
        }
        Ok(TableRows::VolunteerHosts(rows))
    }

    fn volunteer_capacity(&self, country: usize, host: u32, links: Array) -> Result<i64> {
        let slot = self.air_slot(links, host)?;
        let owner = self.diplomacy(country)?;
        let matrix = self.array(owner, cdiplomacy_status_layout::RELATIONS, 8)?;
        let pair = self.pointer(
            matrix
                .element(slot, 8)
                .ok_or("native volunteer host relation missing")?,
            0,
        )?;
        self.check(
            pair,
            diplomacy::RELATION_STATUS,
            "native volunteer relation type mismatch",
        )?;
        if self.pointer(pair, diplomacy::STATUS_OWNER)? != owner
            || self.air_slot(links, self.field(pair, status::TARGET_COUNTRY)?)? != slot
        {
            return Err("native volunteer relation owner or host mismatch");
        }
        let entry = modifier_accumulator::lookup_requested_at(
            self,
            pair + status::MODIFIER_ACCUMULATOR,
            AIR_VOLUNTEER_CAPACITY,
        )?;
        if !entry.present {
            return Ok(0);
        }
        Ok(Modifiers::read(self)?
            .registered_operands(self, AIR_VOLUNTEER_CAPACITY)?
            .effective(entry.raw))
    }
}
