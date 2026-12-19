use super::{
    AMENDMENT, Agreements, Book, Census, Game, LendLeaseAgreementRow, MANAGER, MarketEventRow,
    Output, REMOVED, Result, SCHEDULE, lease_event,
};
use crate::native::game::COUNTRY;
use engine_native::{ccountry, cgame_state};
use engine_native_memory::country_identity::Country;

struct Roster {
    leases: Agreements,
    book: Book,
}

impl Roster {
    fn read(game: &Game, state: usize) -> Result<Self> {
        let links = game.array(state, cgame_state::COUNTRY_LINKS, 4)?;
        let slots = game.slots(state, cgame_state::COUNTRIES)?;
        let mut countries = Vec::new();
        for (slot, &pointer) in slots.iter().enumerate().skip(1) {
            let canonical_slot = slot as u32;
            if pointer == 0 || game.market_slot(links, canonical_slot)? != canonical_slot {
                continue;
            }
            game.check(pointer, COUNTRY, "native market command country mismatch")?;
            let id = game.field(pointer, ccountry::ID)?;
            if game.market_slot(links, id)? != canonical_slot {
                return Err("native market command country alias mismatch");
            }
            countries.push(Country {
                pointer,
                canonical_slot,
                id,
            });
        }
        let mut leases = Agreements::new();
        for (_, row) in game.lease_agreements(&countries, links)? {
            if leases.insert(row.id, row).is_some() {
                return Err("duplicate native lease at command boundary");
            }
        }
        let book = Book::read(game, state, game.pointer(state, MANAGER)?)?;
        Ok(Self { leases, book })
    }
}

pub(in crate::native) struct LeaseAction {
    state: usize,
    hour: i32,
    before: Roster,
    after: Option<Roster>,
}

impl LeaseAction {
    pub(in crate::native) fn read(
        game: &Game,
        state: usize,
        name: &str,
        hour: i32,
    ) -> Option<Result<Box<Self>>> {
        if !matches!(
            name,
            "CDiplomaticActionCommand"
                | "CIncomingDiplomaticActionActingCommand"
                | "CAmendIncomingLendLeaseActionCommand"
        ) {
            return None;
        }
        Some(Roster::read(game, state).map(|before| {
            Box::new(Self {
                state,
                hour,
                before,
                after: None,
            })
        }))
    }

    pub(in crate::native) fn finish(mut self: Box<Self>, game: &Game) -> Result<Box<Self>> {
        self.after = Some(Roster::read(game, self.state)?);
        Ok(self)
    }

    fn apply(self, previous: &mut Census, rows: &mut Vec<MarketEventRow>) -> Result<()> {
        let after = self.after.ok_or("missing native market command return")?;
        if self.before.leases != previous.leases {
            return Err("native lend-lease changes before diplomatic command");
        }
        previous.book.changes(&self.before.book, self.hour, rows)?;
        self.before.book.changes(&after.book, self.hour, rows)?;
        let mut change = None;
        for (&id, lease) in &after.leases {
            if let Some(old) = previous.leases.get(&id) {
                if old == lease {
                    if old.active_since == self.hour {
                        return Err("indistinguishable same-hour native lease amendment");
                    }
                    continue;
                }
                if old.country != lease.country || old.receiver != lease.receiver {
                    return Err("native lease identity changed within a command");
                }
            }
            if change.replace((lease, AMENDMENT)).is_some() {
                return Err("multiple native lease updates in one command");
            }
        }
        for (&id, lease) in &previous.leases {
            if !after.leases.contains_key(&id) && change.replace((lease, REMOVED)).is_some() {
                return Err("ambiguous native lease termination");
            }
        }
        if let Some((lease, kind)) = change {
            if kind == REMOVED {
                rows.push(lease_event(lease, self.hour, REMOVED));
            } else {
                amendment(lease, self.hour, rows)?;
            }
        }
        previous.leases = after.leases;
        previous.book = after.book;
        Ok(())
    }
}

fn amendment(
    lease: &LendLeaseAgreementRow,
    hour: i32,
    rows: &mut Vec<MarketEventRow>,
) -> Result<()> {
    if lease.active_since != hour
        || lease.last_delivery != hour
        || lease.fuel_sent_raw != 0
        || !lease.delivered.items.is_empty()
        || !lease.sunk.items.is_empty()
    {
        return Err("native lease schedule was not observed at replacement");
    }
    let pools = [&lease.monthly, &lease.percentage, &lease.once];
    let count: usize = pools.iter().map(|pool| pool.items.len()).sum();
    let mut event = lease_event(lease, hour, AMENDMENT);
    event.date = lease.active_since;
    rows.push(MarketEventRow {
        flags: u8::from(lease.monthly.allow_zero)
            | u8::from(lease.percentage.allow_zero) << 1
            | u8::from(lease.once.allow_zero) << 2,
        ordinal: count
            .try_into()
            .map_err(|_| "native lease schedule count overflow")?,
        amount_raw: lease.fuel_daily_raw,
        auxiliary_raw: lease.fuel_percentage_raw,
        ..event
    });
    for (mode, pool) in pools.into_iter().enumerate() {
        for (ordinal, item) in pool.items.iter().enumerate() {
            rows.push(MarketEventRow {
                kind: SCHEDULE,
                mode: mode as u8,
                ordinal: ordinal as u32,
                variant: item.variant,
                amount_raw: item.amount_raw,
                ..event
            });
        }
    }
    Ok(())
}

impl Output {
    pub(in crate::native) fn action(&mut self, action: Result<Box<LeaseAction>>) {
        if self.failure.is_some() {
            return;
        }
        let Some(previous) = self.previous.as_mut() else {
            return;
        };
        if self.tick.is_some() {
            self.failure = Some("native diplomatic command overlapped the hourly update");
        } else if let Err(reason) =
            action.and_then(|action| action.apply(previous, &mut self.actions))
        {
            self.failure = Some(reason);
        }
    }
}
