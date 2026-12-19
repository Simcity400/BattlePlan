mod actions;
pub(in crate::native) use actions::LeaseAction;

use super::{
    Array, CONTRACT, Game, MANAGER, Result, Rva, Snapshot, TableId, TableRows, contracts, ledger,
};
use crate::native::game::equipment::visit_entries;
use engine_production::{cpurchase_contract as contract, market_contract_manager as manager};
use replay_data::{
    economy::market_events::{
        AMENDMENT, CONTRACT_CREATED, CONTRACT_DELIVERED, CONTRACT_PAYMENT, CONTRACT_REMOVED,
        DELIVERED, FUEL, LOST, REMOVED, REQUEST_CREATED, REQUEST_TERMS, SCHEDULE, contract_total,
        fuel, increments,
    },
    rows::{LendLeaseAgreementRow, MarketEventRow, MarketPool, SharedMarketPool},
};
use std::collections::BTreeMap;

const REQUEST_TYPE: u32 = 82;
const COUNTERS: usize = 0x790;
const COUNTER_LIST: usize = 8;
const COUNTER_STRIDE: usize = 16;
const COUNTER_TYPE: usize = 8;
const LAST_ISSUED: usize = 12;
const ALLOCATOR: Rva = Rva(0x43a74c0);
const COUNTER: Rva = Rva(0x43a7448);
const COST_VALID: usize = 0xe0;
const TOTAL_COST: usize = 0xf0;

#[derive(PartialEq, Eq)]
struct Holder {
    seller: u32,
    buyer: u32,
    equipment: SharedMarketPool,
}

impl Holder {
    fn read(game: &Game, pointer: usize) -> Result<Self> {
        Ok(Self {
            seller: game.field(pointer, contract::SELLER)?,
            buyer: game.field(pointer, contract::BUYER)?,
            equipment: game.market_pool(pointer + ledger::DRAFT + ledger::DRAFT_EQUIPMENT)?,
        })
    }

    fn event(&self, id: u64, kind: u8, hour: i32) -> MarketEventRow {
        MarketEventRow {
            agreement: id,
            country: self.seller,
            receiver: self.buyer,
            kind,
            hour,
            ..Default::default()
        }
    }
}

#[derive(Default)]
struct Book {
    contracts: u32,
    requests: u32,
    holders: BTreeMap<u64, Holder>,
}

impl Book {
    fn read(game: &Game, state: usize, manager: usize) -> Result<Self> {
        let mut book = Self::default();
        let root = state + COUNTERS;
        game.check(root, ALLOCATOR, "native market allocator mismatch")?;
        let counters = game.array(root, COUNTER_LIST, COUNTER_STRIDE)?;
        visit_entries::<COUNTER_STRIDE>(game, counters, |_, row| {
            if row.pointer(0)? != game.site(COUNTER)? {
                return Err("native market allocation counter mismatch");
            }
            match row.field::<u32>(COUNTER_TYPE)? {
                contract::TYPE => book.contracts = row.field(LAST_ISSUED)?,
                REQUEST_TYPE => book.requests = row.field(LAST_ISSUED)?,
                _ => {}
            }
            Ok(())
        })?;
        for pointer in game.pointers(manager, manager::OWNED_CONTRACTS)? {
            let id = game.reference(pointer, CONTRACT, contract::TYPE)?;
            book.add(id, Holder::read(game, pointer)?)?;
        }
        let pending = game.array(manager, contracts::PENDING, manager::COUNTRY_VECTOR_STRIDE)?;
        visit_entries::<{ manager::COUNTRY_VECTOR_STRIDE }>(game, pending, |_, list| {
            let requests = Array::from_header(list.field(0)?, 8)
                .ok_or("invalid native purchase request list")?;
            for pointer in game.read_slots(requests)? {
                let id = game.reference(pointer, contracts::REQUEST, REQUEST_TYPE)?;
                book.add(id, Holder::read(game, pointer)?)?;
            }
            Ok(())
        })?;
        Ok(book)
    }

    fn add(&mut self, id: u64, holder: Holder) -> Result<()> {
        let last = if id as u32 == contract::TYPE {
            self.contracts
        } else {
            self.requests
        };
        if id == 0 || id >> 32 > u64::from(last) || self.holders.insert(id, holder).is_some() {
            return Err("duplicate or unallocated native market identity");
        }
        Ok(())
    }

