use super::{Block, Game, Result, Snapshot, complete};
use engine_events::{ccountry_experience_status as experience, cnuke};
use engine_focus::{
    ccontinuous_national_focus, cnational_focus, cnational_focus_progress as focus, cnational_focus_tree,
};
use engine_fuel::ccountry_fuel_status as fuel;
use engine_native_memory::{country_identity::Country, walk::Buffer};
use engine_sites::Rva;
use replay_data::cadence;
use replay_data::rows::{
    CompletedFocusRow, CountryExperienceRow, CountryFuelConsumerRow, CountryFuelRow, FocusRow, NukeRow, Recorded,
    SliceReadRow, TableId, TableRows,
};

const EXPERIENCE: Rva = Rva(0x4429130);
const FUEL: Rva = Rva(0x44291a8);
const FOCUS_PROGRESS: Rva = Rva(0x43ad3d8);
const FOCUS_TREE: Rva = Rva(0x43ad1b0);
const FOCUS: Rva = Rva(0x43ad270);
const JOINT_FOCUS: Rva = Rva(0x449aa88);
const CONTINUOUS_FOCUS: Rva = Rva(0x43ab2f8);
const COUNTRY_EXPERIENCE: usize = 0x1528;
const COUNTRY_FUEL: usize = 0x1520;
const COUNTRY_TREE: usize = 0x1338;
const COUNTRY_PROGRESS: usize = 0x1348;
const PAUSED: usize = 0xa0;
const COUNTRY_NUKES: usize = 0x12d8;
const NUKE: Rva = Rva(0x447d8f0);

impl Game {
    fn nukes(&self, countries: &[Country]) -> Result<TableRows> {
        let vtable = self.site(NUKE)? as u64;
        let mut rows = Vec::new();
        for country in countries {
            let entries = self.array(country.pointer, COUNTRY_NUKES, cnuke::STRIDE)?;
            for ordinal in 0..entries.count {
                let address = entries
                    .element(ordinal, cnuke::STRIDE)
                    .ok_or("native nuke stockpile address invalid")?;
                let bytes: [u8; cnuke::STRIDE] = self.field(address, 0)?;
                let entry = cnuke::decode_row(&bytes, vtable, country.pointer, country.id, ordinal)?;
                rows.push(NukeRow {
                    country: entry.country,
                    nuke_type: entry.nuke_type,
                    amount_raw: entry.amount_raw,
                    ready: entry.ready,
                });
            }
        }
        Ok(TableRows::Nukes(rows))
    }

    pub(super) fn progress(&self, countries: &[Country], hour: i32, full: bool, snapshot: &mut Snapshot) {
        snapshot.scheduled(TableId::Nukes, hour, full, || self.nukes(countries));
        let ids = [TableId::Focus, TableId::CompletedFocuses];
        let focuses = self.focuses(countries);
        if focuses.is_ok() {
            for table in ids {
                snapshot.reads.extend(countries.iter().map(|country| SliceReadRow {
                    table: table.index() as u32,
                    owner: country.id,
                    sample_hour: hour,
                }));
            }
        }
        snapshot.group(ids, focuses);
        snapshot.scheduled(TableId::CountryExperience, hour, full, || self.experience(countries));
        if !cadence::should_walk(TableId::CountryFuel, hour, full) {
            for table in [TableId::CountryFuel, TableId::CountryFuelConsumers] {
                snapshot.record(table, Err(cadence::SKIPPED_REASON));
            }
            return;
        }
        let mut fuel_rows = Vec::new();
        let mut consumers = Vec::new();
        let outcomes = match self.site(FUEL) {
            Ok(vtable) => fuel::walk_countries(
                self,
                vtable,
                COUNTRY_FUEL,
                countries.iter().copied().map(Ok),
                Buffer::Growing(&mut fuel_rows),
                Buffer::Growing(&mut consumers),
            ),
            Err(reason) => fuel::Outcomes::unavailable(reason),
        };
        snapshot.record(
            TableId::CountryFuel,
            complete(outcomes.fuel, fuel_rows)
                .map(|rows| TableRows::CountryFuel(rows.into_iter().map(fuel_row).collect())),
        );
        snapshot.record(
            TableId::CountryFuelConsumers,
            complete(outcomes.consumers, consumers).map(|rows| {
                TableRows::CountryFuelConsumers(
                    rows.into_iter()
                        .map(|row| CountryFuelConsumerRow {
                            country: row.country,
                            index: row.index,
                            priority: row.priority,
                            requested_raw: row.requested_raw,
                            received_raw: row.received_raw,
                        })
                        .collect(),
                )
            }),
        );
    }

    fn experience(&self, countries: &[Country]) -> Result<TableRows> {
        let vtable = self.site(EXPERIENCE)?;
        let mut rows = Vec::with_capacity(countries.len());
        for &country in countries {
            let row = experience::read_country(self, vtable, country, COUNTRY_EXPERIENCE)?;
            rows.push(CountryExperienceRow {
                country: country.id,
                army_raw: row.army_raw,
                army_daily_raw: row.army_daily_raw,
                army_daily_training_raw: row.army_daily_training_raw,
                navy_raw: row.navy_raw,
                navy_daily_raw: row.navy_daily_raw,
                navy_daily_training_raw: row.navy_daily_training_raw,
                air_raw: row.air_raw,
                air_daily_raw: row.air_daily_raw,
                armies_for_training_raw: row.armies_for_training_raw,
            });
        }
        Ok(TableRows::CountryExperience(rows))
    }

