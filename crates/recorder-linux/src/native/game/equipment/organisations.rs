use super::{
    Array, Block, Game, Result, Snapshot, TableId, TableRows, entries, production, read_blocks,
    tokens,
};
use crate::native::game::{
    COUNTRY, DATE, PERSISTENT_DATE, modifiers::Modifiers, production as lines,
};
use engine_executable::modifier_keys::MILITARY_INDUSTRIAL_ORGANIZATION_POLICY_COST;
use engine_native::{ccountry, cequipment_variant, cflag_manager, cscript_flag};
use engine_production::{
    mio_history_entry as history, nindustrial_organisation_corganisation as mio,
};
use engine_research::{ctechnology as technology, ctechnology_status};
use engine_sites::Rva;
use replay_data::{
    cadence,
    rows::{
        IndustrialOrganisationDetailsRow, IndustrialOrganisationHistoryRow,
        IndustrialOrganisationPoliciesRow, IndustrialOrganisationPolicy, IndustrialOrganisationRow,
        IndustrialOrganisationState, IndustrialOrganisationTask, IndustrialOrganisationTechnology,
        IndustrialOrganisationVariable, IndustrialOrganisationVariables, Recorded,
    },
};

pub(in crate::native::game) const ORGANISATION: Rva = Rva(0x43b0038);
pub(in crate::native::game) const POLICY: Rva = Rva(0x43af6a8);
const TASK: Rva = Rva(0x43a6018);
const TRAIT_ID: Rva = Rva(0x43afdc0);
const TECHNOLOGY: Rva = Rva(0x43bb5c0);
const TECHNOLOGY_STATUS: Rva = Rva(0x43bb6c0);
const TECHNOLOGY_TEMPLATE: Rva = Rva(0x43bbea0);
pub(in crate::native::game) const FLAG_MANAGER: Rva = Rva(0x44739d8);
const SCRIPT_FLAG: Rva = Rva(0x4473978);

const TEMPLATE_INDEX: usize = 0x30;
const TEMPLATE_TOKEN: usize = 0x34;
const TASK_STRIDE: usize = 24;
const TASK_TECHNOLOGY: usize = 8;
const TASK_LINE: usize = 16;
const POLICY_NAME: usize = 0x10;
const POLICY_COUNTRY: usize = 0x30;
const POLICY_COST: usize = 0x48;
const POLICY_DAYS: usize = 0x4c;
const POLICY_SCORE: usize = 0x50;
const HISTORY: usize = 0xf0;
const OWNER: usize = 0x118;
const FUNDS: usize = 0x120;
const SIZE: usize = 0x128;
const POINTS: usize = 0x12c;
const UPGRADES: usize = 0x130;
const UNLOCKED: usize = 0x140;
const QUEUED: usize = 0x168;
const QUEUE_INDEX: usize = 0x180;
const ALLOWED_POLICIES: usize = 0x188;
const ACTIVE_POLICY: usize = 0x1a0;
const COOLDOWN: usize = 0x1a8;
const COOLDOWN_ACTIVE: usize = 0x1c0;
const SOURCE_LOCATION: usize = 0x1c8;
const SOURCE_ACTIVE: usize = 0x1d0;
const VARIABLES: usize = 0x1d8;
const FLAGS: usize = 0x208;
type Body = Block<{ FLAGS + cflag_manager::HEADER }>;

struct Organisation {
    row: IndustrialOrganisationRow,
    pointer: usize,
    body: Body,
}

pub(super) fn owner(game: &Game, pointer: usize, handle: u64) -> Result<u32> {
    let body = Block::<{ OWNER + 4 }>::read(game, pointer)?;
    if handle as u32 != mio::REFERENCE_TYPE_ID
        || body.pointer(0)? != game.site(ORGANISATION)?
        || body.field::<u64>(mio::REFERENCE)? != handle
    {
        return Err("native design organisation identity mismatch");
    }
    body.field(OWNER)
}

