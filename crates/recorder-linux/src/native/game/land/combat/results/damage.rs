use super::{BORDER_SIDE, Game, LAND_SIDE, LandResults, Result, combat, edges::division, side};
use crate::native::game::combat_log::{OBSERVER, STATS_OBSERVER};
use engine_land_inputs::land_edges::{DamagePool, Hit};
use engine_native::carmy;
use replay_data::rows::{LandCombatEdgesRow as Edge, LandDivisionDamageRow as Row};

#[derive(Default)]
pub(super) struct Hits {
    observed: bool,
    failure: Option<&'static str>,
    events: Vec<Event>,
}

enum Event {
    Hit(Hit),
    Exit(usize),
    Destroyed(u64),
}

#[cfg(target_arch = "x86_64")]
impl LandResults {
    pub(in crate::native) fn begin_hits(&mut self) {
        if std::mem::replace(&mut self.hits.observed, true) {
            self.hit_failure("multiple native combat damage passes");
        }
    }

    pub(in crate::native) fn hit_failure(&mut self, reason: &'static str) {
        self.hits.failure.get_or_insert(reason);
    }

    pub(in crate::native) fn hit(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        let strength = regs.rcx as i64;
        if regs.rdx == 0 || strength <= 0 {
            return;
        }
        let result = read_hit(
            game,
            regs.rdi as usize,
            regs.rsi as usize,
            regs.rdx as usize,
            strength,
        );
        match result {
            Ok(hit) => self.hits.events.push(Event::Hit(hit)),
            Err(reason) => self.hit_failure(reason),
        }
    }
}

fn read_hit(
    game: &Game,
    observer: usize,
    attacker: usize,
    target: usize,
    strength: i64,
) -> Result<Hit> {
    game.check(observer, OBSERVER, "native land damage observer mismatch")?;
    let owner = observer
        .checked_sub(STATS_OBSERVER)
        .ok_or("native combat observer underflow")?;
    let battle = game.pointer(owner, side::COMBAT)?;
    let (entry, class) = game.battle(battle)?;
    if !matches!(class, LAND_SIDE | BORDER_SIDE)
        || (game.pointer(battle, combat::ATTACKER)? != owner
            && game.pointer(battle, combat::DEFENDER)? != owner)
    {
        return Err("native land damage observer outside battle");
    }
    game.check(owner, class, "native land damage side mismatch")?;
    Ok(Hit {
        combat: entry.combat,
        attacker: division(game, attacker).ok_or("native land damage attacker missing")?,
        target: division(game, target).ok_or("native land damage target missing")?,
        army: game.orders_group(game.pointer(attacker, carmy::ORDERS_GROUP)?)?,
        strength,
        withheld: 0,
    })
}

impl Hits {
    pub(super) fn exit(&mut self, edge: usize) {
        self.events.push(Event::Exit(edge));
    }

    pub(super) fn destroyed(&mut self, target: u64) {
        self.events.push(Event::Destroyed(target));
    }

    pub(super) fn finish(self, edges: &[Edge], pool: &mut DamagePool) -> Result<Vec<Row>> {
        if let Some(reason) = self.failure {
            return Err(reason);
        }
        if !self.observed {
            return Err("native combat damage pass unobserved");
        }
        let mut rows = Vec::new();
        for event in self.events {
            let edge = match event {
                Event::Hit(hit) => {
                    pool.hit(hit)?;
                    continue;
                }
                Event::Destroyed(target) => {
                    pool.take(target);
                    continue;
                }
                Event::Exit(index) => &edges[index],
            };
            let target = edge
                .division
                .ok_or("native combat damage exit target missing")?;
            let Some(hits) = pool.take(target) else {
                continue;
            };
            let id = edge
                .id
                .checked_mul(1 << 16)
                .ok_or("native combat damage sequence overflow")?;
            for (ordinal, hit) in hits.into_iter().enumerate() {
                let ordinal = u16::try_from(ordinal)
                    .map_err(|_| "native combat damage attacker count overflow")?;
                rows.push(Row {
                    id: id | u64::from(ordinal),
                    hour: edge.hour,
                    combat: hit.combat,
                    target,
                    attacker: hit.attacker,
                    army: (hit.army != 0).then_some(hit.army),
                    strength_raw: hit.strength,
                });
            }
        }
        rows.sort_unstable_by_key(|row| (row.combat, row.id));
        Ok(rows)
    }
}
