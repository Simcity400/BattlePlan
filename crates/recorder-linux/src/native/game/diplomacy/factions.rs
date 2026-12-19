use super::super::{DATE, appearance::CHARACTER, cores::words, resources};
use super::{Block, Game, Result, Rva, Snapshot, TableId, TableRows};
use engine_native::{
    cadvisor, ccharacter, cdoctrine_folder_template as folder,
    cdoctrine_sharing_status as doctrine, cfaction, cfaction_goal_status as goals,
    cfaction_theater_manager as theatre, creference_registry,
    ctechnology_sharing_faction as sharing,
};
use engine_native_parts::{carmy_manpower_values, modifier_entry as entry};
use engine_native_politics::{cfaction_program_status as programs, cfaction_rule_status as rules};
use engine_resources::cstrategic_resource_pool as pool;
use engine_stability::{cfaction_upgrade_status as upgrades, cmodifier};
use replay_data::rows::{
    FactionAdvisorModifierRow, FactionAdvisorRow, FactionDoctrineRow, FactionGoalEntryRow,
    FactionGoalStatusRow, FactionManpowerRow, FactionMinimumUpgradeRow, FactionProgramRow,
    FactionProjectionRow, FactionResearchRow, FactionResourceRow, FactionRuleRow,
    FactionTheatreRow, FactionUnlockRow, FactionVariableRow, Recorded,
};

const RULE_STATUS: Rva = Rva(0x436b558);
const RULE: Rva = Rva(0x436b408);
const PROGRAM_STATUS: Rva = Rva(0x436ce80);
const MANPOWER: Rva = Rva(0x4363cf0);
const GOAL_STATUS: Rva = Rva(0x436a9c0);
const GOAL: Rva = Rva(0x436a878);
const THEATRE_MANAGER: Rva = Rva(0x436cef8);
const UPGRADE_STATUS: Rva = Rva(0x436cd40);
const RESEARCH_SHARING: Rva = Rva(0x436cdb8);
const DOCTRINE_SHARING: Rva = Rva(0x436cff8);
const DOCTRINE_FOLDER: Rva = Rva(0x4375f20);
const ADVISOR: Rva = Rva(0x435f748);
const MODIFIER: Rva = Rva(0x447a178);

const ICON: usize = 0x538;
const RULES: usize = 0x560;
const SELECTED_RULES: usize = 0x48;
const GOALS: usize = 0x5f0;
const GOAL_STRIDE: usize = 0x530;
const GOAL_PROGRESS: usize = 0x510;
const GOAL_DATE: usize = 0x518;
const PROGRAMS: usize = 0x798;
const PROJECTION_TOTAL: usize = 0x7e8;
const UPGRADES: usize = 0x808;
const MINIMUM: usize = 0x08;
const RESEARCH: usize = 0x20;
const DOCTRINE: usize = 0x70;
const UPGRADE_OWNER: usize = 0xa8;
const ADVISOR_SLOTS: usize = 0x90;
const ADVISOR_STRIDE: usize = 0x188;
const SLOT_MODIFIER: usize = 0xd8;
const MANPOWER_POOL: usize = 0x8b8;
const RESOURCE_POOL: usize = 0x8d8;
const THEATRES: usize = 0x9b8;
const RESEARCH_UNLOCKED: usize = 0x9f8;
const MANPOWER_UNLOCKED: usize = 0x9f9;
const VARIABLES: usize = 0xa00;

type Roster = [(u64, usize)];

impl Game {
    pub(super) fn faction_details(
        &self,
        system: usize,
        factions: &Roster,
        snapshot: &mut Snapshot,
    ) {
        snapshot.record(TableId::FactionRules, self.faction_rules(factions));
        snapshot.record(TableId::FactionPrograms, self.faction_programs(factions));
        snapshot.record(TableId::FactionManpower, self.faction_manpower(factions));
        snapshot.record(TableId::FactionUnlocks, self.faction_unlocks(factions));
        snapshot.record(TableId::FactionTheatres, self.faction_theatres(factions));
        snapshot.record(TableId::FactionAdvisors, self.faction_advisors(factions));
        snapshot.record(
            TableId::FactionAdvisorModifiers,
            self.faction_advisor_modifiers(factions),
        );
        snapshot.record(TableId::FactionVariables, self.faction_variables(factions));
        snapshot.record(TableId::FactionResearch, self.faction_research(factions));
        snapshot.record(TableId::FactionDoctrine, self.faction_doctrine(factions));
        snapshot.record(
            TableId::FactionMinimumUpgrades,
            self.faction_minimum_upgrades(factions),
        );
        snapshot.record(
            TableId::FactionProjection,
            self.faction_projection(factions),
        );
        snapshot.record(
            TableId::FactionResources,
            self.faction_resources(system, factions),
        );
        snapshot.group(
            [TableId::FactionGoalStatus, TableId::FactionGoalEntries],
            self.faction_goals(factions),
        );
    }