    fn focuses(&self, countries: &[Country]) -> Result<[TableRows; 2]> {
        let resolve = |site| self.site(site);
        let token = |pointer, class| focus_token(self, pointer, class, resolve);
        let mut rows = Vec::with_capacity(countries.len());
        let mut completed = Vec::new();
        for country in countries {
            let tree = self.pointer(country.pointer, COUNTRY_TREE)?;
            let progress = self.pointer(country.pointer, COUNTRY_PROGRESS)?;
            let body = Block::<{ PAUSED + 1 }>::read(self, progress)?;
            if body.pointer(0)? != self.site(FOCUS_PROGRESS)? || body.pointer(focus::COUNTRY)? != country.pointer {
                return Err("native national focus progress owner mismatch");
            }
            let done = self.pointers(progress, focus::COMPLETED_DATA)?;
            rows.push(FocusRow {
                country: country.id,
                tree: token(tree, FOCUS_TREE)?,
                current: token(body.pointer(focus::CURRENT)?, FOCUS)?,
                continuous: token(body.pointer(focus::CONTINUOUS)?, CONTINUOUS_FOCUS)?,
                progress: body.field(focus::PROGRESS)?,
                completed_count: i32::try_from(done.len()).map_err(|_| "native completed focus count overflow")?,
                paused: body.field(PAUSED)?,
            });
            for (ordinal, pointer) in done.into_iter().enumerate() {
                completed.push(CompletedFocusRow {
                    country: country.id,
                    ordinal: ordinal as u32,
                    token: token(pointer, FOCUS)?.ok_or("missing native completed focus")?,
                });
            }
        }
        Ok([TableRows::Focus(rows), TableRows::CompletedFocuses(completed)])
    }
}

fn focus_token(
    memory: &impl engine_native_memory::Memory,
    pointer: usize,
    class: Rva,
    resolve: impl Fn(Rva) -> Result<usize>,
) -> Result<Option<Vec<u8>>> {
    if pointer == 0 {
        return Ok(None);
    }
    let vtable: u64 = engine_native_memory::read(memory, pointer).ok_or("unreadable native focus type")?;
    if vtable as usize != resolve(class)? && !(class == FOCUS && vtable as usize == resolve(JOINT_FOCUS)?) {
        return Err("native national focus type mismatch");
    }
    let offset = match class {
        FOCUS_TREE => cnational_focus_tree::TOKEN,
        CONTINUOUS_FOCUS => ccontinuous_national_focus::TOKEN,
        _ => cnational_focus::TOKEN,
    };
    super::read_text(memory, pointer + offset).map(Some)
}

#[test]
fn recorder_oracle_native_joint_focus_has_a_national_focus_token() {
    use engine_native_memory::memory::SliceMemory;
    let base = 0x1000_usize;
    let mut data = [0_u8; 0x38];
    data[..8].copy_from_slice(&JOINT_FOCUS.0.to_le_bytes());
    data[0x18..0x20].copy_from_slice(&(base + 0x28).to_le_bytes());
    data[0x20..0x28].copy_from_slice(&5_usize.to_le_bytes());
    data[0x28..0x2d].copy_from_slice(b"joint");
    let memory = SliceMemory { base, bytes: &data };
    let resolve = |site: Rva| Ok(site.0);
    assert_eq!(
        focus_token(&memory, base, FOCUS, resolve).unwrap(),
        Some(b"joint".to_vec())
    );
    assert!(focus_token(&memory, base, CONTINUOUS_FOCUS, resolve).is_err());
}

fn fuel_row(row: fuel::Row) -> CountryFuelRow {
    CountryFuelRow {
        country: row.country,
        country_instance: Recorded::Value(row.country_instance),
        current_raw: row.current_raw,
        maximum_raw: row.maximum_raw,
        lend_lease_gain_raw: row.lend_lease_gain_raw,
        ring_gain_raw: row.ring_gain_raw,
        ring_consumed_raw: row.ring_consumed_raw,
        ring_other_raw: row.ring_other_raw,
        ring_received_0_raw: row.ring_received_raw[0],
        ring_received_1_raw: row.ring_received_raw[1],
        ring_received_2_raw: row.ring_received_raw[2],
        demand: Recorded::NotRecorded,
        award_day: Recorded::NotRecorded,
        ..Default::default()
    }
}

#[test]
fn recorder_oracle_native_fuel_never_publishes_spare_capacity_or_partial_rows() {
    use engine_native_memory::walk::Outcome;

    let row = fuel_row(fuel::Row::default());
    assert_eq!(row.demand, Recorded::NotRecorded);
    assert_eq!(row.award_day, Recorded::NotRecorded);
    assert_eq!(complete(Outcome::Rows { len: 1 }, vec![7, 0]).unwrap(), [7]);
    assert!(complete(Outcome::Rows { len: 2 }, vec![7]).is_err());
    assert!(complete(Outcome::Truncated { len: 1, unread_rows: 1 }, vec![7]).is_err());
}
