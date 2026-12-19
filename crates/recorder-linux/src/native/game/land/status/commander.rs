use super::{Division, DivisionRetreatBanRow, Game, Result, Rules, Rva, cunit, group, keys};
use crate::native::game::land::orders::{ARMY_LEADER, ORDER};
use engine_native::{
    carmy_leader, corder_instance as order, corders_group_member as member, cunit_leader,
    modifier_accumulator,
};
use engine_native_memory::modifier_cache::Value;
use std::collections::{HashMap, HashSet};

const MODIFIER: Rva = Rva(0x447a178);
const ORDINARY: usize = 0x3d8;
const SEPARATE_HQ: usize = 0x488;
use member::{ORDER_CACHE_DIRTY as PRIMARY_ROOT_DIRTY, ROOT_ORDER as PRIMARY_ROOT_CACHE};

#[derive(Clone, Copy)]
pub(super) struct Commander {
    pub source: Option<(u8, u64, usize)>,
    pub bans: u8,
    pub dig_in: i64,
    pub modifiers: [Option<i64>; 5],
    pub width: Option<i64>,
}

impl Commander {
    fn read(game: &Game, rules: &Rules, leader: usize, offset: usize) -> Result<Self> {
        if leader == 0 {
            return Ok(Self {
                source: None,
                bans: 0,
                dig_in: 100_000,
                modifiers: [None; 5],
                width: None,
            });
        }
        let handle = game.reference(leader, ARMY_LEADER, cunit_leader::REFERENCE_TYPE)?;
        let modifier = leader + offset;
        game.check(
            modifier,
            MODIFIER,
            "native army leader modifier type mismatch",
        )?;
        let accumulator = modifier + carmy_leader::MODIFIER_ACCUMULATOR;
        let mut values = [Value::default(); 6];
        modifier_accumulator::lookup_many_at(
            game,
            accumulator,
            &carmy_leader::MOVEMENT_MODIFIER_KEYS,
            &mut values,
        )?;
        let [speed, armour, supply, width, river, special] =
            values.map(|value| value.present.then_some(value.raw));
        let keys = [
            keys::COMBAT_ENTRENCHMENT,
            keys::CANNOT_RETREAT_WHILE_DEFENDING,
            keys::CANNOT_RETREAT_WHILE_ATTACKING,
        ];
        let mut values = [Value::default(); 3];
        modifier_accumulator::lookup_many_at(game, accumulator, &keys, &mut values)?;
        let effective = |index: usize| {
            rules
                .modifiers
                .registered_operands(game, keys[index])
                .map(|operand| operand.effective(values[index].raw))
        };
        let mut bans = 0;
        if effective(1)? > 0 {
            bans |= DivisionRetreatBanRow::DEFENDING;
        }
        if effective(2)? > 0 {
            bans |= DivisionRetreatBanRow::ATTACKING;
        }
        Ok(Self {
            source: Some((
                if offset == SEPARATE_HQ { 2 } else { 1 },
                handle,
                accumulator,
            )),
            bans,
            dig_in: 100_000_i64.wrapping_add(effective(0)?),
            modifiers: [speed, armour, supply, river, special],
            width,
        })
    }
}

pub(super) struct Assignments {
    primary: HashMap<usize, usize>,
    secondary: HashSet<usize>,
    ordinary: Result<Commander>,
    alternate: Option<(Result<usize>, Result<Commander>)>,
}

