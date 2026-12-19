use super::super::{DATE, STATE, cores::words};
use super::{Country, Diplomacy, Game, Result, Rva, TableRows, diplomacy};
use engine_native::{
    creference_registry, cwar_goal_type,
    cwar_relation::goals::{self, inventory, relation},
};
use replay_data::rows::{
    CountryWargoalRow, WarRelationGoalRow, WargoalJustificationRow, WargoalTargetRow,
};

const GOAL: Rva = Rva(0x448f718);
const GOAL_TYPE: Rva = Rva(0x43ac480);
const JUSTIFICATION: Rva = Rva(0x43ae848);
const STATE_ID: usize = 0x48;

impl Game {
    fn war_goal_type(&self, object: usize, field: usize) -> Result<u32> {
        let definition = self.pointer(object, field)?;
        self.check(definition, GOAL_TYPE, "native war goal type mismatch")?;
        self.field(definition, cwar_goal_type::TOKEN)
    }

    fn war_goal_state(&self, state: usize) -> Result<u32> {
        self.check(state, STATE, "native war goal state type mismatch")?;
        self.field(state, STATE_ID)
    }

    pub(super) fn war_inventory(&self, countries: &[(Country, usize)]) -> Result<[TableRows; 3]> {
        let mut goals = Vec::new();
        let mut targets = Vec::new();
        let mut justifications = Vec::new();
        for &(owner, diplomacy) in countries {
            let country = owner.id;
            let mut target = |kind, goal, ordinal, value| {
                targets.push(WargoalTargetRow {
                    country,
                    kind,
                    goal,
                    ordinal,
                    value,
                });
            };
            for (ordinal, object) in self
                .pointers(diplomacy, inventory::SERIALIZABLE_GOALS)?
                .into_iter()
                .enumerate()
            {
                self.check(object, GOAL, "native serialized war goal type mismatch")?;
                let ordinal = ordinal as u32;
                goals.push(CountryWargoalRow {
                    country,
                    ordinal,
                    handle: self.field(object, inventory::HANDLE)?,
                    actor: self.field(object, inventory::ACTOR)?,
                    recipient: self.field(object, goals::RECIPIENT)?,
                    goal_type: self.war_goal_type(object, goals::GOAL_TYPE)?,
                    name_token: self.field(object, inventory::NAME_TOKEN)?,
                    expires: self.field(object, inventory::EXPIRES)?,
                });
                for (index, state) in self.slots(object, goals::STATES)?.into_iter().enumerate() {
                    let id = if state == 0 {
                        0
                    } else {
                        self.war_goal_state(state)?
                    };
                    target(0, ordinal, index as u32, u64::from(id));
                }
                for (kind, offset) in [(1, inventory::LIBERATE), (2, inventory::PUPPETS)] {
                    let list = words(self, self.array(object, offset, 4)?)?;
                    for (index, id) in list.into_iter().enumerate() {
                        target(kind, ordinal, index as u32, u64::from(id));
                    }
                }
            }
            for (ordinal, pointer) in self
                .slots(diplomacy, diplomacy::OWNED_WARGOALS)?
                .into_iter()
                .enumerate()
            {
                let handle = if pointer == 0 {
                    0
                } else {
                    self.check(pointer, GOAL, "native unused war goal type mismatch")?;
                    self.field(pointer, inventory::HANDLE)?
                };
                target(3, 0, ordinal as u32, handle);
            }
            let politics = self.political_status(owner.pointer)?;
            for (ordinal, object) in self
                .pointers(politics, inventory::ACTIVITIES)?
                .into_iter()
                .enumerate()
            {
                if self.pointer(object, 0)? != self.site(JUSTIFICATION)? {
                    continue;
                }
                let ordinal = ordinal as u32;
                for offset in [inventory::START, inventory::END] {
                    self.check(
                        object + offset - 8,
                        DATE,
                        "native war justification date mismatch",
                    )?;
                }
                justifications.push(WargoalJustificationRow {
                    country,
                    ordinal,
                    actor: self.field(object, inventory::ACTIVITY_SOURCE)?,
                    recipient: self.field(object, inventory::ACTIVITY_TARGET)?,
                    goal_type: self.war_goal_type(object, inventory::ACTIVITY_TYPE)?,
                    total_cost_raw: self.field(object, inventory::TOTAL_COST)?,
                    daily_cost_raw: self.field(object, inventory::DAILY_COST)?,
                    progress_raw: self.field(object, inventory::PROGRESS)?,
                    start: self.field(object, inventory::START)?,
                    end: self.field(object, inventory::END)?,
                    pay_upfront: self.field(object, inventory::PAY_UPFRONT)?,
                    threat_raw: self.field(object, inventory::THREAT)?,
                });
                let states = words(self, self.array(object, inventory::SELECTED_STATES, 4)?)?;
                for (index, state) in states.into_iter().enumerate() {
                    target(4, ordinal, index as u32, u64::from(state));
                }
            }
        }
        targets.sort_unstable_by_key(|row| (row.country, row.kind, row.goal, row.ordinal));
        Ok([
            TableRows::CountryWargoals(goals),
            TableRows::WargoalTargets(targets),
            TableRows::WargoalJustifications(justifications),
        ])
    }
}

impl Diplomacy<'_> {
    pub(super) fn resolve_war_goal(&self, row: &mut WarRelationGoalRow) -> Result<()> {
        let game = self.game;
        let Some(pointer) = creference_registry::resolve_linux(game, &game.image, row.handle)?
        else {
            return Ok(());
        };
        game.check(pointer, GOAL, "native war goal type mismatch")?;
        if game.field::<u64>(pointer, relation::HANDLE)? != row.handle {
            return Err("native war goal identity mismatch");
        }
        row.actor = game.field(pointer, relation::ACTOR)?;
        row.recipient = game.field(pointer, relation::RECIPIENT)?;
        self.slot(row.actor)?;
        self.slot(row.recipient)?;
        row.type_token = game.war_goal_type(pointer, relation::TYPE)?;
        let states = game.array(pointer, relation::STATES, 8)?;
        row.state_count = states.count;
        if states.count != 0 {
            row.first_state = game.war_goal_state(game.pointer(states.data, 0)?)?;
        }
        let targets = game.array(pointer, relation::COUNTRIES, 4)?;
        row.country_count = targets.count;
        if targets.count != 0 {
            row.first_country = game.field(targets.data, 0)?;
            self.slot(row.first_country)?;
        }
        row.resolved = 1;
        Ok(())
    }
}