    fn changes(&self, next: &Self, hour: i32, rows: &mut Vec<MarketEventRow>) -> Result<()> {
        let mut contracts = self.contracts;
        let mut requests = self.requests;
        let mut created = Vec::new();
        let mut removed = None;
        for (&id, holder) in &next.holders {
            if let Some(old) = self.holders.get(&id) {
                if old != holder {
                    return Err("native market terms changed for a retained identity");
                }
                continue;
            }
            let counter = if id as u32 == contract::TYPE {
                &mut contracts
            } else {
                &mut requests
            };
            if counter.checked_add(1) != Some((id >> 32) as u32) {
                return Err("native market creation order unavailable");
            }
            created.push((id, holder));
            *counter += 1;
        }
        if (contracts, requests) != (next.contracts, next.requests) {
            return Err("native market allocation missing from the observed interval");
        }
        if contracts != self.contracts && requests != self.requests {
            return Err("native market creation order unavailable");
        }
        for (&id, holder) in &self.holders {
            if !next.holders.contains_key(&id) && removed.replace((id, holder)).is_some() {
                return Err("native market removal order unavailable");
            }
        }
        if let Some((id, holder)) = removed {
            if let Some(&(new_id, terms)) = created.first() {
                let accepted = created.len() == 1
                    && id as u32 == REQUEST_TYPE
                    && new_id as u32 == contract::TYPE
                    && holder == terms;
                if !accepted {
                    return Err("ambiguous native market replacement");
                }
            }
            let mut event = holder.event(id, CONTRACT_REMOVED, hour);
            event.flags = u8::from(id as u32 == contract::TYPE);
            if id as u32 == REQUEST_TYPE {
                for (ordinal, item) in holder.equipment.items.iter().enumerate() {
                    rows.push(MarketEventRow {
                        kind: REQUEST_TERMS,
                        ordinal: ordinal as u32,
                        variant: item.variant,
                        amount_raw: item.amount_raw,
                        ..event
                    });
                }
            }
            rows.push(event);
        }
        for (id, holder) in created {
            let kind = if id as u32 == contract::TYPE {
                CONTRACT_CREATED
            } else {
                REQUEST_CREATED
            };
            rows.push(holder.event(id, kind, hour));
        }
        Ok(())
    }
}

pub(in crate::native) struct Tick {
    hour: i32,
    book: Book,
    returned: bool,
    post: Option<actions::PostTick>,
}

impl Tick {
    pub(in crate::native) fn read(game: &Game, state: usize, hour: i32) -> Result<Box<Self>> {
        let book = Book::read(game, state, game.pointer(state, MANAGER)?)?;
        Ok(Box::new(Self {
            hour,
            book,
            returned: false,
            post: None,
        }))
    }
}

type Agreements = BTreeMap<u64, LendLeaseAgreementRow>;

pub(in crate::native) struct Census {
    book: Book,
    leases: Agreements,
    shared: Option<u32>,
}

impl Census {
    pub(super) fn read(game: &Game, state: usize, snapshot: &Snapshot) -> Result<Self> {
        let mut book = Book::read(game, state, game.pointer(state, MANAGER)?)?;
        let mut leases = None;
        let mut terms = None;
        for table in &snapshot.tables {
            match table {
                TableRows::LendLeaseAgreements(rows) => leases = Some(rows),
                TableRows::MarketContractTerms(rows) => terms = Some(rows),
                _ => {}
            }
        }
        let terms = terms.ok_or("native market terms unavailable")?;
        if terms.len() != book.holders.len() {
            return Err("native market ownership list incomplete");
        }
        for row in terms {
            let holder = book
                .holders
                .get_mut(&row.id)
                .ok_or("native market identity changed")?;
            if holder.seller != row.country
                || holder.buyer != row.buyer
                || holder.equipment != row.equipment
            {
                return Err("native market terms changed during observation");
            }
            holder.equipment = row.equipment.clone();
        }
        let mut agreements = BTreeMap::new();
        for row in leases.ok_or("native lend-lease roster unavailable")? {
            if agreements.insert(row.id, row.clone()).is_some() {
                return Err("duplicate native lend-lease holder");
            }
        }
        Ok(Self {
            book,
            leases: agreements,
            shared: None,
        })
    }