pub(super) fn capture(
    game: &Game,
    sources: &[(u32, usize)],
    hour: i32,
    full: bool,
    snapshot: &mut Snapshot,
) {
    snapshot.scheduled(TableId::IndustrialOrganisationPolicies, hour, full, || {
        policies(game, sources)
    });
    let roster = if cadence::should_walk(TableId::IndustrialOrganisations, hour, full) {
        roster(game, sources)
    } else {
        Err(cadence::SKIPPED_REASON)
    };
    snapshot.record(
        TableId::IndustrialOrganisationHistory,
        roster
            .as_deref()
            .map_err(|&reason| reason)
            .and_then(|rows| history(game, rows)),
    );
    snapshot.record(
        TableId::IndustrialOrganisationDetails,
        roster
            .as_deref()
            .map_err(|&reason| reason)
            .and_then(|rows| {
                rows.iter()
                    .map(|item| item.details(game))
                    .collect::<Result<Vec<_>>>()
                    .map(TableRows::IndustrialOrganisationDetails)
            }),
    );
    snapshot.record(
        TableId::IndustrialOrganisations,
        roster.map(|items| {
            TableRows::IndustrialOrganisations(items.into_iter().map(|item| item.row).collect())
        }),
    );
}

fn roster(game: &Game, sources: &[(u32, usize)]) -> Result<Vec<Organisation>> {
    let mut rows = Vec::new();
    for &(country, status) in sources {
        let pointers = game.pointers(status, production::ORGANISATIONS)?;
        read_blocks(game.pid, &pointers, |ordinal, pointer, body: Body| {
            let organisation: u64 = body.field(mio::REFERENCE)?;
            if body.pointer(0)? != game.site(ORGANISATION)?
                || organisation as u32 != mio::REFERENCE_TYPE_ID
                || organisation >> 32 == 0
            {
                return Err("native industrial organisation type or handle mismatch");
            }
            rows.push(Organisation {
                row: IndustrialOrganisationRow {
                    country,
                    organisation,
                    ordinal: ordinal as u32,
                    owner: body.field(OWNER)?,
                    token: body.field(mio::TOKEN)?,
                    name: body.text(game, pointer, mio::NAME)?,
                    icon: body.text(game, pointer, mio::ICON)?,
                },
                pointer,
                body,
            });
            Ok(())
        })?;
    }
    rows.sort_unstable_by_key(|item| item.row.organisation);
    if rows
        .windows(2)
        .any(|pair| pair[0].row.organisation == pair[1].row.organisation)
    {
        return Err("duplicate native industrial organisation handle");
    }
    Ok(rows)
}

fn policies(game: &Game, sources: &[(u32, usize)]) -> Result<TableRows> {
    let key = MILITARY_INDUSTRIAL_ORGANIZATION_POLICY_COST;
    let operands = Modifiers::read(game).and_then(|table| table.registered_operands(game, key));
    let mut rows = Vec::with_capacity(sources.len());
    for &(country, status) in sources {
        let mut policies = Vec::new();
        for pointer in game.pointers(status, production::POLICIES)? {
            let body = Block::<{ POLICY_SCORE + 8 }>::read(game, pointer)?;
            if body.pointer(0)? != game.site(POLICY)? {
                return Err("native industrial organisation policy type mismatch");
            }
            policies.push(IndustrialOrganisationPolicy {
                country: body.field(POLICY_COUNTRY)?,
                token: body.field(production::POLICY_TOKEN)?,
                name: body.text(game, pointer, POLICY_NAME)?,
                cost: body.field(POLICY_COST)?,
                days: body.field(POLICY_DAYS)?,
                cached_score_raw: body.field(POLICY_SCORE)?,
            });
        }
        let owner = game.pointer(status, production::COUNTRY)?;
        let cost = operands.and_then(|operand| game.country_modifiers(owner, [key], [operand]));
        rows.push(IndustrialOrganisationPoliciesRow {
            country,
            policies,
            cost_modifier_raw: Recorded::Value(cost.ok().map(|[value]| value)),
        });
    }
    Ok(TableRows::IndustrialOrganisationPolicies(rows))
}