impl Assignments {
    pub(super) fn read(game: &Game, rules: &Rules, own: usize) -> Result<Self> {
        let mut primary = HashMap::new();
        let mut secondary = HashSet::new();
        let (mut leader, mut hq) = (0, 0);
        if own != 0 {
            for owner in [own, game.pointer(own, group::PARENT)?] {
                if owner == 0 {
                    continue;
                }
                game.orders_group(owner)?;
                for offset in [group::PRIMARY_ORDER_DATA, group::SECONDARY_ORDER_DATA] {
                    for root in game.pointers(owner, offset)? {
                        game.check(root, ORDER, "native assigned order type mismatch")?;
                        if game.pointer(root, order::OWNER)? != owner {
                            return Err("native assigned order owner mismatch");
                        }
                        for member in game.pointers(root, order::ASSIGNED_MEMBER_DATA)? {
                            if offset == group::PRIMARY_ORDER_DATA {
                                primary.entry(member).or_insert(root);
                            } else {
                                secondary.insert(member);
                            }
                        }
                    }
                }
            }
            leader = game.pointer(own, group::LEADER)?;
            if rules.separate_hq && leader != 0 {
                hq = game.pointer(own, group::HQ_PROVIDER)?;
            }
        }
        let alternate = if hq != 0 {
            let root = (|| {
                let expected = primary.get(&hq).copied().unwrap_or(0);
                if game.pointer(hq, member::GROUP)? != own
                    || (game.field::<u8>(hq, PRIMARY_ROOT_DIRTY)? == 0
                        && game.pointer(hq, PRIMARY_ROOT_CACHE)? != expected)
                {
                    return Err("native headquarters order mismatch");
                }
                Ok(expected)
            })();
            Some((root, Commander::read(game, rules, leader, SEPARATE_HQ)))
        } else {
            None
        };
        Ok(Self {
            primary,
            secondary,
            ordinary: Commander::read(game, rules, leader, ORDINARY),
            alternate,
        })
    }

    pub(super) fn has_order(&self, pointer: usize) -> bool {
        let member = pointer + cunit::SCHEDULED_MEMBER;
        self.primary.contains_key(&member) || self.secondary.contains(&member)
    }

    pub(super) fn commander(&self, division: &Division<'_>) -> Result<Commander> {
        if let Some((hq, alternate)) = self.alternate
            && self.separate(division.pointer, division.body, hq?)?
        {
            return alternate;
        }
        self.ordinary
    }

    fn separate(&self, pointer: usize, body: &super::Army, hq: usize) -> Result<bool> {
        Ok(hq != self.primary_order(pointer, body)?)
    }

    pub(super) fn primary_order(&self, pointer: usize, body: &super::Army) -> Result<usize> {
        let root = self
            .primary
            .get(&(pointer + member::HOST_OFFSET))
            .copied()
            .unwrap_or(0);
        if body.field::<u8>(member::HOST_OFFSET + PRIMARY_ROOT_DIRTY)? == 0
            && body.pointer(member::HOST_OFFSET + PRIMARY_ROOT_CACHE)? != root
        {
            return Err("native division order cache mismatch");
        }
        Ok(root)
    }
}

impl Game {
    pub(in crate::native::game::land) fn combat_leader_source(
        &self,
        pointer: usize,
    ) -> Result<Option<(usize, bool)>> {
        let group = self.pointer(pointer, super::carmy::ORDERS_GROUP)?;
        if group == 0 {
            return Ok(None);
        }
        self.orders_group(group)?;
        let leader = self.pointer(group, group::LEADER)?;
        if leader == 0 {
            return Ok(None);
        }
        self.reference(leader, ARMY_LEADER, cunit_leader::REFERENCE_TYPE)?;
        let separate = if self.pointer(group, group::HQ_PROVIDER)? != 0 {
            let assignments = Assignments::read(self, &Rules::read(self)?, group)?;
            if let Some((hq, _)) = assignments.alternate {
                assignments.separate(pointer, &super::Army::read(self, pointer)?, hq?)?
            } else {
                false
            }
        } else {
            false
        };
        Ok(Some((leader, separate)))
    }

    pub(in crate::native::game::land) fn combat_leader_modifiers(
        &self,
        leader: usize,
        separate: bool,
    ) -> Result<usize> {
        let pointer = leader + if separate { SEPARATE_HQ } else { ORDINARY };
        self.check(
            pointer,
            MODIFIER,
            "native combat commander modifier mismatch",
        )?;
        Ok(pointer + carmy_leader::MODIFIER_ACCUMULATOR)
    }
}