    fn faction_variables(&self, factions: &Roster) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(faction, object) in factions {
            let store = self.variables(object + VARIABLES)?;
            rows.push(FactionVariableRow {
                faction,
                seed: Some(store.seed),
                ..Default::default()
            });
            for (index, variable) in store.entries.into_iter().enumerate() {
                rows.push(FactionVariableRow {
                    faction,
                    ordinal: index as u32 + 1,
                    name: variable.name,
                    value_raw: variable.value_raw,
                    seed: None,
                });
            }
        }
        Ok(TableRows::FactionVariables(rows))
    }

    fn faction_resources(&self, system: usize, factions: &Roster) -> Result<TableRows> {
        let mut rows = Vec::new();
        let global = (0, system + cfaction::system::EXTRACTED_RESOURCES);
        let pools = factions
            .iter()
            .map(|&(id, object)| (id, object + RESOURCE_POOL));
        for (faction, pointer) in std::iter::once(global).chain(pools) {
            self.check(
                pointer,
                resources::POOL,
                "native faction resource pool type mismatch",
            )?;
            let values = self.array(pointer, pool::VALUES, pool::VALUE_STRIDE)?;
            for ordinal in 0..values.count {
                let item = values
                    .element(ordinal, pool::VALUE_STRIDE)
                    .ok_or("native faction resource outside array")?;
                let amount = Block::<12>::read(self, item)?;
                rows.push(FactionResourceRow {
                    faction,
                    ordinal,
                    token: amount.field(pool::TOKEN)?,
                    raw: amount.field(pool::VALUE)?,
                });
            }
        }
        Ok(TableRows::FactionResources(rows))
    }

    fn faction_projection(&self, factions: &Roster) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(factions.len());
        for &(faction, object) in factions {
            let totals = Block::<24>::read(self, object + PROJECTION_TOTAL)?;
            rows.push(FactionProjectionRow {
                faction,
                projection_raw: totals.field(0)?,
                influence_raw: totals.field(8)?,
                effects_raw: totals.field(16)?,
                ..Default::default()
            });
        }
        Ok(TableRows::FactionProjection(rows))
    }

    fn faction_upgrade_status(&self, object: usize) -> Result<usize> {
        let status = object + UPGRADES;
        self.check(
            status,
            UPGRADE_STATUS,
            "native faction upgrade status type mismatch",
        )?;
        if self.pointer(status, UPGRADE_OWNER)? != object {
            return Err("native faction upgrade owner mismatch");
        }
        Ok(status)
    }

    fn faction_research(&self, factions: &Roster) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(faction, object) in factions {
            let sharing = self.faction_upgrade_status(object)? + RESEARCH;
            self.check(
                sharing,
                RESEARCH_SHARING,
                "native faction research type mismatch",
            )?;
            if self.pointer(sharing, sharing::OWNER)? != object {
                return Err("native faction research owner mismatch");
            }
            rows.push(FactionResearchRow {
                faction,
                scientist_base_raw: self.field(sharing, sharing::BASE)?,
                countries: words(self, self.array(sharing, sharing::COUNTRIES, 4)?)?,
                ..Default::default()
            });
            let bonuses = self.array(sharing, sharing::BONUSES, 8)?;
            for index in 0..bonuses.count {
                let item = bonuses
                    .element(index, 8)
                    .ok_or("native faction research bonus outside array")?;
                rows.push(FactionResearchRow {
                    faction,
                    ordinal: index + 1,
                    bonus_raw: self.field(item, 0)?,
                    ..Default::default()
                });
            }
        }
        Ok(TableRows::FactionResearch(rows))
    }

    fn faction_doctrine(&self, factions: &Roster) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(faction, object) in factions {
            let sharing = self.faction_upgrade_status(object)? + DOCTRINE;
            self.check(
                sharing,
                DOCTRINE_SHARING,
                "native faction doctrine sharing type mismatch",
            )?;
            for (ordinal, pointer) in self
                .pointers(sharing, doctrine::FOLDERS)?
                .into_iter()
                .enumerate()
            {
                self.check(
                    pointer,
                    DOCTRINE_FOLDER,
                    "native faction doctrine folder type mismatch",
                )?;
                rows.push(FactionDoctrineRow {
                    faction,
                    ordinal: ordinal as u32,
                    token: self.field(pointer, folder::TOKEN)?,
                });
            }
        }
        Ok(TableRows::FactionDoctrine(rows))
    }

    fn faction_minimum_upgrades(&self, factions: &Roster) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(faction, object) in factions {
            let status = self.faction_upgrade_status(object)?;
            let upgrades = self.faction_upgrades(status + MINIMUM)?;
            for (ordinal, upgrade) in upgrades.into_iter().enumerate() {
                rows.push(FactionMinimumUpgradeRow {
                    faction,
                    ordinal: ordinal as u32,
                    group: upgrade.group,
                    token: upgrade.token,
                });
            }
        }
        Ok(TableRows::FactionMinimumUpgrades(rows))
    }

    fn faction_rules(&self, factions: &Roster) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(faction, object) in factions {
            let status = object + RULES;
            self.check(
                status,
                RULE_STATUS,
                "native faction rule status type mismatch",
            )?;
            if self.pointer(status, rules::OWNER)? != object {
                return Err("native faction rule owner mismatch");
            }
            for (ordinal, rule) in self
                .pointers(status, SELECTED_RULES)?
                .into_iter()
                .enumerate()
            {
                self.check(rule, RULE, "native faction rule type mismatch")?;
                rows.push(FactionRuleRow {
                    faction,
                    ordinal: ordinal as u32,
                    token: self.field(rule, rules::DEFINITION_TOKEN)?,
                });
            }
        }
        Ok(TableRows::FactionRules(rows))
    }

    fn faction_programs(&self, factions: &Roster) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(faction, object) in factions {
            let status = object + PROGRAMS;
            self.check(
                status,
                PROGRAM_STATUS,
                "native faction program status type mismatch",
            )?;
            let list = self.array(status, programs::PROGRAMS, 8)?;
            for ordinal in 0..list.count {
                let slot = list
                    .element(ordinal, 8)
                    .ok_or("native faction program outside array")?;
                rows.push(FactionProgramRow {
                    faction,
                    ordinal,
                    reference: self.field(slot, 0)?,
                });
            }
        }
        Ok(TableRows::FactionPrograms(rows))
    }

    fn faction_unlocks(&self, factions: &Roster) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(factions.len());
        for &(faction, object) in factions {
            rows.push(FactionUnlockRow {
                faction,
                research: self.field(object, RESEARCH_UNLOCKED)?,
                manpower: self.field(object, MANPOWER_UNLOCKED)?,
            });
        }
        Ok(TableRows::FactionUnlocks(rows))
    }

    fn faction_manpower(&self, factions: &Roster) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(faction, object) in factions {
            let pool = object + MANPOWER_POOL;
            self.check(pool, MANPOWER, "native faction manpower type mismatch")?;
            let list = self.array(pool, carmy_manpower_values::DATA, 8)?;
            for ordinal in 0..list.count {
                let item = list
                    .element(ordinal, 8)
                    .ok_or("native faction contribution outside array")?;
                rows.push(FactionManpowerRow {
                    faction,
                    ordinal,
                    country: self.field(item, 0)?,
                    value: self.field(item, 4)?,
                });
            }
        }
        Ok(TableRows::FactionManpower(rows))
    }

    fn faction_theatres(&self, factions: &Roster) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(faction, object) in factions {
            let manager = object + THEATRES;
            self.check(
                manager,
                THEATRE_MANAGER,
                "native faction theatre manager type mismatch",
            )?;
            if self.pointer(manager, theatre::OWNER)? != object {
                return Err("native faction theatre owner mismatch");
            }
            let theatres = self.array(manager, theatre::THEATRES, theatre::THEATRE_STRIDE)?;
            let icon = self.text(object + ICON)?;
            for ordinal in 0..theatres.count {
                let item = theatres
                    .element(ordinal, theatre::THEATRE_STRIDE)
                    .ok_or("native faction theatre outside array")?;
                let list = |offset| words(self, self.array(item, offset, 4)?);
                let countries = list(theatre::COUNTRIES)?;
                let commander: u64 = self.field(item, theatre::COMMANDER)?;
                rows.push(FactionTheatreRow {
                    faction,
                    ordinal,
                    icon: icon.clone(),
                    regions: list(theatre::REGIONS)?,
                    country_count: countries.len() as u32,
                    hidden_for: list(theatre::HIDDEN_FOR)?,
                    name: Recorded::Value(self.text(item + theatre::NAME)?),
                    owner: Recorded::Value(self.field(item, theatre::THEATRE_OWNER)?),
                    commander: Recorded::Value((commander != 0).then_some(commander)),
                    countries: Recorded::Value(countries),
                });
            }
        }
        Ok(TableRows::FactionTheatres(rows))
    }

    fn faction_advisors(&self, factions: &Roster) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(faction, object) in factions {
            let status = self.faction_upgrade_status(object)?;
            let slots = self.array(status, ADVISOR_SLOTS, ADVISOR_STRIDE)?;
            for ordinal in 0..slots.count {
                let slot = slots
                    .element(ordinal, ADVISOR_STRIDE)
                    .ok_or("native faction advisor slot outside array")?;
                let pointer = self.pointer(slot, 0)?;
                if pointer != 0 {
                    self.check(pointer, ADVISOR, "native faction advisor type mismatch")?;
                    rows.push(FactionAdvisorRow {
                        faction,
                        ordinal,
                        token: self.text(pointer + cadvisor::IDEA_TOKEN)?,
                    });
                }
            }
        }
        Ok(TableRows::FactionAdvisors(rows))
    }

    fn faction_advisor_character(&self, pointer: usize) -> Result<Option<u64>> {
        if pointer == 0 {
            return Ok(None);
        }
        self.check(pointer, ADVISOR, "native faction advisor type mismatch")?;
        let character = self.pointer(pointer, cadvisor::CHARACTER)?;
        self.check(
            character,
            CHARACTER,
            "native faction advisor character type mismatch",
        )?;
        let handle = self.field(character, ccharacter::TYPE)?;
        if creference_registry::resolve_linux(self, &self.image, handle)? != Some(character) {
            return Err("native faction advisor character reference mismatch");
        }
        Ok(Some(handle))
    }

    fn faction_advisor_modifiers(&self, factions: &Roster) -> Result<TableRows> {
        let mut rows = Vec::new();
        let unset = self.faction_date(self.site(engine_sites::linux::UNSET_SPYMASTER_DATE)?)?;
        for &(faction, object) in factions {
            let status = self.faction_upgrade_status(object)?;
            let slots = self.array(status, ADVISOR_SLOTS, ADVISOR_STRIDE)?;
            for slot in 0..slots.count {
                let address = slots
                    .element(slot, ADVISOR_STRIDE)
                    .ok_or("native faction advisor slot outside array")?;
                let date = self.faction_date(address + upgrades::SLOT_SPYMASTER_DATE)?;
                let first = rows.len();
                rows.push(FactionAdvisorModifierRow {
                    faction,
                    slot,
                    country: self.field(address, upgrades::SLOT_COUNTRY)?,
                    character: self.faction_advisor_character(
                        self.pointer(address, upgrades::SLOT_ADVISOR)?,
                    )?,
                    date,
                    date_present: u8::from(date != unset),
                    ..Default::default()
                });
                for (kind, offset) in [(1, upgrades::SLOT_SPYMASTER_MODIFIER), (3, SLOT_MODIFIER)] {
                    let modifier = address + offset;
                    self.check(
                        modifier,
                        MODIFIER,
                        "native faction advisor modifier type mismatch",
                    )?;
                    rows.push(FactionAdvisorModifierRow {
                        faction,
                        slot,
                        ordinal: (rows.len() - first) as u32,
                        kind,
                        name: self.text(modifier + cmodifier::DISPLAY_NAME)?,
                        ..Default::default()
                    });
                    let entries = self.array(modifier, cmodifier::ACCUMULATOR, entry::STRIDE)?;
                    for index in 0..entries.count {
                        let item = entries
                            .element(index, entry::STRIDE)
                            .ok_or("native advisor modifier outside array")?;
                        let value = Block::<{ entry::STRIDE }>::read(self, item)?;
                        rows.push(FactionAdvisorModifierRow {
                            faction,
                            slot,
                            ordinal: (rows.len() - first) as u32,
                            kind: kind + 1,
                            modifier: value.field(entry::KEY)?,
                            raw: value.field(entry::VALUE)?,
                            ..Default::default()
                        });
                    }
                }
            }
        }
        Ok(TableRows::FactionAdvisorModifiers(rows))
    }

    pub(super) fn faction_goal_token(&self, pointer: usize) -> Result<Option<u32>> {
        if pointer == 0 {
            return Ok(None);
        }
        self.check(pointer, GOAL, "native faction goal type mismatch")?;
        self.field(pointer, goals::DEFINITION_TOKEN).map(Some)
    }

    fn faction_date(&self, date: usize) -> Result<i32> {
        self.check(date, DATE, "native faction date type mismatch")?;
        self.field(date, 8)
    }

    fn faction_goals(&self, factions: &Roster) -> Result<[TableRows; 2]> {
        let mut headers = Vec::new();
        let mut entries = Vec::new();
        for &(faction, object) in factions {
            let status = object + GOALS;
            self.check(
                status,
                GOAL_STATUS,
                "native faction goal status type mismatch",
            )?;
            if self.pointer(status, goals::OWNER)? != object {
                return Err("native faction goal owner mismatch");
            }
            headers.push(FactionGoalStatusRow {
                faction,
                manifest: self.faction_goal_token(self.pointer(status, goals::MANIFEST)?)?,
            });
            let list = self.array(status, goals::GOALS, GOAL_STRIDE)?;
            for ordinal in 0..list.count {
                let goal = list
                    .element(ordinal, GOAL_STRIDE)
                    .ok_or("native faction goal outside array")?;
                let token = self
                    .faction_goal_token(self.pointer(goal, goals::GOAL_DEFINITION)?)?
                    .ok_or("missing native faction goal definition")?;
                entries.push(FactionGoalEntryRow {
                    faction,
                    kind: 0,
                    ordinal,
                    token: Some(token),
                    status: self.field(goal, goals::GOAL_STATUS)?,
                    progress_raw: self.field(goal, GOAL_PROGRESS)?,
                    active_sections: words(
                        self,
                        self.array(goal, goals::GOAL_PROGRESS_STATUS, 4)?,
                    )?,
                    date: self.faction_date(goal + GOAL_DATE)?,
                    slots: 0,
                });
            }
            for (kind, offset) in [(1, goals::COMPLETED), (2, goals::CANCELLED)] {
                for (ordinal, pointer) in self.slots(status, offset)?.into_iter().enumerate() {
                    entries.push(FactionGoalEntryRow {
                        faction,
                        kind,
                        ordinal: ordinal as u32,
                        token: self.faction_goal_token(pointer)?,
                        ..Default::default()
                    });
                }
            }
            let slots = words(self, self.array(status, goals::EXTRA_SLOTS, 4)?)?;
            for (ordinal, value) in slots.into_iter().enumerate() {
                entries.push(FactionGoalEntryRow {
                    faction,
                    kind: 3,
                    ordinal: ordinal as u32,
                    slots: value as i32,
                    ..Default::default()
                });
            }
            let dates = self.array(status, goals::TERM_DATES, goals::DATE_STRIDE)?;
            for ordinal in 0..dates.count {
                let date = dates
                    .element(ordinal, goals::DATE_STRIDE)
                    .ok_or("native faction term date outside array")?;
                entries.push(FactionGoalEntryRow {
                    faction,
                    kind: 4,
                    ordinal,
                    date: self.faction_date(date)?,
                    ..Default::default()
                });
            }
        }
        Ok([
            TableRows::FactionGoalStatus(headers),
            TableRows::FactionGoalEntries(entries),
        ])
    }
}
