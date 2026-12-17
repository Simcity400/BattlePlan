use crate::{
    clock::qpc,
    table_capture::{Arena, CaptureRows},
    table_conversion::{table, unavailable},
};
use engine_allocation::{collect_vec, copy_vec, owned_vec};
use engine_native_memory::{Memory, walk::Outcome};
use engine_native_naval::cnaval_base;
use replay_data::rows::{NavalBaseRow, TableId, tables};
use replay_frame::frame::{TableInput, TableView};

pub const N: usize = 3;
pub const TABLES: [TableId; N] = [
    TableId::NavalBases,
    TableId::NavalRepairBases,
    TableId::NavalRepairQueue,
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Capacities {
    rows: usize,
    countries: usize,
}

collector_primitives::capacity_max!(Capacities { rows, countries });

impl Capacities {
    pub fn presize(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
    ) -> Result<(), &'static str> {
        let demand = cnaval_base::count(memory, base, state);
        let rows = collector_extended_support::demand::rows(demand.outcome)?;
        crate::country_scale::raise(&mut self.rows, rows);
        crate::country_scale::raise(&mut self.countries, demand.required_countries);
        Ok(())
    }
}

pub struct Captured {
    management: collector_naval_management::bases::Captured,
    owned: Option<collector_naval_management::bases::Owned>,
    rows: CaptureRows<cnaval_base::Row>,
    countries: Arena<u32>,
    country_tags: std::collections::HashMap<u32, Option<Vec<u8>>>,
    country_tags_key: Option<(usize, usize, usize, u32, u64)>,
}

impl Captured {
    pub fn vacant() -> Self {
        Self::with_capacities(&Capacities::default())
    }

    pub fn with_capacities(c: &Capacities) -> Self {
        Self {
            management: Default::default(),
            owned: None,
            rows: CaptureRows::new(c.rows),
            countries: Arena::new(c.countries),
            country_tags: std::collections::HashMap::new(),
            country_tags_key: None,
        }
    }

    pub fn reset(&mut self) {
        self.discard_owned();
        self.management = Default::default();
        self.rows.reset();
        self.countries.reset();
    }

    pub fn allocated_bytes(&self) -> usize {
        self.management
            .tables
            .iter()
            .filter_map(|table| table.as_ref().ok())
            .map(|rows| rows.allocated_bytes())
            .sum::<usize>()
            + self.rows.allocated_bytes()
            + self.countries.allocated_bytes()
            + self.country_tags.capacity()
                * std::mem::size_of::<(u32, Option<Vec<u8>>)>()
            + self
                .country_tags
                .values()
                .flatten()
                .map(Vec::capacity)
                .sum::<usize>()
    }

    pub fn grow(&mut self, c: &mut Capacities) {
        self.rows.grow(&mut c.rows);
        self.countries.grow(&mut c.countries);
    }

    /// # Safety
    /// Only the admitted naval-base capture (or an isolated fixture owning the global naval-base
    /// management store) may walk the authenticated image and update that store.
    pub unsafe fn capture(&mut self, memory: &impl Memory, base: usize, state: usize) -> [u64; N] {
        // SAFETY: Caller guarantees admitted naval-base capture ownership of the global store.
        unsafe { self.capture_impl(memory, base, state, None) }
    }

    /// # Safety
    /// Only the admitted naval-base capture (or an isolated fixture owning the global naval-base
    /// management store) may walk the authenticated image and take an owned publication loan, which
    /// must be decoded or discarded before reusing this frame or detaching.
    pub unsafe fn acquire(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        stopped: fn() -> bool,
    ) -> [u64; N] {
        // SAFETY: Caller guarantees admitted naval-base capture ownership and loan settlement.
        unsafe { self.capture_impl(memory, base, state, Some(stopped)) }
    }

