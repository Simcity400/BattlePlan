use super::{
    Game, MANAGER, NAVAL, NAVAL_BODY, NAVAL_GROUP, NAVAL_MEMBER, NAVAL_SIDE, Result, cgame_state,
    combat, naval_layout, side,
};
use crate::native::game::{LOCAL_PLAYER, OBSERVED_COUNTRY};
use engine_native::{cnaval_combatant, combat_engagement};
use engine_native_parts::cfex_group as group;
use engine_sites::linux::{
    COMBAT_OPEN_ATTACKER_ADDED, COMBAT_OPEN_DEFENDER_ADDED, COMBAT_SIDE_REFRESH_ADD,
    COMBAT_SIDE_REFRESH_REMOVE, COMBAT_SIDE_REFRESH_TRANSFER,
};
use replay_data::rows::{
    CombatEngagementRefreshRow as Row, LandCombatResultsRow, TableId, TableRows,
};
use replay_frame::frame::{FrameInput, READ_TIME_NOT_RECORDED, TableInput, TableView};
use std::collections::HashSet;

type Member = (u64, u64, u8);

#[derive(Default)]
pub(in crate::native::game) struct Engagements {
    before: Option<u32>,
    finished: bool,
    rows: Vec<Row>,
    divisions: Vec<(Member, bool)>,
    task_forces: Vec<(Member, bool)>,
    transfers: HashSet<Member>,
    strikes: Vec<u64>,
    failure: Option<&'static str>,
}

fn local_viewer(game: &Game, state: usize) -> Result<u32> {
    Ok(Row::local_viewer(
        game.field(state, LOCAL_PLAYER)?,
        game.field(state, OBSERVED_COUNTRY)?,
    ))
}

fn cached_viewer(game: &Game, state: usize) -> Result<u32> {
    let manager = state + cgame_state::COMBATS;
    combat_engagement::cached_viewer(game, manager, game.image.at(MANAGER))
}

impl Engagements {
    pub(in crate::native::game) fn fail(&mut self, reason: &'static str) {
        self.failure.get_or_insert(reason);
    }
}

#[cfg(target_arch = "x86_64")]
impl Engagements {
    pub(in crate::native::game) fn controller(&mut self, target: Result<u32>) {
        match target {
            Ok(target) => self.rows.extend(Row::controller_change(target)),
            Err(reason) => self.fail(reason),
        }
    }

    pub(in crate::native::game) fn all(
        &mut self,
        game: &Game,
        state: usize,
        regs: &libc::user_regs_struct,
    ) {
        if regs.rdi as usize != state + cgame_state::COMBATS {
            self.fail("native all-combat refresh manager mismatch");
            return;
        }
        let viewer =
            combat_engagement::check_manager(game, regs.rdi as usize, game.image.at(MANAGER))
                .and_then(|()| local_viewer(game, state));
        match viewer {
            Ok(viewer) => self.rows.push(Row::all_sides(viewer)),
            Err(reason) => self.fail(reason),
        }
    }

    pub(in crate::native::game) fn begin(
        &mut self,
        game: &Game,
        state: usize,
        regs: &libc::user_regs_struct,
    ) {
        if self.before.is_some()
            || self.finished
            || regs.rdi as usize != state + cgame_state::COMBATS
        {
            self.fail("unexpected native engagement manager update");
            return;
        }
        match cached_viewer(game, state) {
            Ok(viewer) => self.before = Some(viewer),
            Err(reason) => self.fail(reason),
        }
    }

    pub(in crate::native::game) fn end(&mut self, game: &Game, state: usize) {
        let Some(before) = self.before.take() else {
            self.fail("native engagement manager entry missing");
            return;
        };
        match cached_viewer(game, state) {
            Ok(after) => {
                self.rows.extend(Row::viewer_change(before, after));
                self.finished = true;
            }
            Err(reason) => self.fail(reason),
        }
    }

    pub(in crate::native::game) fn refresh(
        &mut self,
        game: &Game,
        state: usize,
        regs: &libc::user_regs_struct,
    ) -> bool {
        match self.side_refresh(game, state, regs) {
            Ok(opening) => opening,
            Err(reason) => {
                self.fail(reason);
                false
            }
        }
    }

    pub(in crate::native::game) fn strike(
        &mut self,
        game: &Game,
        state: usize,
        regs: &libc::user_regs_struct,
    ) {
        if let Err(reason) = self.strike_roster(game, state, regs.rdi as usize) {
            self.fail(reason);
        }
    }

