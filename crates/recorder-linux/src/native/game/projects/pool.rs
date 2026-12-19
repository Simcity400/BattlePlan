use super::{
    Array, Block, Game, ResearchHistory, Result, Rva, Snapshot, Status, TableId, TableRows, status,
};
use engine_projects::{
    nproject_cproject as project, nproject_cproject_pool as pool,
    nproject_cproject_state_machine as machine, nproject_sproject_context as context,
    nproject_sproject_history as history,
};
use rayon::prelude::*;
use replay_data::{
    cadence::slice_active,
    rows::{
        ProjectContext, ProjectHistoryRow, ProjectRow, ProjectRuntime, ProjectState, Recorded,
        SliceReadRow,
    },
};
use std::{collections::HashMap, sync::Arc};

const POOL: Rva = Rva(0x43b7940);
const PROJECT: Rva = Rva(0x43b5910);
const MACHINE: Rva = Rva(0x43b7a88);
const PROTOTYPE: Rva = Rva(0x43b7a20);
const SIMPLE: Rva = Rva(0x43b7bf0);
const HISTORY: Rva = Rva(0x43b78b0);
const CONTEXT: Rva = Rva(0x43b7850);
const REWARD: Rva = Rva(0x43b5c88);
const TEMPLATE: Rva = Rva(0x449f628);
const PROJECT_STRIDE: usize = 0x1b8;
const DEFINITION: usize = 0x14;
const OWNER: usize = 0x18;
const DEFINITION_DATA: usize = 0x20;
const TEMPLATE_DATA: usize = 0x10;
const TEMPLATE_REWARDS: usize = 0x358;
const PENDING_REWARD: usize = 0x188;
const STARTED: usize = 0x1b4;
const COMPLETED: usize = 0x1b5;
const MACHINE_SIZE: usize = 0x1c8;
const STATES: [(usize, usize); 4] = [
    (0x18, machine::PROTOTYPE_STATE),
    (0xa8, machine::SIMPLE_STATE_1),
    (0x108, machine::SIMPLE_STATE_2),
    (0x168, machine::SIMPLE_STATE_3),
];
const STATE_ENUM: usize = 0x58;
const PHASE_PROGRESS: usize = 0x28;
const PHASE_TARGET: usize = 0x30;
const PROTOTYPE_PROGRESS: usize = 0x64;
const ITERATIONS: usize = 0x68;

type Project = Block<PROJECT_STRIDE>;

pub(in crate::native::game) struct Pool {
    current_owner: u32,
    owners: Vec<u32>,
    pointer: usize,
    projects: Array,
    hour: i32,
    rows: Vec<ProjectRow>,
    history: Result<Vec<ProjectHistoryRow>>,
}

