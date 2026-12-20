use super::{Army, Cause, Game, Loss, Result};
use crate::native::{
    factories::PRODUCTION_STATUS,
    game::{COUNTRY, COUNTRY_PRODUCTION, feed::World},
};
use engine_events::equipment_destruction as native;
use engine_native::carmy;
use engine_sites::linux::destruction::{ARMY_REQUESTS, REINFORCEMENT_GROUP, UPGRADE_GROUP};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Reserve {
    pub(super) pool: usize,
    pub(super) country: u32,
}

impl Reserve {
    pub(super) fn read(game: &Game, pool: usize) -> Result<Self> {
        let country = native::reserve_owner_with(
            game,
            pool,
            game.image.at(PRODUCTION_STATUS),
            game.image.at(COUNTRY),
            COUNTRY_PRODUCTION,
        )?;
        Ok(Self { pool, country })
    }

    fn for_army(game: &Game, state: usize, army: usize) -> Result<Self> {
        let owner = native::merge_owner(game, army)?;
        let (identity, country) = World::read(game, state)?.country(owner)?;
        let manager = game.pointer(country, COUNTRY_PRODUCTION)?;
        let reserve = Self::read(game, native::reserve_pool(manager)?)?;
        if reserve.country != identity.id {
            return Err("native merge reserve owner mismatch");
        }
        Ok(reserve)
    }

    fn measure(self, game: &Game, selected: &mut Balance, sign: i128) -> Result<()> {
        if Self::read(game, self.pool)? != self {
            return Err("native equipment reserve changed during transfer");
        }
        game.inventory(self.pool, |_, variant, amount| {
            if let Some(balance) = selected.0.get_mut(&variant) {
                *balance += sign * i128::from(amount);
            }
        })
    }
}

#[derive(Default)]
pub(super) struct Balance(BTreeMap<u64, i128>);

impl Balance {
    pub(super) fn division(game: &Game, army: Army) -> Result<Self> {
        let mut balance = Self::default();
        balance.inventory(game, army.pointer + carmy::EQUIPMENT_POOL, 1)?;
        Ok(balance)
    }

    fn inventory(&mut self, game: &Game, pool: usize, sign: i128) -> Result<()> {
        game.inventory(pool, |_, variant, amount| {
            *self.0.entry(variant).or_default() += sign * i128::from(amount);
        })
    }

    pub(super) fn add(&mut self, other: Self) {
        for (variant, amount) in other.0 {
            *self.0.entry(variant).or_default() += amount;
        }
    }

    pub(super) fn emit(self, country: u32, cause: Cause, losses: &mut Vec<Loss>) -> Result<()> {
        for (variant, amount) in self.0 {
            if amount != 0 {
                let amount =
                    i64::try_from(amount).map_err(|_| "native equipment correction overflow")?;
                losses.push(Loss::removal(country, cause, variant, amount));
            }
        }
        Ok(())
    }
}

pub(super) struct Credit {
    army: Army,
    net: Balance,
    pub(super) bookkeeping: bool,
}

impl Credit {
    pub(super) fn balance(self, army: Army) -> Result<Balance> {
        if self.army != army {
            return Err("native transferred equipment source changed");
        }
        Ok(self.net)
    }
}

pub(super) struct Return {
    army: Army,
    reserve: Reserve,
    balance: Balance,
}

impl Return {
    pub(super) fn read(
        game: &Game,
        army: Army,
        manager: usize,
        credits: &HashMap<u64, Credit>,
    ) -> Result<Self> {
        let reserve = Reserve::read(game, native::reserve_pool(manager)?)?;
        let mut balance = Balance::division(game, army)?;
        if credits
            .get(&army.handle)
            .is_some_and(|credit| credit.bookkeeping)
        {
            for quantity in balance.0.values_mut() {
                *quantity = 0;
            }
        }
        reserve.measure(game, &mut balance, 1)?;
        Ok(Self {
            army,
            reserve,
            balance,
        })
    }