    fn strike_roster(&mut self, game: &Game, state: usize, attacker: usize) -> Result<()> {
        let battle = game.pointer(attacker, side::COMBAT)?;
        game.check(battle, NAVAL, "native strike combat type mismatch")?;
        game.check(
            battle + combat::BODY,
            NAVAL_BODY,
            "native strike combat body mismatch",
        )?;
        if game.pointer(battle, combat::ATTACKER)? != attacker {
            return Err("native strike attacker mismatch");
        }
        let target = game.field(battle, combat::HANDLE)?;
        let viewer = local_viewer(game, state)?;
        let groups = naval_layout(|site| game.image.at(site)).side.groups;
        for (side, object) in [attacker, game.pointer(battle, combat::DEFENDER)?]
            .into_iter()
            .enumerate()
        {
            game.check(object, NAVAL_SIDE, "native strike combatant mismatch")?;
            if game.pointer(object, side::COMBAT)? != battle {
                return Err("native strike combatant backlink mismatch");
            }
            let mut joined = game.array(object, side::UNITS, 8)?.count != 0;
            for group in game.pointers(object, groups)? {
                joined |= group_members(game, object, group)?.count != 0;
            }
            if joined {
                if target == 0 {
                    return Err("native strike refresh has no combat handle");
                }
                self.rows.push(Row {
                    kind: Row::NAVAL_SIDE,
                    target,
                    side: side as u8,
                    viewer,
                    triggers: Row::TRIGGER_RECORDED,
                });
            }
        }
        self.strikes.push(target);
        Ok(())
    }

    fn side_refresh(
        &mut self,
        game: &Game,
        state: usize,
        regs: &libc::user_regs_struct,
    ) -> Result<bool> {
        let caller = game.image.which(game.pointer(regs.rsp as usize, 0)?);
        let triggers = match caller {
            Some(COMBAT_SIDE_REFRESH_ADD | COMBAT_SIDE_REFRESH_TRANSFER) => Row::TRIGGER_RECORDED,
            Some(COMBAT_SIDE_REFRESH_REMOVE) => Row::TRIGGER_UNITS,
            _ => return Err("unknown native combat engagement refresh caller"),
        };
        let object = regs.rdi as usize;
        let battle = game.pointer(object, side::COMBAT)?;
        let (entry, class) = game.battle(battle)?;
        game.check(object, class, "native engagement combatant mismatch")?;
        let naval = class == NAVAL_SIDE;
        let side = combat_engagement::side_index(game, battle, object, naval)?;
        if !naval && caller == Some(COMBAT_SIDE_REFRESH_TRANSFER) {
            return Err("native convoy transfer reached a land combatant");
        }
        self.rows.push(Row {
            kind: if naval {
                Row::NAVAL_SIDE
            } else {
                Row::LAND_SIDE
            },
            target: entry.combat,
            side,
            viewer: local_viewer(game, state)?,
            triggers,
        });
        if caller == Some(COMBAT_SIDE_REFRESH_TRANSFER) {
            let group = regs.r15 as usize;
            let members = group_members(game, object, group)?;
            let last = members
                .count
                .checked_sub(1)
                .and_then(|index| members.element(index, 8))
                .ok_or("native convoy transfer has no appended member")?;
            let row = cnaval_combatant::read_member(
                game,
                game.image.at(NAVAL_MEMBER),
                game.pointer(last, 0)?,
                group,
                entry.combat,
                side,
            )?;
            if row.ship != 0
                || !self
                    .transfers
                    .insert((row.combat, u64::from(row.battle_slot), side))
            {
                return Err("invalid native convoy transfer slot");
            }
            return Ok(false);
        }
        let added = caller == Some(COMBAT_SIDE_REFRESH_ADD);
        let unit = if added { regs.r12 } else { regs.r15 };
        let (id, kind) = game.unit(unit as usize)?;
        let change = ((entry.combat, id, side), added);
        match (naval, kind) {
            (true, 1) => self.task_forces.push(change),
            (false, 0) => self.divisions.push(change),
            _ => return Err("native engagement member class mismatch"),
        }
        if naval || !added {
            return Ok(false);
        }
        let land_add = game.pointer(regs.rbp as usize, 0)?;
        let combat_add = game.pointer(land_add, 0)?;
        Ok(matches!(
            game.image.which(game.pointer(combat_add, 8)?),
            Some(COMBAT_OPEN_ATTACKER_ADDED | COMBAT_OPEN_DEFENDER_ADDED)
        ))
    }
}

fn group_members(game: &Game, object: usize, group: usize) -> Result<super::Array> {
    game.check(group, NAVAL_GROUP, "native engagement group mismatch")?;
    if game.pointer(group, group::SIDE)? != object {
        return Err("native engagement group side mismatch");
    }
    game.array(group, group::MEMBERS, 8)
}

