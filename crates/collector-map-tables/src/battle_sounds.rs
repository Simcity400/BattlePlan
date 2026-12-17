use crate::{
    clock::qpc,
    table_capture::{Arena, CaptureRows, grow_capacity},
    table_conversion::{table, unavailable},
};
use engine_allocation::{copy_vec, owned_vec};
use engine_native_memory::{Memory, walk::Outcome};
use engine_native_land::battle_sounds as native;
use replay_data::{rows::BattleSoundRow, rows::TableId, rows::tables};
use replay_frame::frame::TableView;

pub const N: usize = 1;
pub const TABLES: [TableId; N] = [TableId::BattleSounds];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Capacities {
    battles: usize,
    provinces: usize,
}

collector_primitives::capacity_max!(Capacities { battles, provinces });

impl Capacities {
    pub fn raise(&mut self, demand: native::Demand) {
        grow_capacity(&mut self.battles, demand.battles);
        grow_capacity(&mut self.provinces, demand.provinces);
    }
}

pub struct Captured {
    rows: CaptureRows<native::Row>,
    provinces: Arena<u32>,
}

impl Captured {
    pub fn vacant() -> Self {
        Self::with_capacities(&Capacities::default())
    }

    pub fn with_capacities(c: &Capacities) -> Self {
        Self {
            rows: CaptureRows::new(c.battles),
            provinces: Arena::new(c.provinces),
        }
    }

    pub fn reset(&mut self) {
        self.rows.reset();
        self.provinces.reset();
    }

    pub fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes() + self.provinces.allocated_bytes()
    }

    pub fn grow(&mut self, c: &mut Capacities) {
        self.rows.grow(&mut c.battles);
        self.provinces.grow(&mut c.provinces);
    }

    pub fn capture(&mut self, memory: &impl Memory, base: usize, _state: usize) -> [u64; N] {
        let _reads = crate::read_accounting::table(TABLES[0]);
        let begin = qpc();
        self.reset();
        let walk =
            native::walk(memory, base, &mut self.rows.rows, &mut self.provinces.first);
        self.rows.outcome = walk.outcome;
        self.provinces.len = walk.provinces;
        self.provinces.required = walk.required.provinces;
        [qpc().saturating_sub(begin).max(0) as u64]
    }

    pub fn outcomes(&self) -> [Outcome; N] {
        [self.rows.outcome]
    }

    pub fn tables(&self) -> [TableView; N] {
        let outcome = self.rows.outcome;
        let Some(provinces) = self.provinces.first.get(..self.provinces.len) else {
            return [unavailable("battle sound member arena length invalid")];
        };
        let Some(rows) = self.rows.rows.get(..outcome.len()) else {
            return [unavailable("walker row count exceeds allocated buffer")];
        };
        if rows.iter().any(|row| {
            row.provinces_start
                .checked_add(row.provinces_len)
                .is_none_or(|end| end > provinces.len())
        }) {
            return [unavailable(
                "battle sound members lie outside the captured arena",
            )];
        }
        [table::<tables::BattleSounds, _>(outcome, rows, |row| {
            BattleSoundRow {
                ordinal: row.ordinal,
                center_x: row.center_x,
                center_z: row.center_z,
                radius: row.radius,
                provinces: owned_vec(copy_vec(
                    &provinces[row.provinces_start..row.provinces_start + row.provinces_len],
                )),
                sounding: row.sounding,
                object: row.object,
            }
        })]
    }
}