    pub(super) fn finish(mut self, game: &Game, credits: &mut HashMap<u64, Credit>) -> Result<()> {
        let army = self.army;
        if Army::handle(game, army.pointer)? != army.handle {
            return Err("native returned army changed during transfer");
        }
        self.reserve.measure(game, &mut self.balance, -1)?;
        if let Some(previous) = credits.remove(&army.handle) {
            self.balance.add(previous.balance(army)?);
        }
        credits.insert(
            army.handle,
            Credit {
                army,
                net: self.balance,
                bookkeeping: true,
            },
        );
        Ok(())
    }
}

struct Destination {
    reserve: Reserve,
    selected: Balance,
}

pub(super) struct Merge {
    survivor: Army,
    country: u32,
    main: Reserve,
    sources: HashMap<u64, Army>,
    net: Balance,
    reserves: HashMap<usize, Destination>,
}

impl Merge {
    pub(super) fn read(
        game: &Game,
        state: usize,
        argument: usize,
        credits: &HashMap<u64, Credit>,
    ) -> Result<Self> {
        let count = native::merge_input_count(game, argument)?;
        let mut armies = engine_allocation::default_vec(count + 1)
            .map_err(|_| "native merge division list allocation failed")?;
        let (head, len) = native::merge_armies_with(game, argument, &mut armies, |pointer| {
            Army::handle(game, pointer)
        })?;
        let main = Reserve::for_army(game, state, head)?;
        let mut merge = Self {
            survivor: Army::read(game, head)?,
            country: native::merge_owner(game, head)?,
            main,
            sources: HashMap::new(),
            net: Balance::default(),
            reserves: HashMap::new(),
        };
        for &pointer in &armies[..len] {
            let army = Army::read(game, pointer)?;
            if pointer != head && merge.sources.insert(army.handle, army).is_some() {
                return Err("native merge contains a duplicate division handle");
            }
            let credited = credits
                .get(&army.handle)
                .is_some_and(|credit| credit.bookkeeping);
            game.inventory(pointer + carmy::EQUIPMENT_POOL, |_, variant, amount| {
                if amount > 0 {
                    merge.destination(main).0.entry(variant).or_default();
                }
                if !credited {
                    *merge.net.0.entry(variant).or_default() += i128::from(amount);
                }
            })?;
            let reserve = if pointer == head {
                main
            } else {
                Reserve::for_army(game, state, pointer)?
            };
            native::canceled_delivery_pools_with(
                game,
                pointer,
                pointer != head,
                native::RequestTables {
                    army: ARMY_REQUESTS,
                    reinforcement: REINFORCEMENT_GROUP,
                    upgrades: UPGRADE_GROUP,
                },
                |key| game.image.at(key),
                |pool| merge.destination(reserve).inventory(game, pool, 1),
            )?;
        }
        for destination in merge.reserves.values_mut() {
            destination
                .reserve
                .measure(game, &mut destination.selected, 1)?;
        }
        Ok(merge)
    }

    fn destination(&mut self, reserve: Reserve) -> &mut Balance {
        &mut self
            .reserves
            .entry(reserve.pool)
            .or_insert_with(|| Destination {
                reserve,
                selected: Balance::default(),
            })
            .selected
    }

    pub(super) fn retire(&mut self, army: Army) -> Result<()> {
        if self.sources.remove(&army.handle) != Some(army) {
            return Err("native merge retired an unexpected division");
        }
        Ok(())
    }

    pub(super) fn finish(
        mut self,
        game: &Game,
        credits: &mut HashMap<u64, Credit>,
        losses: &mut Vec<Loss>,
    ) -> Result<()> {
        let head = self.survivor.pointer;
        if !self.sources.is_empty()
            || Army::read(game, head)? != self.survivor
            || native::merge_owner(game, head)? != self.country
        {
            return Err("native division merge did not settle");
        }
        self.net.inventory(game, head + carmy::EQUIPMENT_POOL, -1)?;
        for mut destination in self.reserves.into_values() {
            destination
                .reserve
                .measure(game, &mut destination.selected, -1)?;
            if destination.reserve == self.main {
                self.net.add(destination.selected);
            } else {
                destination.selected.emit(
                    destination.reserve.country,
                    Cause::DivisionMerged,
                    losses,
                )?;
            }
        }
        if let Some(credit) = credits.get_mut(&self.survivor.handle) {
            credit.bookkeeping = false;
        }
        self.net.emit(self.country, Cause::DivisionMerged, losses)
    }
}
