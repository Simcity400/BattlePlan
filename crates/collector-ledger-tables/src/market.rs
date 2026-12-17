use collector_observers::market_changes::{self as producer, held};
use collector_projection::{projection::Projection, table_conversion::unavailable};
use engine_native_memory::{Memory, walk::Outcome};
use replay_data::rows::{MarketEventRow, TableId, TableRows};
use replay_frame::frame::{TableInput, TableView};
use std::mem::size_of;
pub const N: usize = 4;
pub const TABLES: [TableId; N] = [
    TableId::CountryMarket,
    TableId::MarketContractTerms,
    TableId::LendLeaseAgreements,
    TableId::MarketEvents,
];
pub type Capacities = usize;
pub struct Captured {
    events: Vec<MarketEventRow>,
    outcomes: [Outcome; N],
    changes: std::sync::Mutex<Option<held::Changes>>,
    refusal: Option<&'static str>,
    event_refusal: Option<&'static str>,
}
impl Captured {
    pub fn vacant() -> Self {
        Self::with_capacities(&0)
    }
    pub fn with_capacities(capacity: &Capacities) -> Self {
        Self {
            events: engine_allocation::owned_vec(engine_allocation::vec(*capacity)),
            outcomes: [Outcome::Unavailable {
                reason: "market capture not supplied",
            }; N],
            changes: std::sync::Mutex::new(None),
            refusal: Some("market capture not supplied"),
            event_refusal: None,
        }
    }
    pub fn reset(&mut self) {
        self.events.clear();
        self.outcomes = [Outcome::Unavailable {
            reason: "market capture not supplied",
        }; N];
        *self
            .changes
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.refusal = Some("market capture not supplied");
        self.event_refusal = None;
    }
    pub fn grow(&mut self, capacity: &mut Capacities) {
        *capacity = (*capacity).max(producer::capacity());
    }
    pub fn allocated_bytes(&self) -> usize {
        self.events.capacity() * size_of::<MarketEventRow>()
    }
    pub fn fail(&mut self, reason: &'static str) {
        self.refusal = Some(reason);
        self.event_refusal = Some(reason);
        self.outcomes = [Outcome::Unavailable { reason }; N];
        *self
            .changes
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
    /// # Safety
    /// Caller must hold hourly capture admission as the sole consumer of market events while
    /// observer storage stays live and teardown is excluded.
    pub unsafe fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        _state: usize,
        hour: i32,
        full: bool,
    ) -> [u64; N] {
        self.reset();
        let begin = crate::clock::qpc();
        // SAFETY: Caller holds hourly capture admission as the sole market-events consumer.
        self.event_refusal = unsafe { producer::drain(&mut self.events) }.err();
        let full = full || held::full_publication_required();
        if !full && let Some(reason) = self.event_refusal {
            held::refuse(reason);
        }
        let events = if self.event_refusal.is_none() {
            &self.events[..]
        } else {
            &[]
        };
        match held::acquire(memory, base, events, hour, full) {
            Ok(mut changes) if self.event_refusal.is_none() || full => {
                self.events.clear();
                if let Err(reason) = producer::publish(&mut changes.events) {
                    self.event_refusal = Some(reason);
                }
                *self
                    .changes
                    .get_mut()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(changes);
                self.refusal = None;
            }
            Ok(_) => self.refusal = self.event_refusal,
            Err(reason) => {
                self.refusal = Some(reason);
                let mut missing = Vec::new();
                held::unavailable_amounts(&self.events, &mut missing);
                self.events.extend(missing);
                if let Err(reason) = producer::publish(&mut self.events) {
                    self.event_refusal = Some(reason);
                }
                *self
                    .changes
                    .get_mut()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(held::Changes {
                    owners: [Vec::new(), Vec::new()],
                    agreement_keys: Vec::new(),
                    contract_keys: Vec::new(),
                    countries: Vec::new(),
                    contracts: Vec::new(),
                    agreements: Vec::new(),
                    refusals: [Some(reason); 3],
                    events: std::mem::take(&mut self.events),
                    full,
                    countries_full: full,
                });
            }
        }
        self.outcomes = self.observed_outcomes();
        [
            0,
            0,
            0,
            crate::clock::qpc().saturating_sub(begin).max(0) as u64,
        ]
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        self.outcomes
    }
    fn observed_outcomes(&self) -> [Outcome; N] {
        let held = self
            .changes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(changes) = held.as_ref() else {
            return [Outcome::Unavailable {
                reason: self.refusal.unwrap_or("market conversion already consumed"),
            }; N];
        };
        let lengths = [
            changes.countries.len(),
            changes.contracts.len(),
            changes.agreements.len(),
        ];
        let mut outcomes = [Outcome::Rows { len: 0 }; N];
        for index in 0..3 {
            outcomes[index] = changes.refusals[index].map_or(
                Outcome::Rows {
                    len: lengths[index],
                },
                |reason| Outcome::Unavailable { reason },
            );
        }
        outcomes[3] = self.event_refusal.map_or(
            Outcome::Rows {
                len: changes.events.len(),
            },
            |reason| Outcome::Unavailable { reason },
        );
        outcomes
    }
    pub fn table_inputs(&self, projection: Option<&mut Projection<'_>>) -> [TableInput; N] {
        let changes = self
            .changes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let Some(changes) = changes else {
            let state = self.refusal.unwrap_or("market conversion already consumed");
            let events = self.event_refusal.unwrap_or("market events not supplied");
            return std::array::from_fn(|index| {
                unavailable(if index == 3 { events } else { state }).into()
            });
        };
        let [countries, _] = changes.owners;
        let first = |rows, owners, refusal| match refusal {
            Some(reason) => unavailable(reason).into(),
            None => match projection.as_deref() {
                Some(projection) => {
                    projection.certified_owners(rows, owners, changes.countries_full)
                }
                None if changes.countries_full => {
                    TableInput::SharedComplete(std::sync::Arc::new(rows))
                }
                None => unavailable("market conversion has no baseline projection").into(),
            },
        };
        let country = first(
            TableRows::CountryMarket(changes.countries),
            countries,
            changes.refusals[0],
        );
        let contracts = match changes.refusals[1] {
            Some(reason) => unavailable(reason).into(),
            None => match projection.as_deref() {
                Some(projection) => projection.certified_keys(
                    TableRows::MarketContractTerms(changes.contracts),
                    changes.contract_keys,
                    changes.full,
                ),
                None if changes.full => TableInput::SharedComplete(std::sync::Arc::new(
                    TableRows::MarketContractTerms(changes.contracts),
                )),
                None => unavailable("market conversion has no baseline projection").into(),
            },
        };
        let agreements = match changes.refusals[2] {
            Some(reason) => unavailable(reason).into(),
            None => match projection.as_deref() {
                Some(projection) => projection.certified_keys(
                    TableRows::LendLeaseAgreements(changes.agreements),
                    changes.agreement_keys,
                    changes.full,
                ),
                None if changes.full => TableInput::SharedComplete(std::sync::Arc::new(
                    TableRows::LendLeaseAgreements(changes.agreements),
                )),
                None => unavailable("market conversion has no baseline projection").into(),
            },
        };
        let events = match self.event_refusal {
            Some(reason) => unavailable(reason),
            None => TableView::Complete(TableRows::MarketEvents(changes.events)),
        };
        [country, contracts, agreements, events.into()]
    }
    pub fn tables(&self) -> [TableView; N] {
        std::array::from_fn(|_| unavailable("market tables require certified owner conversion"))
    }
}
