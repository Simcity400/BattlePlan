use super::{
    AMENDMENT, Agreements, Book, Census, Game, LendLeaseAgreementRow, MANAGER, MarketEventRow,
    Output, REMOVED, Result, SCHEDULE, lease_event,
};
use crate::native::game::COUNTRY;
use engine_native::{ccountry, cgame_state};
use engine_native_memory::country_identity::Country;

impl Census {
    fn at_command(game: &Game, state: usize) -> Result<Self> {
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

    pub(super) fn between_commands(
        &self,
        next: &Self,
        hour: i32,
        rows: &mut Vec<MarketEventRow>,
    ) -> Result<()> {
        if self.leases != next.leases {
            return Err("native lend-lease changes outside diplomatic command");
        }
        self.book.changes(&next.book, hour, rows)
    }
}

pub(super) struct PostTick {
    pub(super) before: Census,
    pub(super) after: Census,
    pub(super) rows: Vec<MarketEventRow>,
}

pub(in crate::native) struct LeaseAction {
    state: usize,
    hour: i32,
    before: Census,
    after: Option<Census>,
    created: Option<Result<u64>>,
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
        Some(Census::at_command(game, state).map(|before| {
            Box::new(Self {
                state,
                hour,
                before,
                after: None,
                created: None,
            })
        }))
    }

    pub(in crate::native) fn created(&mut self, game: &Game, exchange: usize) {
        self.created = Some(if self.created.is_some() {
            Err("multiple native lease creations in one command")
        } else {
            game.reference(
                exchange,
                super::super::LEND_LEASE,
                engine_native::creference_registry::MID_TYPE_LIMIT,
            )
        });
    }

    pub(in crate::native) fn finish(mut self: Box<Self>, game: &Game) -> Result<Box<Self>> {
        let after = Census::at_command(game, self.state)?;
        let created = self.created.transpose()?;
        let new = after
            .leases
            .keys()
            .filter(|id| !self.before.leases.contains_key(id));
        if !new.copied().eq(created) {
            return Err("native lend-lease creation differs from the observed command");
        }
        self.after = Some(after);
        Ok(self)
    }

    fn apply(self, previous: &mut Census, rows: &mut Vec<MarketEventRow>) -> Result<()> {
        previous.between_commands(&self.before, self.hour, rows)?;
        let (_, after) = self.changes(rows)?;
        previous.leases = after.leases;
        previous.book = after.book;
        Ok(())
    }

    fn changes(self, rows: &mut Vec<MarketEventRow>) -> Result<(Census, Census)> {
        let after = self.after.ok_or("missing native market command return")?;
        self.before.book.changes(&after.book, self.hour, rows)?;
        let mut change = None;
        for (&id, lease) in &after.leases {
            if let Some(old) = self.before.leases.get(&id) {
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
        for (&id, lease) in &self.before.leases {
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
        Ok((self.before, after))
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
        self.failure = action
            .and_then(|action| {
                let Some(tick) = &mut self.tick else {
                    return action.apply(previous, &mut self.actions);
                };
                let tick = tick.as_mut().map_err(|reason| *reason)?;
                if !tick.returned || tick.hour.checked_add(1) != Some(action.hour) {
                    return Err("native diplomatic command overlapped the hourly update");
                }
                if let Some(post) = &mut tick.post {
                    return action.apply(&mut post.after, &mut post.rows);
                }
                let mut rows = Vec::new();
                let (before, after) = action.changes(&mut rows)?;
                tick.post = Some(PostTick {
                    before,
                    after,
                    rows,
                });
                Ok(())
            })
            .err();
    }
}