    /// # Safety
    /// Caller holds admitted naval-base capture ownership of the global naval-base store.
    unsafe fn capture_impl(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        stopped: Option<fn() -> bool>,
    ) -> [u64; N] {
        let _reads = crate::read_accounting::table(TABLES[0]);
        let begin = qpc();
        self.reset();
        let mut management = match stopped {
            Some(stopped) => {
                // SAFETY: Caller guarantees admitted naval-base capture ownership and loan settlement.
                unsafe {
                    collector_naval_management::bases::Session::begin_owned(memory, base, stopped)
                }
            }
            None => {
                // SAFETY: Caller guarantees admitted naval-base capture ownership of the global store.
                unsafe { collector_naval_management::bases::Session::begin(memory, base) }
            }
        };
        let walked = cnaval_base::walk_observed(
            memory,
            base,
            state,
            &mut self.rows.rows,
            &mut self.countries.first,
            |pointer, row| management.visit(pointer, row),
        );
        if stopped.is_some() {
            (self.management, self.owned) = management.finish_owned(walked.outcome);
        } else {
            self.management = management.finish(walked.outcome);
        }
        self.rows.outcome = walked.outcome;
        self.countries.len = walked.countries;
        self.countries.required = walked.required_countries;
        let tags_key = state
            .checked_add(engine_native::cgame_state::COUNTRY_TAGS)
            .and_then(|addr| {
                engine_native_memory::cpdx_array::Array::read(
                    memory,
                    addr,
                    engine_native_memory::msvc_string::STRIDE,
                )
            })
            .and_then(|tags| {
                let seed = engine_native_memory::read::<u64>(
                    memory,
                    state.checked_add(engine_native::cgame_state::CAMPAIGN_SEED)?,
                )?;
                Some((base, state, tags.data, tags.count, seed))
            });
        if tags_key.is_none() || tags_key != self.country_tags_key {
            self.country_tags.clear();
            self.country_tags_key = tags_key;
        }
        for &country in &self.countries.first[..walked.countries] {
            if country == 0 {
                self.country_tags
                    .insert(0, cnaval_base::country_text(memory, base, state, 0).ok());
            } else {
                self.country_tags
                    .entry(country)
                    .or_insert_with(|| cnaval_base::country_text(memory, base, state, country).ok());
            }
        }
        [qpc().saturating_sub(begin).max(0) as u64, 0, 0]
    }

    pub fn decode_owned(&mut self) {
        if let Some(owned) = self.owned.take() {
            self.management = owned.decode();
        }
    }

    pub fn discard_owned(&mut self) {
        self.owned = None;
    }

    pub fn outcomes(&self) -> [Outcome; N] {
        let [bases, queues] = self.management.outcomes();
        [self.rows.outcome, bases, queues]
    }

    fn base_table(&self) -> TableView {
        let outcome = self.outcomes()[0];
        let Some(countries) = self.countries.first.get(..self.countries.len) else {
            return unavailable("naval base country arena length invalid");
        };
        let Some(rows) = self.rows.rows.get(..outcome.len()) else {
            return unavailable("walker row count exceeds allocated buffer");
        };
        if rows.iter().any(|r| {
            r.countries_start
                .checked_add(r.countries_len as usize)
                .is_none_or(|end| end > countries.len())
        }) {
            return unavailable("naval base country list lies outside captured arena");
        }
        table::<tables::NavalBases, _>(outcome, rows, |r| NavalBaseRow {
            province: r.province,
            country: r.country,
            level: r.level,
            healthy_level: r.healthy_level,
            countries: owned_vec(copy_vec(
                &countries[r.countries_start..r.countries_start + r.countries_len as usize],
            )),
            countries_unreadable: r.countries_unreadable,
            country_tags: replay_data::rows::Recorded::Value(
                owned_vec(collect_vec(
                    countries[r.countries_start..r.countries_start + r.countries_len as usize]
                        .iter()
                        .map(|country| {
                            self.country_tags
                                .get(country)
                                .and_then(Option::as_ref)
                                .map(|tag| owned_vec(copy_vec(tag)))
                        }),
                ))
                .into_iter()
                .collect(),
            ),
        })
    }

    pub fn table_inputs(&self) -> [TableInput; N] {
        let [bases, queue] = self.management.inputs();
        [self.base_table().into(), bases, queue]
    }

}
