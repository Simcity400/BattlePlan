use super::{BORDER_SIDE, CURRENT_DATE, Game, LAND_SIDE, LandResults, Result, combat, side};
use engine_land_inputs::land_edges;
use engine_native::carmy;
use engine_native_memory::cpdx_array::Array;
use replay_data::rows::{LandCombatEdgesRow as Row, LandCombatResultsRow, LandEventCoverageRow};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Edges {
    observed: bool,
    failure: Option<&'static str>,
    opened: HashSet<u64>,
    rows: Vec<Row>,
    exit: Option<Exit>,
}

struct Exit {
    stack: u64,
    army: usize,
    row: Row,
}

pub(super) fn division(game: &Game, army: usize) -> Option<u64> {
    let (id, class) = game.unit(army).ok()?;
    (class == 0).then_some(id)
}

fn members(game: &Game, battle: usize) -> Result<(u64, [Array; 2])> {
    let (entry, class) = game.battle(battle)?;
    if !matches!(class, LAND_SIDE | BORDER_SIDE) {
        return Err("native land edge combat class unsupported");
    }
    let units = |offset| {
        let side = game.pointer(battle, offset)?;
        game.check(side, class, "native land edge combat side mismatch")?;
        if game.pointer(side, side::COMBAT)? != battle {
            return Err("native land edge combat side backlink mismatch");
        }
        game.array(side, side::UNITS, 8)
    };
    Ok((
        entry.combat,
        [units(combat::ATTACKER)?, units(combat::DEFENDER)?],
    ))
}

#[cfg(target_arch = "x86_64")]
impl LandResults {
    pub(in crate::native) fn begin_edges(&mut self) {
        if std::mem::replace(&mut self.edges.observed, true) {
            self.edge_failure("multiple native movement passes");
        }
    }

    pub(in crate::native) fn edge_failure(&mut self, reason: &'static str) {
        self.edges.failure.get_or_insert(reason);
    }

    pub(in crate::native) fn opening(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        let battle = regs.rax as usize;
        if battle == 0 {
            return;
        }
        if let Err(reason) = self.edges.opening(game, self.state, battle) {
            self.edge_failure(reason);
        }
    }

    pub(in crate::native) fn exit_before(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        let result = Exit::before(
            game,
            self.state,
            regs.rdi as usize,
            regs.rsi as usize,
            regs.rsp,
        );
        match result {
            Ok(exit) => {
                if self.edges.exit.replace(exit).is_some() {
                    self.edge_failure("nested native land combat exit");
                }
            }
            Err(reason) => self.edge_failure(reason),
        }
    }

    pub(in crate::native) fn exit_after(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        let Some(mut exit) = self.edges.exit.take() else {
            self.edge_failure("missing native land combat exit entry");
            return;
        };
        if regs.rsp != exit.stack || division(game, exit.army) != exit.row.division {
            self.edge_failure("native land combat exit changed division");
            return;
        }
        exit.row.casualties_after = land_edges::counter(game, exit.army);
        exit.row.manpower = land_edges::manpower(game, exit.army);
        self.hits.exit(self.edges.rows.len());
        self.edges.rows.push(exit.row);
    }
}

impl Exit {
    fn before(game: &Game, state: usize, army: usize, battle: usize, stack: u64) -> Result<Self> {
        let (combat, units) = members(game, battle)?;
        let division = division(game, army).ok_or("native land exit division missing")?;
        let side = land_edges::member_side(game, units, army)
            .ok_or("native land exit division side missing")?;
        Ok(Self {
            stack,
            army,
            row: Row {
                combat,
                hour: game.field(state, CURRENT_DATE + 8)?,
                kind: Row::EXITED,
                division: Some(division),
                side,
                casualties_before: land_edges::counter(game, army),
                pending_strength_raw: game.field(army, carmy::PENDING_STRENGTH_DAMAGE).ok(),
                ..Row::default()
            },
        })
    }
}

impl Edges {
    fn opening(&mut self, game: &Game, state: usize, battle: usize) -> Result<()> {
        if game.pointer(battle, 0)? == game.site(super::super::NAVAL)? {
            return Ok(());
        }
        let (combat, units) = members(game, battle)?;
        if !self.opened.insert(combat) {
            return Err("duplicate native combat opening");
        }
        let hour = game.field(state, CURRENT_DATE + 8)?;
        let opening = Row {
            combat,
            hour,
            kind: Row::OPENED,
            side: Row::NO_SIDE,
            ..Row::default()
        };
        if units.iter().all(|side| side.count == 0) {
            self.rows.push(opening);
            return Ok(());
        }
        land_edges::opening_members(
            game,
            units,
            |army| division(game, army),
            |side, division, manpower, casualties_before| {
                self.rows.push(Row {
                    side,
                    division,
                    manpower,
                    casualties_before,
                    withheld: if division.is_none() {
                        Row::DIVISION_UNREADABLE
                    } else {
                        0
                    },
                    ..opening
                });
            },
        );
        Ok(())
    }

    pub(super) fn finish(
        mut self,
        previous: &super::output::Census,
        current: &super::output::Census,
        results: &[LandCombatResultsRow],
        coverage: &LandEventCoverageRow,
        sequence: &mut u64,
    ) -> Result<Vec<Row>> {
        if let Some(reason) = self.failure {
            return Err(reason);
        }
        let mut known = current.battles.clone();
        known.extend(results.iter().map(|row| row.combat));
        if self.exit.is_some() || (!self.observed && !known.is_empty()) {
            return Err("native combat movement or exit observation incomplete");
        }
        if known
            .difference(&previous.battles)
            .copied()
            .collect::<HashSet<_>>()
            != self.opened
        {
            return Err("native land combat opened outside observed movement");
        }
        let mut participants = previous.participants.clone();
        let mut next = *sequence;
        for row in &mut self.rows {
            if !coverage.contains_hour(row.hour) || !known.contains(&row.combat) {
                return Err("native land edge outside combat interval");
            }
            if let Some(division) = row.division {
                let member = (row.combat, division, row.side);
                if row.kind == Row::OPENED {
                    participants.insert(member);
                } else {
                    participants.remove(&member);
                }
            }
            next = next
                .checked_add(1)
                .ok_or("native land edge sequence overflow")?;
            row.id = next;
        }
        if !participants.is_subset(&current.participants) {
            return Err("native land combat member exited outside observed callbacks");
        }
        *sequence = next;
        Ok(self.rows)
    }
}