fn history(game: &Game, roster: &[Organisation]) -> Result<TableRows> {
    use engine_native_memory::pdx_robin_hood_table as table;

    let mut rows = Vec::new();
    for item in roster {
        let body = &item.body;
        let count: u32 = body.field(HISTORY + table::SIZE)?;
        if count == 0 {
            continue;
        }
        let pointer = body.pointer(HISTORY + table::DATA)?;
        let mask = body.field::<u32>(HISTORY + table::CAPACITY_OR_MASK)?;
        let overflow = u32::from(body.field::<u8>(HISTORY + table::MAX_DISTANCE)?);
        let buckets = mask
            .checked_add(1)
            .ok_or("native organisation history mask overflow")?;
        if pointer == 0
            || count > mask
            || !buckets.is_power_of_two()
            || overflow != buckets.trailing_zeros() + 2
        {
            return Err("invalid native industrial organisation history table");
        }
        let before = rows.len();
        for index in 0..buckets + overflow {
            let entry = Block::<{ history::STRIDE }>::read(
                game,
                pointer + index as usize * history::STRIDE,
            )?;
            match entry.0[history::DISTANCE] {
                0 => continue,
                255 => return Err("native organisation history sentinel inside table"),
                _ => {}
            }
            let variant: u64 = entry.field(history::ITEM_REFERENCE)?;
            if variant as u32 != cequipment_variant::REFERENCE_TYPE {
                return Err("native organisation history has invalid variant key");
            }
            rows.push(IndustrialOrganisationHistoryRow {
                organisation: item.row.organisation,
                variant,
                units: entry.field(history::PRODUCTION_COUNT)?,
                design_hour: Recorded::Value(
                    (entry.0[history::ACTIVE] != 0)
                        .then(|| entry.field(history::DESIGN_HOUR))
                        .transpose()?,
                ),
            });
        }
        if rows.len() - before != count as usize {
            return Err("native organisation history count mismatch");
        }
    }
    rows.sort_unstable_by_key(|row| (row.organisation, row.variant));
    Ok(TableRows::IndustrialOrganisationHistory(rows))
}

impl Organisation {
    fn unlocked(&self, game: &Game) -> Result<Vec<u32>> {
        const ROOT: usize = 8;
        const LEFT: usize = 16;
        const RIGHT: usize = 24;
        const COUNT: usize = 32;
        const VALUE: usize = 32;
        const TOKEN: usize = VALUE + 8;
        let sentinel = self.pointer + UNLOCKED;
        let count = self.body.pointer(UNLOCKED + COUNT)?;
        let root = self.body.pointer(UNLOCKED + ROOT)?;
        let mut stack = Vec::new();
        let mut tokens = Vec::new();
        let mut cursor = root;
        let mut parent = sentinel;
        while cursor != 0 || !stack.is_empty() {
            while cursor != 0 {
                let node = Block::<{ TOKEN + 4 }>::read(game, cursor)?;
                if tokens.len() + stack.len() >= count
                    || node.pointer(ROOT)? != parent
                    || node.pointer(VALUE)? != game.site(TRAIT_ID)?
                {
                    return Err("invalid native unlocked organisation trait tree");
                }
                stack.push((cursor, node.pointer(RIGHT)?, node.field::<u32>(TOKEN)?));
                parent = cursor;
                cursor = node.pointer(LEFT)?;
            }
            let (pointer, right, token) = stack
                .pop()
                .ok_or("invalid native organisation trait path")?;
            tokens.push(token);
            cursor = right;
            parent = pointer;
        }
        if tokens.len() != count {
            return Err("native organisation trait count mismatch");
        }
        Ok(tokens)
    }

    fn details(&self, game: &Game) -> Result<IndustrialOrganisationDetailsRow> {
        use mio::details as base;
        let body = &self.body;
        let array = |offset, stride| {
            Array::from_header(body.field(offset)?, stride)
                .ok_or("invalid native industrial organisation array")
        };
        let state = IndustrialOrganisationState {
            research_bonus_raw: body.field(base::RESEARCH_BONUS)?,
            task_capacity: body.field(base::TASK_CAPACITY)?,
            research_assign_cost_raw: body.field(base::RESEARCH_ASSIGN_COST)?,
            production_assign_cost_raw: body.field(base::PRODUCTION_ASSIGN_COST)?,
            design_team_change_cost: body.field(base::DESIGN_TEAM_CHANGE_COST)?,
            funds_gain_factor_raw: body.field(base::FUNDS_GAIN_FACTOR)?,
            size_cost_factor_raw: body.field(base::SIZE_COST_FACTOR)?,
            funds_raw: body.field(FUNDS)?,
            size: body.field(SIZE)?,
            points: body.field(POINTS)?,
            upgrades: body.field(UPGRADES)?,
            queue_index: body.field(QUEUE_INDEX)?,
            policy: body.field(ACTIVE_POLICY)?,
            cooldown_hour: (body.0[COOLDOWN_ACTIVE] != 0)
                .then(|| body.field(COOLDOWN + 8))
                .transpose()?,
            source_location: if body.0[SOURCE_ACTIVE] != 0 {
                Some([
                    body.field(SOURCE_LOCATION)?,
                    body.field(SOURCE_LOCATION + 4)?,
                ])
            } else {
                None
            },
        };
        let queued = entries(game, array(QUEUED, 16)?, |entry: Block<16>| {
            if entry.pointer(0)? != game.site(TRAIT_ID)? {
                return Err("native queued organisation trait type mismatch");
            }
            entry.field(8)
        })?;
        let tasks = entries(game, array(mio::PRODUCTION_LINES, TASK_STRIDE)?, |entry| {
            task(game, entry)
        })?;
        let store = game.variables(self.pointer + VARIABLES)?;
        let mut variables = IndustrialOrganisationVariables {
            seed: Some(store.seed),
            entries: store
                .entries
                .into_iter()
                .map(|entry| IndustrialOrganisationVariable {
                    name: entry.name,
                    value_raw: entry.value_raw,
                })
                .collect(),
        };
        variables
            .entries
            .sort_unstable_by(|a, b| a.name.cmp(&b.name));
        Ok(IndustrialOrganisationDetailsRow {
            organisation: self.row.organisation,
            country: self.row.country,
            state,
            unlocked: self.unlocked(game)?,
            queued,
            allowed_policies: tokens(game, array(ALLOWED_POLICIES, 4)?)?,
            tasks,
            variables,
            flags: game.script_flags(self.pointer + FLAGS)?,
        })
    }
}