pub(super) fn capture(
    game: &Game,
    statuses: Result<&[(u32, usize, Status)]>,
    links: Array,
    hour: i32,
    previous: Option<&ResearchHistory>,
    snapshot: &mut Snapshot,
) {
    let pools = statuses.and_then(|statuses| {
        let links = super::super::cores::words(game, links)?;
        let mut by_slot = HashMap::<u32, Vec<u32>>::new();
        for (raw, &slot) in links.iter().enumerate().skip(1) {
            if slot != 0 {
                by_slot.entry(slot).or_default().push(raw as u32);
            }
        }
        statuses
            .par_iter()
            .enumerate()
            .map(|(index, (owner, _, body))| {
                let owners = links
                    .get(*owner as usize)
                    .and_then(|slot| by_slot.get(slot))
                    .ok_or("native project owner missing from roster")?;
                let pointer = body.pointer(status::PROJECT_POOL)?;
                game.check(pointer, POOL, "native project pool type mismatch")?;
                let projects = game.array(pointer, pool::PROJECTS, PROJECT_STRIDE)?;
                if !owners.iter().any(|&raw| slice_active(raw, hour, false))
                    && let Some(held) = previous.and_then(|last| last.projects.get(index))
                    && held.current_owner == *owner
                    && held.owners == *owners
                    && held.pointer == pointer
                    && held.projects == projects
                    && held.history.is_ok()
                {
                    return Ok(Arc::clone(held));
                }
                let mut pool = Pool {
                    current_owner: *owner,
                    owners: owners.clone(),
                    pointer,
                    projects,
                    hour,
                    rows: Vec::new(),
                    history: Ok(Vec::new()),
                };
                pool.read(game)?;
                Ok(Arc::new(pool))
            })
            .collect::<Result<Vec<_>>>()
    });
    let pools = match pools {
        Err(reason) => {
            snapshot.record(TableId::Projects, Err(reason));
            snapshot.record(TableId::ProjectHistory, Err(reason));
            return;
        }
        Ok(pools) => pools,
    };
    let mut projects = Vec::new();
    let mut history = Ok(Vec::new());
    for pool in &pools {
        projects.extend_from_slice(&pool.rows);
        history = history.and_then(|mut rows| {
            rows.extend_from_slice(pool.history.as_ref().map_err(|&reason| reason)?);
            Ok(rows)
        });
    }
    for table in [TableId::Projects, TableId::ProjectHistory] {
        if table == TableId::ProjectHistory && history.is_err() {
            continue;
        }
        snapshot.reads.extend(pools.iter().flat_map(|pool| {
            pool.owners.iter().map(move |&owner| SliceReadRow {
                table: table.index() as u32,
                owner,
                sample_hour: pool.hour,
            })
        }));
    }
    projects.sort_unstable_by_key(|row| (row.owner, row.local_id));
    snapshot.tables.push(TableRows::Projects(projects));
    snapshot.record(
        TableId::ProjectHistory,
        history.map(|mut rows| {
            rows.sort_unstable_by_key(|row| (row.owner, row.project, row.ordinal));
            TableRows::ProjectHistory(rows)
        }),
    );
    snapshot.research.projects = pools;
}

impl Pool {
    fn read(&mut self, game: &Game) -> Result<()> {
        let mut machines = Vec::new();
        let mut projects = Vec::new();
        for index in 0..self.projects.count {
            projects.push(
                self.projects
                    .element(index, PROJECT_STRIDE)
                    .ok_or("invalid native project address")?,
            );
        }
        super::super::read_blocks::<PROJECT_STRIDE>(game.pid, &projects, |_, _, body| {
            let owner = body.field(OWNER)?;
            let local_id = body.field(project::ID)?;
            if body.pointer(0)? != game.site(PROJECT)?
                || body.field::<u32>(project::TYPE)? != project::REFERENCE_TYPE
                || local_id == 0
                || self.owners.binary_search(&owner).is_err()
            {
                return Err("native project identity mismatch");
            }
            let started = body.field(STARTED)?;
            let completed = body.field(COMPLETED)?;
            if started > 1 || completed > 1 {
                return Err("invalid native project flags");
            }
            let machine = body.pointer(project::STATE_MACHINE)?;
            if machine == 0 {
                return Err("missing native project state machine");
            }
            machines.push(machine);
            let pending = pending_reward(game, &body);
            let variables = Block::<0x21>(body.field(project::VARIABLES)?);
            self.rows.push(ProjectRow {
                owner,
                local_id,
                definition_id: body.field(DEFINITION)?,
                program_reference: body.field(project::PROGRAM_REFERENCE_TYPE)?,
                started,
                completed,
                state: ProjectState::default(),
                runtime: Recorded::Value(ProjectRuntime {
                    pending_known: pending.is_ok(),
                    pending_reward: pending.ok().flatten().map(|(token, _)| token),
                    pending_ordinal: pending.ok().flatten().map(|(_, ordinal)| ordinal),
                    variables: game.variable_store(&variables).ok().map(Arc::new),
                }),
            });
            if let Ok(rows) = &mut self.history
                && let Err(reason) = project_history(game, &body, owner, local_id, rows)
            {
                self.history = Err(reason);
            }
            Ok(())
        })?;
        super::super::read_blocks::<MACHINE_SIZE>(game.pid, &machines, |index, address, body| {
            self.rows[index].state = project_state(game, address, &body)?;
            Ok(())
        })?;
        if game.array(self.pointer, pool::PROJECTS, PROJECT_STRIDE)? != self.projects {
            return Err("native project pool changed during capture");
        }
        self.rows
            .sort_unstable_by_key(|row| (row.owner, row.local_id));
        if self
            .rows
            .windows(2)
            .any(|r| (r[0].owner, r[0].local_id) == (r[1].owner, r[1].local_id))
        {
            return Err("duplicate native project identity");
        }
        Ok(())
    }
}