    fn check_allocations(&self, next: &Self, allocations: &[(u32, Rva)]) -> Result<()> {
        let (Some(before), Some(after)) = (self.shared, next.shared) else {
            return Err("native lend-lease allocation counter unavailable");
        };
        if before.checked_add(allocations.len() as u32) != Some(after) {
            return Err("native shared allocations may hide a lend-lease exchange");
        }
        for &(serial, class) in allocations {
            if class == super::LEND_LEASE {
                let id = (u64::from(serial) << 32)
                    | u64::from(engine_native::creference_registry::MID_TYPE_LIMIT);
                if !next.leases.contains_key(&id) {
                    return Err("unobserved native lend-lease creation");
                }
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub(in crate::native) struct Batch {
    book: Option<Book>,
    pending: Option<(usize, u64, MarketPool)>,
    payments: Vec<MarketEventRow>,
    failure: Option<&'static str>,
}

#[cfg(target_arch = "x86_64")]
impl Batch {
    pub(in crate::native) fn begin(
        &mut self,
        game: &Game,
        state: usize,
        regs: &libc::user_regs_struct,
    ) {
        let manager = regs.rdi as usize;
        if game.pointer(state, MANAGER) != Ok(manager) || self.book.is_some() {
            self.failure = Some("native daily market manager mismatch");
            return;
        }
        match Book::read(game, state, manager) {
            Ok(book) => self.book = Some(book),
            Err(reason) => self.failure = Some(reason),
        }
    }

    fn total(&self, game: &Game, pointer: usize) -> Result<(u64, &Holder, MarketPool)> {
        let id = game.reference(pointer, CONTRACT, contract::TYPE)?;
        let holder = self
            .book
            .as_ref()
            .and_then(|book| book.holders.get(&id))
            .ok_or("native delivery contract missing from market pass")?;
        let draft = pointer + ledger::DRAFT;
        if game.field::<u8>(draft, COST_VALID)? != 1 {
            return Err("native market contract cost unavailable");
        }
        let cost = game.field(draft, TOTAL_COST)?;
        let progress = game.field(pointer, contracts::EQUIPMENT_PROGRESS)?;
        let completed = game.field(pointer, contracts::COMPLETED)?;
        Ok((
            id,
            holder,
            contract_total(&holder.equipment, progress, completed, cost),
        ))
    }

    pub(in crate::native) fn delivery(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        let pointer = regs.rdi as usize;
        if self.pending.is_some() {
            self.failure = Some("native market delivery missing its payment");
            return;
        }
        match self.total(game, pointer) {
            Ok((id, _, delivered)) => self.pending = Some((pointer, id, delivered)),
            Err(reason) => self.failure = Some(reason),
        }
    }

    pub(in crate::native) fn payment(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        let Some((pointer, id, before)) = self.pending.take() else {
            self.failure = Some("native market payment without delivery");
            return;
        };
        if pointer + contract::SELLER != regs.r13 as usize {
            self.failure = Some("native market payment contract mismatch");
            return;
        }
        match self.total(game, pointer) {
            Ok((after_id, holder, after)) if after_id == id => {
                let event = holder.event(id, CONTRACT_PAYMENT, 0);
                self.payments.push(MarketEventRow {
                    amount_raw: regs.rsi as i64,
                    ..event
                });
                increments(
                    &before,
                    &after,
                    event,
                    CONTRACT_DELIVERED,
                    &mut self.payments,
                );
            }
            Ok(_) => self.failure = Some("native market payment identity changed"),
            Err(reason) => self.failure = Some(reason),
        }
    }
}

pub(in crate::native) struct LeaseFuel {
    agreement: u64,
    sent: i64,
    sunk: i64,
}

impl LeaseFuel {
    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn read(game: &Game, regs: &libc::user_regs_struct) -> Result<Self> {
        let exchange = regs.r15 as usize;
        game.check(
            exchange,
            super::LEND_LEASE,
            "native fuel exchange type mismatch",
        )?;
        Ok(Self {
            agreement: game.field(exchange, engine_resources::clend_lease_exchange::HANDLE)?,
            sent: game.field(exchange, super::leases::LAST_FUEL_DELIVERED)?,
            sunk: regs.rax as i64,
        })
    }
}

fn lease_event(row: &LendLeaseAgreementRow, hour: i32, kind: u8) -> MarketEventRow {
    MarketEventRow {
        agreement: row.id,
        country: row.country,
        receiver: row.receiver,
        hour,
        kind,
        ..Default::default()
    }
}

fn lease_updates(
    previous: &Census,
    current: &Census,
    hour: i32,
    deliveries: Vec<LeaseFuel>,
    rows: &mut Vec<MarketEventRow>,
) -> Result<()> {
    if previous.leases.len() != current.leases.len() {
        return Err("native lend-lease removal unobserved");
    }
    let mut fuel_receipts = BTreeMap::new();
    for delivery in deliveries {
        let lease = current
            .leases
            .get(&delivery.agreement)
            .ok_or("native fuel exchange disappeared")?;
        let event = lease_event(lease, hour, FUEL);
        if delivery.sent != 0 {
            rows.push(fuel(event, delivery.sent, false));
        }
        if delivery.sunk != 0 {
            rows.push(fuel(event, delivery.sunk, true));
        }
        if fuel_receipts
            .insert(delivery.agreement, (delivery.sent, delivery.sunk))
            .is_some()
        {
            return Err("duplicate native lend-lease fuel update");
        }
    }
    for (id, lease) in &current.leases {
        let before = previous
            .leases
            .get(id)
            .ok_or("native lend-lease handover unobserved")?;
        if lease.country != before.country
            || lease.receiver != before.receiver
            || lease.active_since != before.active_since
            || lease.active_since >= hour
            || lease.monthly != before.monthly
            || lease.percentage != before.percentage
            || lease.fuel_daily_raw != before.fuel_daily_raw
            || lease.fuel_percentage_raw != before.fuel_percentage_raw
        {
            return Err("native lend-lease amendment not continuously observed");
        }
        let (sent, sunk) = fuel_receipts.get(id).copied().unwrap_or_default();
        if before.fuel_sent_raw.wrapping_add(sent) != lease.fuel_sent_raw
            || before.fuel_sunk_raw.wrapping_add(sunk) != lease.fuel_sunk_raw
        {
            return Err("native lend-lease fuel totals differ from observed writes");
        }
        let event = lease_event(lease, hour, DELIVERED);
        increments(&before.delivered, &lease.delivered, event, DELIVERED, rows);
        increments(&before.sunk, &lease.sunk, event, LOST, rows);
    }
    Ok(())
}

#[derive(Default)]
pub(in crate::native) struct Output {
    previous: Option<Census>,
    actions: Vec<MarketEventRow>,
    revisions: BTreeMap<u64, u64>,
    fuel: Vec<LeaseFuel>,
    tick: Option<Result<Box<Tick>>>,
    batch: Option<Batch>,
    failure: Option<&'static str>,
    sequence: u64,
}

impl Output {
    pub(in crate::native) fn tick(&mut self, tick: Result<Box<Tick>>) {
        if self.tick.replace(tick).is_some() {
            self.failure.get_or_insert("duplicate native market tick");
        }
    }

    pub(in crate::native) fn boundary(&mut self, hour: i32) {
        if let Some(Ok(tick)) = &mut self.tick {
            tick.returned = tick.hour.checked_add(1) == Some(hour);
        }
    }

    pub(in crate::native) fn observe(&mut self, batch: Batch) {
        if self.batch.replace(batch).is_some() {
            self.failure
                .get_or_insert("duplicate native daily market pass");
        }
    }

    pub(in crate::native) fn interrupt(&mut self) {
        self.failure
            .get_or_insert("native market observation interrupted");
    }

    pub(in crate::native) fn fuel(&mut self, result: Result<LeaseFuel>) {
        match result {
            Ok(delivery) => self.fuel.push(delivery),
            Err(reason) => {
                self.failure.get_or_insert(reason);
            }
        }
    }

    fn interval(
        previous: &Census,
        current: &Census,
        tick: Tick,
        batch: Option<Batch>,
        fuel: Vec<LeaseFuel>,
        hour: i32,
        mut rows: Vec<MarketEventRow>,
    ) -> Result<Vec<MarketEventRow>> {
        if tick.hour.checked_add(1) != Some(hour) {
            return Err("native market dispatch belongs to another hour");
        }
        if rows.iter().any(|row| row.hour != tick.hour) {
            return Err("native diplomatic market command belongs to another interval");
        }
        let end = tick.post.as_ref().map_or(current, |post| &post.before);
        previous.book.changes(&tick.book, tick.hour, &mut rows)?;
        lease_updates(previous, end, hour, fuel, &mut rows)?;
        if hour.rem_euclid(24) == 0 {
            let batch = batch.ok_or("native daily market pass not observed")?;
            if let Some(reason) = batch.failure {
                return Err(reason);
            }
            if batch.pending.is_some() {
                return Err("native market payment not observed");
            }
            let book = batch.book.ok_or("native daily market roster unavailable")?;
            tick.book.changes(&book, hour, &mut rows)?;
            rows.extend(
                batch
                    .payments
                    .into_iter()
                    .map(|event| MarketEventRow { hour, ..event }),
            );
            book.changes(&end.book, hour, &mut rows)?;
        } else if batch.is_some() {
            return Err("unexpected native daily market update");
        } else {
            tick.book.changes(&end.book, hour, &mut rows)?;
        }
        if let Some(post) = tick.post {
            rows.extend(post.rows);
            post.after.between_commands(current, hour, &mut rows)?;
        }
        Ok(rows)
    }

    fn publish(
        &mut self,
        mut rows: Vec<MarketEventRow>,
        snapshot: &mut Snapshot,
    ) -> Result<TableRows> {
        let mut occurrence = self.sequence;
        let mut previous = None;
        self.sequence
            .checked_add(rows.len() as u64)
            .ok_or("native market output identity exhausted")?;
        for event in &mut rows {
            event.id = self.sequence;
            let continuation = previous.is_some_and(|(kind, id)| {
                event.agreement == id
                    && matches!(
                        (kind, event.kind),
                        (CONTRACT_DELIVERED, CONTRACT_DELIVERED)
                            | (REQUEST_TERMS, REQUEST_TERMS | CONTRACT_REMOVED)
                            | (DELIVERED | LOST, DELIVERED | LOST)
                            | (AMENDMENT | SCHEDULE, SCHEDULE)
                    )
            });
            previous = Some((event.kind, event.agreement));
            if !continuation {
                occurrence = self.sequence;
            }
            event.occurrence = occurrence;
            self.sequence += 1;
            if event.kind == AMENDMENT {
                self.revisions.insert(event.agreement, occurrence + 1);
            } else if event.kind == REMOVED {
                self.revisions.remove(&event.agreement);
            }
        }
        for table in &mut snapshot.tables {
            if let TableRows::LendLeaseAgreements(agreements) = table {
                for agreement in agreements {
                    agreement.revision = self
                        .revisions
                        .get(&agreement.id)
                        .copied()
                        .unwrap_or_default();
                }
            }
        }
        Ok(TableRows::MarketEvents(rows))
    }

    pub(in crate::native) fn assemble(
        &mut self,
        snapshot: &mut Snapshot,
        hour: i32,
        continuous: bool,
    ) {
        let previous = self.previous.take();
        let tick = self.tick.take();
        let batch = self.batch.take();
        let actions = std::mem::take(&mut self.actions);
        let fuel = std::mem::take(&mut self.fuel);
        let failure = self.failure.take();
        let result = (|| {
            let mut current = snapshot
                .market
                .take()
                .ok_or("native market census missing")??;
            current.shared = snapshot.tables.iter().find_map(|table| match table {
                TableRows::Clock(rows) => rows.first()?.debug_current_ref_id,
                _ => None,
            });
            let result = match (previous, failure) {
                (_, Some(reason)) => Err(reason),
                (Some(previous), None) if continuous => previous
                    .check_allocations(&current, &snapshot.shared_allocations)
                    .and_then(|()| {
                        let tick = tick.ok_or("native market tick not observed")??;
                        Self::interval(&previous, &current, *tick, batch, fuel, hour, actions)
                    }),
                _ => Err(replay_data::events::PARTIAL_INTERVAL),
            };
            self.previous = Some(current);
            self.publish(result?, snapshot)
        })();
        if result.is_err() {
            self.revisions.clear();
        }
        snapshot.record(TableId::MarketEvents, result);
    }
}