fn matches_roster(
    previous: &HashSet<Member>,
    current: &HashSet<Member>,
    changes: &[(Member, bool)],
    ended: impl Iterator<Item = u64>,
) -> bool {
    let ended: HashSet<_> = ended.collect();
    if changes.is_empty() && ended.is_empty() {
        return previous == current;
    }
    let mut expected = previous.clone();
    for &(member, added) in changes {
        if added {
            expected.insert(member);
        } else {
            expected.remove(&member);
        }
    }
    if !ended.is_empty() {
        expected.retain(|(combat, _, _)| !ended.contains(combat));
    }
    &expected == current
}

#[derive(Default)]
struct NavalRoster {
    task_forces: HashSet<Member>,
    convoys: HashSet<Member>,
}

impl NavalRoster {
    fn read(frame: &FrameInput) -> Option<Self> {
        let TableRows::NavalCombats(combats) = frame.sampled_rows(TableId::NavalCombats)? else {
            return None;
        };
        let mut roster = Self::default();
        if combats.is_empty() {
            return Some(roster);
        }
        let TableRows::NavalCombatDetails(details) =
            frame.sampled_rows(TableId::NavalCombatDetails)?
        else {
            return None;
        };
        let TableRows::NavalCombatParticipants(members) =
            frame.sampled_rows(TableId::NavalCombatParticipants)?
        else {
            return None;
        };
        if !combats
            .iter()
            .map(|row| row.id)
            .eq(details.iter().map(|row| row.combat))
        {
            return None;
        }
        for battle in details {
            for (side, row) in battle.sides.iter().enumerate() {
                roster
                    .task_forces
                    .extend(row.units.iter().map(|&id| (battle.combat, id, side as u8)));
            }
        }
        roster.convoys.extend(
            members
                .iter()
                .filter(|row| row.ship == 0)
                .map(|row| (row.combat, u64::from(row.battle_slot), row.side)),
        );
        Some(roster)
    }
}

#[derive(Default)]
pub(in crate::native) struct Output {
    batch: Option<Engagements>,
    naval: Option<NavalRoster>,
}

impl Output {
    pub(in crate::native::game) fn observe(&mut self, mut batch: Engagements) {
        if self.batch.is_some() {
            batch.fail("multiple native engagement intervals before one sample");
        }
        self.batch = Some(batch);
    }

    pub(in crate::native::game) fn check_land(
        &mut self,
        previous: &HashSet<Member>,
        current: &HashSet<Member>,
        results: &[LandCombatResultsRow],
    ) {
        let Some(batch) = &mut self.batch else { return };
        if !matches_roster(
            previous,
            current,
            &batch.divisions,
            results.iter().map(|row| row.combat),
        ) {
            batch.fail("native engagement changes disagree with the division roster");
        }
    }

    fn interval(&mut self, frame: &FrameInput, continuous: bool) -> Result<TableRows> {
        let batch = self.batch.take();
        let previous = std::mem::replace(&mut self.naval, NavalRoster::read(frame));
        if !continuous {
            return Err(replay_data::events::PARTIAL_INTERVAL);
        }
        let mut batch = batch.ok_or("native engagement refresh observer unavailable")?;
        if let Some(reason) = batch.failure {
            return Err(reason);
        }
        if !batch.finished || frame.sampled_rows(TableId::LandCombatEdges).is_none() {
            return Err("native engagement movement or manager pass incomplete");
        }
        let (Some(previous), Some(current)) = (previous, &self.naval) else {
            return Err("native naval engagement roster unavailable");
        };
        let Some(TableRows::NavalResultSources(results)) =
            frame.sampled_rows(TableId::NavalResultSources)
        else {
            return Err("native naval engagement result sources unavailable");
        };
        if !results
            .iter()
            .filter(|row| row.transient)
            .map(|row| row.combat)
            .eq(batch.strikes)
        {
            return Err("native strike refreshes disagree with the observed results");
        }
        let ended = results
            .iter()
            .filter(|row| !row.transient)
            .map(|row| row.combat);
        if !matches_roster(
            &previous.task_forces,
            &current.task_forces,
            &batch.task_forces,
            ended,
        ) {
            return Err("native engagement changes disagree with the task force roster");
        }
        if !current
            .convoys
            .difference(&previous.convoys)
            .all(|slot| batch.transfers.contains(slot))
        {
            return Err("native engagement refresh missing for a new convoy");
        }
        Row::merge_hour(&mut batch.rows)?;
        Ok(TableRows::CombatEngagementRefreshes(batch.rows))
    }

    pub(in crate::native) fn assemble(&mut self, frame: &mut FrameInput, continuous: bool) {
        let index = TableId::CombatEngagementRefreshes.index();
        frame.tables[index] = TableInput::Sampled(match self.interval(frame, continuous) {
            Ok(rows) => TableView::Complete(rows),
            Err(reason) => TableView::Unavailable {
                reason: reason.into(),
            },
        });
        frame.metrics.table_ns[index] = READ_TIME_NOT_RECORDED;
    }
}