pub(super) struct Active {
    pub(super) specialization: u32,
    pub(super) speed_keys: Vec<u32>,
    pub(super) resource_ratio: i64,
}

fn active_pointer(game: &Game, country: usize, token: u32) -> Result<Option<usize>> {
    const INDEX: usize = 0x28;
    let status = game.pointer(country, super::COUNTRY_STATUS)?;
    game.check(
        status,
        super::STATUS,
        "native active project status type mismatch",
    )?;
    let pool = game.pointer(status, status::PROJECT_POOL)?;
    game.check(pool, POOL, "native active project pool type mismatch")?;
    let header = Block::<17>::read(game, pool + INDEX)?;
    let mask = header.field::<u32>(12)?;
    let data = header.pointer(0)?;
    if data == 0 || !mask.checked_add(1).is_some_and(u32::is_power_of_two) {
        return Err("invalid native project index");
    }
    let mix = |n: u32| (n ^ (n >> 16)).wrapping_mul(0x45d9f3b);
    let hash = mix(mix(token));
    let first = (hash ^ (hash >> 16)) & mask;
    for distance in 0..=u32::from(header.0[16]) {
        let offset = (first + distance) as usize * 12;
        let address = data
            .checked_add(offset)
            .ok_or("native project index address overflow")?;
        let entry = Block::<12>::read(game, address)?;
        if u32::from(entry.0[0]) <= distance {
            return Ok(None);
        }
        if entry.field::<u32>(4)? != token {
            continue;
        }
        let Ok(index) = u32::try_from(entry.field::<i16>(8)?) else {
            return Ok(None);
        };
        let projects = game.array(pool, pool::PROJECTS, PROJECT_STRIDE)?;
        let project = projects
            .element(index, PROJECT_STRIDE)
            .ok_or("native active project index outside pool")?;
        game.check(project, PROJECT, "native active project type mismatch")?;
        if game.field::<u32>(project, DEFINITION)? != token {
            return Err("native active project token mismatch");
        }
        return Ok(Some(project));
    }
    Err("native project index probe outside allocation")
}

pub(in crate::native::game) fn active_definition(
    game: &Game,
    country: usize,
    token: u32,
) -> Result<Option<(u32, u32)>> {
    active_pointer(game, country, token)?
        .map(|pointer| Ok((token, game.field(pointer, OWNER)?)))
        .transpose()
}

pub(super) fn active(game: &Game, country: usize, token: u32) -> Result<Option<Active>> {
    const SPEED_KEYS: usize = 0x3c0;
    const RESOURCE_RATIO: usize = 0x130;
    let Some(project) = active_pointer(game, country, token)? else {
        return Ok(None);
    };
    let definition = game.pointer(project, DEFINITION_DATA)?;
    let template = definition
        .checked_sub(TEMPLATE_DATA)
        .ok_or("invalid native active project template")?;
    game.check(
        template,
        TEMPLATE,
        "native active project template type mismatch",
    )?;
    Ok(Some(Active {
        specialization: game.field(definition, 0)?,
        speed_keys: super::super::cores::words(game, game.array(definition, SPEED_KEYS, 4)?)?,
        resource_ratio: game.field(project, RESOURCE_RATIO)?,
    }))
}

fn pending_reward(game: &Game, body: &Project) -> Result<Option<(u32, u32)>> {
    let reward = body.pointer(PENDING_REWARD)?;
    if reward == 0 {
        return Ok(None);
    }
    game.check(
        reward,
        REWARD,
        "native pending project reward type mismatch",
    )?;
    let definition = body.pointer(DEFINITION_DATA)?;
    let template = definition
        .checked_sub(TEMPLATE_DATA)
        .ok_or("invalid native project template")?;
    game.check(template, TEMPLATE, "native project template type mismatch")?;
    let rewards = game.array(definition, TEMPLATE_REWARDS, 16)?;
    for ordinal in 0..rewards.count {
        let entry = rewards
            .element(ordinal, 16)
            .ok_or("invalid native reward address")?;
        if game.pointer(entry, 0)? == reward {
            return Ok(Some((game.field(reward, project::REWARD_TOKEN)?, ordinal)));
        }
    }
    Err("native pending project reward outside template")
}

