pub use crate::peace_settlements::Capacities;
use crate::peace_settlements::Storage;
use engine_native_memory::walk::Outcome;
use replay_data::{rows, rows::TableId, rows::TableRows};
use replay_frame::frame::TableView;
pub const N: usize = 1;
pub const TABLES: [TableId; N] = [TableId::PeaceSettlements];
pub struct Captured {
    storage: Storage,
    drained: Result<u64, &'static str>,
}
impl Captured {
    pub fn vacant() -> Self {
        Self::with_capacities(&Capacities {
            events: 0,
            countries: 0,
            actions: 0,
            transfers: 0,
            name_bytes: 0,
        })
    }
    pub fn fail(&mut self, reason: &'static str) {
        self.storage.used = [0; 7];
        self.drained = Err(reason);
    }
    pub fn with_capacities(capacity: &Capacities) -> Self {
        Self {
            storage: Storage::with_capacities(*capacity),
            drained: Err("peace finalizer log not drained"),
        }
    }
    pub fn reset(&mut self) {
        self.storage.used = [0; 7];
        self.drained = Err("peace finalizer log not drained");
    }
    pub fn allocated_bytes(&self) -> usize {
        self.storage.allocated_bytes()
    }
    pub fn grow(&mut self, capacity: &mut Capacities) {
        let current = self.storage.capacity();
        let omitted = usize::try_from(self.omitted()).unwrap_or(usize::MAX);
        if omitted != 0 {
            *capacity = capacity.merge(Capacities {
                events: current.events.saturating_add(omitted),
                countries: current.countries.saturating_add(omitted),
                actions: current.actions.saturating_add(omitted),
                transfers: current.transfers.saturating_add(omitted),
                name_bytes: current.name_bytes.saturating_add(
                    self.storage.events[..self.storage.used[0]]
                        .iter()
                        .fold(0_usize, |total, event| {
                            total.saturating_add(event.snapshot.required_name_bytes)
                        }),
                ),
            });
        }
        if !self.storage.capacity().contains(*capacity)
            && let Some(storage) = Storage::new(*capacity)
        {
            self.storage = storage;
        }
    }
    pub fn drain(&mut self, continuous: bool) {
        self.drained = crate::peace_settlements::drain(&mut self.storage, continuous);
    }
    pub fn capture_bids(
        &mut self,
        memory: &impl engine_native_memory::Memory,
        base: usize,
        state: usize,
        hour: i32,
    ) {
        self.reset();
        let attempt = (|| {
            let array = state
                .checked_add(engine_native::cgame_state::PEACE_CONFERENCES_DATA)
                .and_then(|at| engine_native_memory::cpdx_array::Array::read(memory, at, 8))
                .ok_or("peace bid roster unreadable or invalid")?;
            if self.storage.events.len() < array.count as usize {
                engine_allocation::resize_default(&mut self.storage.events, array.count as usize)
                    .map_err(|_| "peace bid event allocation failed")?;
            }
            for index in 0..array.count {
                let pointer = array
                    .element(index, 8)
                    .and_then(|at| engine_native_memory::read::<u64>(memory, at))
                    .ok_or("peace bid roster pointer unreadable")?
                    as usize;
                self.storage
                    .observe_bids(memory, base, pointer, hour, index as u64);
            }
            Ok(0)
        })();
        self.drained = attempt;
    }
    fn omitted(&self) -> u64 {
        self.storage.events[..self.storage.used[0]]
            .iter()
            .fold(self.drained.unwrap_or(0), |n, e| {
                n.saturating_add(e.snapshot.omitted as u64)
            })
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        [match self.drained {
            Err(reason) => Outcome::Unavailable { reason },
            Ok(_) if self.omitted() != 0 => Outcome::Truncated {
                len: self.storage.used[0],
                unread_rows: self.omitted().min(u32::MAX as u64) as u32,
            },
            Ok(_) => Outcome::Rows {
                len: self.storage.used[0],
            },
        }]
    }
    pub fn tables(&self) -> [TableView; N] {
        if let Err(reason) = self.drained {
            return [TableView::Unavailable {
                reason: engine_allocation::string(reason).unwrap_or_default(),
            }];
        }
        let events = engine_allocation::owned_vec(self.convert());
        let rows = TableRows::PeaceSettlements(events);
        [if self.omitted() == 0 {
            TableView::Complete(rows)
        } else {
            TableView::Truncated {
                rows,
                missing: self.omitted().min(u32::MAX as u64) as u32,
            }
        }]
    }
    fn convert(&self) -> std::io::Result<Vec<rows::PeaceSettlementRow>> {
        use engine_allocation::{copy_vec, map_slice, vec};
        let storage = &self.storage;
        let mut events = vec(storage.used[0])?;
        for e in &storage.events[..storage.used[0]] {
            let s = e.snapshot;
            let mut actions = vec(s.actions)?;
            for a in &storage.actions[e.actions..e.actions + s.actions] {
                let o = a.operands;
                actions.push(rows::SettledPeaceAction {
                    country: a.country,
                    turn: a.turn,
                    ordinal: a.ordinal,
                    token: o.token,
                    taker: o.taker,
                    giver: o.giver,
                    negotiator: o.negotiator,
                    status: o.status,
                    cost: o.cost,
                    form: o.form as u8,
                    state: o.state,
                    flags: o.flags,
                    country_operand: o.country_operand,
                    puppet_auxiliary: o.puppet_auxiliary,
                    ship: o.ship,
                    ratio: o.ratio,
                    cached_name: Some(if a.name_len <= a.name_inline.len() {
                        copy_vec(&a.name_inline[..a.name_len])?
                    } else {
                        let start = e.name_bytes + a.name_start;
                        copy_vec(&storage.name_bytes[start..start + a.name_len])?
                    }),
                    name_key: o
                        .name_key
                        .map(|key| {
                            copy_vec(&key[..key.iter().position(|b| *b == 0).unwrap_or(key.len())])
                        })
                        .transpose()?,
                });
            }
            events.push(rows::PeaceSettlementRow {
                sequence: e.sequence,
                conference: s.id,
                hour: e.hour,
                winners: copy_vec(&storage.winners[e.winners..e.winners + s.winners])?,
                losers: copy_vec(&storage.losers[e.losers..e.losers + s.losers])?,
                actions,
                transfers: map_slice(
                    &storage.transfers[e.transfers..e.transfers + s.transfers],
                    |t| rows::SettledPeaceTransfer {
                        state: t.state,
                        taker: t.taker,
                        automatic: t.automatic,
                    },
                )?,
                subjects: map_slice(
                    &storage.subjects[e.subjects..e.subjects + s.subjects],
                    |s| rows::SettledPeaceSubject {
                        overlord: s.overlord,
                        subject: s.subject,
                    },
                )?,
                failure: s
                    .failure
                    .map(|reason| copy_vec(reason.as_bytes()))
                    .transpose()?,
                omitted: s.omitted as u64,
            });
        }
        Ok(events)
    }
}