fn task(game: &Game, entry: Block<TASK_STRIDE>) -> Result<IndustrialOrganisationTask> {
    if entry.pointer(0)? != game.site(TASK)? {
        return Err("native organisation task type mismatch");
    }
    let technology = match entry.pointer(TASK_TECHNOLOGY)? {
        0 => None,
        pointer => {
            game.check(
                pointer,
                TECHNOLOGY,
                "native organisation technology type mismatch",
            )?;
            let template = game.pointer(pointer, technology::TEMPLATE)?;
            game.check(
                template,
                TECHNOLOGY_TEMPLATE,
                "native organisation technology template mismatch",
            )?;
            let status = game.pointer(pointer, technology::STATUS)?;
            game.check(
                status,
                TECHNOLOGY_STATUS,
                "native organisation technology manager mismatch",
            )?;
            let owner = game.pointer(status, ctechnology_status::COUNTRY)?;
            game.check(
                owner,
                COUNTRY,
                "native organisation technology owner mismatch",
            )?;
            Some(IndustrialOrganisationTechnology {
                country: game.field(owner, ccountry::ID)?,
                handle: game.field(pointer, technology::DEFINITION_INDEX)?,
                index: game.field(template, TEMPLATE_INDEX)?,
                token: game.field(template, TEMPLATE_TOKEN)?,
            })
        }
    };
    let line = match entry.pointer(TASK_LINE)? {
        0 => None,
        pointer => {
            let header = Block::<16>::read(game, pointer)?;
            let classes = [
                lines::MILITARY,
                lines::NAVAL,
                lines::SHIP_REFIT,
                lines::RAILWAY_GUN,
            ];
            let class = header.pointer(0)?;
            if !classes.iter().any(|&site| game.site(site) == Ok(class)) {
                return Err("native organisation production line type mismatch");
            }
            Some(header.field(8)?)
        }
    };
    Ok(IndustrialOrganisationTask { technology, line })
}

impl Game {
    pub(in crate::native::game) fn script_flags(
        &self,
        manager: usize,
    ) -> Result<Vec<cscript_flag::Row>> {
        self.check(manager, FLAG_MANAGER, "native flag manager type mismatch")?;
        let array = self.array(manager, cflag_manager::ROWS, cscript_flag::STRIDE)?;
        let mut flags = entries(self, array, |body: Block<{ cscript_flag::STRIDE }>| {
            if body.pointer(0)? != self.site(SCRIPT_FLAG)?
                || body.pointer(cscript_flag::DATE)? != self.site(DATE)?
                || body.pointer(cscript_flag::DATE_SECONDARY)? != self.site(PERSISTENT_DATE)?
            {
                return Err("native script flag type or date mismatch");
            }
            Ok(cscript_flag::Row {
                token: body.field(cscript_flag::TOKEN_ID)?,
                set_hour: body.field(cscript_flag::SET_HOUR)?,
                value: body.field(cscript_flag::VALUE)?,
                remaining_days: body.field(cscript_flag::REMAINING_DAYS)?,
            })
        })?;
        flags.sort_unstable_by_key(|flag| flag.token);
        if flags.windows(2).any(|pair| pair[0].token == pair[1].token) {
            return Err("duplicate native script flag token");
        }
        Ok(flags)
    }
}