fn project_state(game: &Game, address: usize, body: &Block<MACHINE_SIZE>) -> Result<ProjectState> {
    let not_completed = body.field(machine::NOT_COMPLETED)?;
    if body.pointer(0)? != game.site(MACHINE)? || not_completed > 1 {
        return Err("native project state machine mismatch");
    }
    let current = body.pointer(machine::CURRENT_STATE)?;
    let mut state_enums = [0; 4];
    let mut phase = None;
    for (index, (offset, recorded)) in STATES.into_iter().enumerate() {
        let class = if index == 0 { PROTOTYPE } else { SIMPLE };
        if body.pointer(offset)? != game.site(class)? {
            return Err("native inline project state type mismatch");
        }
        state_enums[index] = body.field(offset + STATE_ENUM)?;
        if address + offset == current {
            phase = Some((offset, recorded as u32));
        }
    }
    let (offset, current_offset) = phase.ok_or("native current project state outside machine")?;
    Ok(ProjectState {
        current_offset,
        state_enums,
        not_completed,
        phase_progress: body.field(offset + PHASE_PROGRESS)?,
        phase_target: body.field(offset + PHASE_TARGET)?,
        prototype_progress: body.field(machine::PROTOTYPE_STATE + PROTOTYPE_PROGRESS)?,
        iterations: body.field(machine::PROTOTYPE_STATE + ITERATIONS)?,
    })
}

fn project_history(
    game: &Game,
    project: &Project,
    owner: u32,
    id: u32,
    rows: &mut Vec<ProjectHistoryRow>,
) -> Result<()> {
    let history = Array::from_header(project.field(project::HISTORY)?, history::STRIDE)
        .ok_or("invalid native project history roster")?;
    for ordinal in 0..history.count {
        let address = history
            .element(ordinal, history::STRIDE)
            .ok_or("invalid native history address")?;
        let row = Block::<{ history::STRIDE }>::read(game, address)?;
        if row.pointer(0)? != game.site(HISTORY)?
            || row.pointer(history::CONTEXT)? != game.site(CONTEXT)?
            || row.pointer(history::DATE - 8)? != game.site(super::super::DATE)?
            || row.pointer(history::DATE + 8)? != game.site(super::super::PERSISTENT_DATE)?
        {
            return Err("native project history type mismatch");
        }
        let optional = |offset, present| match present {
            0 => Ok(None),
            1 => row.field(history::CONTEXT + offset).map(Some),
            _ => Err("invalid native project history reference flag"),
        };
        let country_present = row.field(history::CONTEXT + context::COUNTRY_PRESENT)?;
        let scientist_present = row.field(history::CONTEXT + context::SCIENTIST_PRESENT)?;
        let state_present = row.field(history::CONTEXT + context::STATE_PRESENT)?;
        rows.push(ProjectHistoryRow {
            owner,
            project: id,
            ordinal,
            prototype_reward_handle: row.field(history::PROTOTYPE_REWARD_HANDLE)?,
            option_handle: row.field(history::OPTION_HANDLE)?,
            date: row.field(history::DATE)?,
            context: ProjectContext {
                province: row.field(history::CONTEXT + context::PROVINCE)?,
                progress: row.field(history::CONTEXT + context::PROGRESS)?,
                character_reference: row.field(history::CONTEXT + context::CHARACTER_REFERENCE)?,
                country_present,
                country_reference: optional(context::COUNTRY_REFERENCE, country_present)?,
                scientist_present,
                scientist_reference: optional(context::SCIENTIST_REFERENCE, scientist_present)?,
                state_present,
                state_reference: optional(context::STATE_REFERENCE, state_present)?,
            },
        });
    }
    Ok(())
}
