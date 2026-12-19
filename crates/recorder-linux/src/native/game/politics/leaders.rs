mod operatives;

use super::super::{
    COUNTRY, CURRENT_GAME, appearance::ORIGINAL_TAG, equipment::visit_entries, read_blocks,
};
use super::characters::{Character, TEMPLATE, TEMPLATE_POINTER};
use super::{Block, Country, Game, Recorded, Result, Snapshot, TableRows};
use engine_land_inputs::{active_ability_record as ability, cability};
use engine_native::{
    ccharacter, ccountry, cgame_state, corders_group as group, cunit_leader as leader,
};
use engine_native_parts::{cunit_leader_skill as skill, cunit_leader_trait as traits};
use engine_sites::Rva;
use replay_data::rows::{
    ActiveAbilityRow, LeaderPortraitPathRow, LeaderPortraitRow, ScientistTemplateOrigin, TableId,
    UnitLeaderRow, UnitLeaderTraitExperienceRow, UnitLeaderTraitRow,
};
use std::collections::{BTreeMap, HashMap};

const BASE_LEADER: Rva = Rva(0x43eb880);
const ARMY_LEADER: Rva = Rva(0x43eb9a8);
const NAVY_LEADER: Rva = Rva(0x43ebad0);
const OPERATIVE: Rva = Rva(0x43ebc48);
pub(in crate::native::game) const CHARACTER: usize = 0xe48;
const ACTIVE_ABILITIES: usize = 0x1558;
pub(super) const ABILITY: Rva = Rva(0x4423308);
const DIVISION_COUNT: usize = 0x18;
const COOLDOWN_HOURS: usize = 0xac;

impl Game {
    fn unit_leader_kind(&self, class: usize) -> Result<u8> {
        if class == self.site(ARMY_LEADER)? {
            Ok(leader::KIND_ARMY)
        } else if class == self.site(NAVY_LEADER)? {
            Ok(leader::KIND_NAVY)
        } else if class == self.site(OPERATIVE)? {
            Ok(leader::KIND_OPERATIVE)
        } else if class == self.site(BASE_LEADER)? {
            Ok(leader::KIND_BASE)
        } else {
            Err("native unit leader type mismatch")
        }
    }

    pub(in crate::native::game) fn commander_handle(&self, pointer: usize) -> Result<u64> {
        self.unit_leader_kind(self.pointer(pointer, 0)?)?;
        let handle = self.field::<u64>(pointer, leader::TYPE)?;
        if handle as u32 != leader::REFERENCE_TYPE {
            return Err("invalid native unit leader handle");
        }
        Ok(handle)
    }

    pub(super) fn active_abilities(
        &self,
        state: usize,
        countries: &[Country],
    ) -> Result<TableRows> {
        let regions = self.array(state, cgame_state::STRATEGIC_REGIONS, 8)?;
        let mut rows = Vec::new();
        for country in countries {
            let entries = self.array(country.pointer, ACTIVE_ABILITIES, ability::STRIDE)?;
            for ordinal in 0..entries.count {
                let address = entries
                    .element(ordinal, ability::STRIDE)
                    .ok_or("missing native active ability")?;
                let record = Block::<{ ability::STRIDE }>::read(self, address)?;
                let object = record.pointer(ability::DEFINITION)?;
                let definition = Block::<{ COOLDOWN_HOURS + 4 }>::read(self, object)?;
                if definition.pointer(0)? != self.site(ABILITY)? {
                    return Err("native ability definition type mismatch");
                }
                let caster = record.pointer(ability::CASTER)?;
                rows.push(ActiveAbilityRow {
                    country: country.id,
                    ordinal,
                    scope_country: record.field(ability::COUNTRY)?,
                    token: definition.text(self, object, cability::TOKEN)?,
                    caster: (caster != 0)
                        .then(|| self.commander_handle(caster))
                        .transpose()?,
                    strategic_region: self
                        .mission_region(record.pointer(ability::STRATEGIC_REGION)?, regions)?,
                    division_count: record.field(DIVISION_COUNT)?,
                    activation_hour: record.field(ability::ACTIVATION_HOUR)?,
                    phase: record.field(ability::PHASE)?,
                    allocate_cost: definition.field(cability::ALLOCATE_COST)?,
                    allocated_command_power: record.field(ability::ALLOCATED_COMMAND_POWER)?,
                    duration_hours: definition.field(cability::DURATION_HOURS)?,
                    cooldown_hours: definition.field(COOLDOWN_HOURS)?,
                    target_kind: definition.field(cability::TARGET_KIND)?,
                });
            }
        }
        Ok(TableRows::ActiveAbilities(rows))
    }

    pub(in crate::native::game) fn leader_portraits(
        &self,
        roots: &[group::Root],
        snapshot: &mut Snapshot,
    ) {
        let sources = self.hq_leaders(roots);
        let sources = sources.as_ref().map_err(|&reason| reason);
        snapshot.record(
            TableId::LeaderPortraits,
            sources.and_then(|rows| self.hq_portraits(rows)),
        );
        snapshot.record(
            TableId::LeaderPortraitPaths,
            sources.and_then(|rows| self.hq_portrait_paths(rows)),
        );
    }

    fn hq_leaders(&self, roots: &[group::Root]) -> Result<BTreeMap<u64, usize>> {
        let mut leaders = BTreeMap::new();
        for root in roots {
            if self.pointer(root.pointer(), group::HQ_PROVIDER)? == 0 {
                continue;
            }
            let pointer = self.pointer(root.pointer(), group::LEADER)?;
            if pointer == 0 {
                continue;
            }
            let handle = self.commander_handle(pointer)?;
            if leaders
                .insert(handle, pointer)
                .is_some_and(|previous| previous != pointer)
            {
                return Err("multiple native HQ leader pointers have the same identity");
            }
        }
        Ok(leaders)
    }

    fn hq_portraits(&self, leaders: &BTreeMap<u64, usize>) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(leaders.len());
        let [first, second, third] = leader::PORTRAIT_STRINGS;
        for (&leader, &pointer) in leaders {
            rows.push(LeaderPortraitRow {
                leader,
                character: self.field(pointer, CHARACTER)?,
                portrait_c0: self.text(pointer + first)?,
                portrait_e0: self.text(pointer + second)?,
                portrait_100: self.text(pointer + third)?,
            });
        }
        Ok(TableRows::LeaderPortraits(rows))
    }

    fn hq_portrait_paths(&self, leaders: &BTreeMap<u64, usize>) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(leaders.len());
        let state = self.pointer(self.site(CURRENT_GAME)?, 0)?;
        let slots = self.array(state, cgame_state::COUNTRIES, 8)?;
        let links = self.array(state, cgame_state::COUNTRY_LINKS, 4)?;
        let tags = self.array(state, cgame_state::COUNTRY_TAGS, 32)?;
        for (&leader, &pointer) in leaders {
            if self.field::<u64>(pointer, leader::TYPE)? != leader {
                return Err("native HQ leader changed during portrait capture");
            }
            let country = self.field::<u32>(pointer, leader::OWNER)?;
            let mut row = LeaderPortraitPathRow {
                leader,
                country,
                ..Default::default()
            };
            if country != 0 {
                let link = links
                    .element(country, 4)
                    .ok_or("native HQ leader country outside links")?;
                let slot = self.field::<u32>(link, 0)?;
                if slot != 0 {
                    let address = slots
                        .element(slot, 8)
                        .ok_or("native HQ leader country outside roster")?;
                    let owner = self.pointer(address, 0)?;
                    self.check(owner, COUNTRY, "native HQ leader country type mismatch")?;
                    let original = self.field::<i32>(owner, ORIGINAL_TAG)?;
                    row.tag_reference = if original > 0 {
                        original as u32
                    } else {
                        self.field(owner, ccountry::ID)?
                    };
                    let tag = tags
                        .element(row.tag_reference, 32)
                        .ok_or("native HQ portrait tag outside roster")?;
                    row.tag = self.text(tag)?;
                }
            }
            rows.push(row);
        }
        Ok(TableRows::LeaderPortraitPaths(rows))
    }
}

const UNIT_LEADER: usize = 0xc0;
pub(in crate::native::game) const TRAIT_DATA: usize = 0xcc8;
pub(in crate::native::game) const TIMED_TRAITS: usize = 0xce0;
pub(in crate::native::game) const TRAIT_PROGRESS: usize = 0xcf8;
pub(in crate::native::game) const TRAIT_FACTORS: usize = 0xd10;
pub(in crate::native::game) const TRAIT_TYPE: Rva = Rva(0x43ec440);
pub(in crate::native::game) const TRAIT_ORDINAL: usize = 0x854;
pub(in crate::native::game) const SKILL: usize = 0xd60;
pub(in crate::native::game) const SKILL_TYPE: Rva = Rva(0x43ec4a0);
pub(in crate::native::game) const LEVEL: usize = 0x198;
pub(in crate::native::game) const EXPERIENCE: usize = 0xd68;
pub(in crate::native::game) const CATEGORY: usize = 0xd7c;
const EXILE_COUNTRY: usize = 0xdd4;
const TEMPLATE_VISIBILITY: usize = 0xe50;
pub(in crate::native::game) const ARMY_SKILLS: usize = 0xe58;
pub(in crate::native::game) const NAVY_SKILLS: usize = 0xe68;
const FORMATION_REFERENCE: usize = 0xf48;
const CAPTURED: usize = 0xf59;
const DEPLOYMENT_COMMAND_POWER: usize = 0xf70;
const ROLE: Rva = Rva(0x435f7c0);
const TEMPLATE_ROLE: usize = 0x268;
const ROLE_VISIBLE: usize = 0x48;

struct Commander<'a> {
    character: &'a Character,
    pointer: usize,
    reference: u64,
    kind: u8,
    body: Block<{ TEMPLATE_VISIBILITY + 1 }>,
}

#[derive(Default)]
pub(in crate::native::game) struct Traits {
    definitions: HashMap<usize, (i32, i32)>,
}

impl Traits {
    pub(in crate::native::game) fn read(
        &mut self,
        game: &Game,
        pointer: usize,
    ) -> Result<(i32, i32)> {
        if let Some(&previous) = self.definitions.get(&pointer) {
            return Ok(previous);
        }
        game.check(pointer, TRAIT_TYPE, "native commander trait type mismatch")?;
        let pair = (
            game.field(pointer, traits::TOKEN_ID)?,
            game.field(pointer, TRAIT_ORDINAL)?,
        );
        self.definitions.insert(pointer, pair);
        Ok(pair)
    }
}

impl Game {
    pub(super) fn commanders(
        &self,
        characters: Result<&[Character]>,
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        let mut traits = Traits::default();
        snapshot.record(
            TableId::CharacterOperatives,
            characters.and_then(|roster| self.character_operatives(roster, &mut traits)),
        );
        let leaders = characters.and_then(|roster| self.commander_roster(roster));
        let leaders = leaders.as_deref().map_err(|&reason| reason);
        snapshot.record(
            TableId::UnitLeaders,
            leaders.and_then(|leaders| self.commander_rows(leaders)),
        );
        snapshot.record(
            TableId::UnitLeaderTraits,
            leaders.and_then(|leaders| self.commander_traits(leaders, &mut traits)),
        );
        snapshot.scheduled(TableId::UnitLeaderTraitExperience, hour, full, || {
            self.commander_progress(leaders?, &mut traits)
        });
    }

    fn commander_roster<'a>(&self, roster: &'a [Character]) -> Result<Vec<Commander<'a>>> {
        let pointers = roster
            .iter()
            .map(|row| row.body.pointer(UNIT_LEADER))
            .collect::<Result<Vec<_>>>()?;
        let mut commanders = Vec::new();
        read_blocks(self.pid, &pointers, |index, pointer, body| {
            let character = &roster[index];
            let kind = self.unit_leader_kind(body.pointer(0)?)?;
            let reference = body.field::<u64>(leader::TYPE)?;
            if reference as u32 != leader::REFERENCE_TYPE
                || body.field::<u32>(CHARACTER)? != ccharacter::REFERENCE_TYPE
                || body.field::<u32>(CHARACTER + 4)? != character.id
            {
                return Err("native commander belongs to another character");
            }
            commanders.push(Commander {
                character,
                pointer,
                kind,
                reference,
                body,
            });
            Ok(())
        })?;
        commanders.sort_unstable_by_key(|row| row.reference);
        if commanders
            .windows(2)
            .any(|pair| pair[0].reference == pair[1].reference)
        {
            return Err("duplicate native unit leader handle");
        }
        Ok(commanders)
    }

    fn commander_rows(&self, commanders: &[Commander<'_>]) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(commanders.len());
        for commander in commanders {
            let body = &commander.body;
            let pointer = commander.pointer;
            let kind = commander.kind;
            let category = body.field::<i32>(CATEGORY)?;
            let choice = body.pointer(leader::VISIBILITY_CHOICE)?;
            let template_visibility = body.0[TEMPLATE_VISIBILITY];
            let visibility = self
                .commander_visibility(commander.character, choice, template_visibility)
                .ok();
            let mut row = UnitLeaderRow {
                reference_type: commander.reference as u32,
                id: (commander.reference >> 32) as u32,
                character_type: ccharacter::REFERENCE_TYPE,
                character_id: commander.character.id,
                category,
                kind,
                inherited_text_a: body.text(self, pointer, leader::TOKEN)?,
                inherited_text_b: body.text(self, pointer, leader::NAME)?,
                owner: body.field(leader::OWNER)?,
                visibility_choice: u8::from(choice != 0),
                template_visibility,
                exile_country: Recorded::Value(body.field(EXILE_COUNTRY)?),
                codename: Recorded::Value(self.commander_codename(pointer, kind)?),
                formation_reference: Recorded::Value(None),
                deployment_command_power: Recorded::Value(None),
                visible_state: Recorded::Value(visibility.as_ref().map(|(state, _)| *state)),
                visible_origin: Recorded::Value(visibility.and_then(|(_, origin)| origin)),
                ..Default::default()
            };
            let skill = body.pointer(SKILL)?;
            if skill != 0 {
                let data = Block::<{ LEVEL + 12 }>::read(self, skill)?;
                if data.pointer(0)? != self.site(SKILL_TYPE)? {
                    return Err("native commander skill type mismatch");
                }
                row.skill_valid = data.0[skill::VALID];
                row.skill_status = if row.skill_valid == 0 { 1 } else { 2 };
                row.skill_level = data.field(LEVEL)?;
                row.skill_required_experience = data.field(LEVEL + 4)?;
                row.skill_category = data.field(LEVEL + 8)?;
            }
            if matches!(kind, leader::KIND_ARMY | leader::KIND_NAVY) {
                row.experience = body.field(EXPERIENCE)?;
                let offset = if kind == leader::KIND_ARMY {
                    ARMY_SKILLS
                } else {
                    NAVY_SKILLS
                };
                let components = Block::<52>(self.field(pointer, offset)?);
                for (i, value) in row.components.iter_mut().enumerate() {
                    *value = components.field(i * 16)?;
                }
            }
            if kind == leader::KIND_ARMY {
                row.captured = self.field(pointer, CAPTURED)?;
                if (category as u32) < 2 {
                    row.formation_reference =
                        Recorded::Value(Some(self.field(pointer, FORMATION_REFERENCE)?));
                    row.deployment_command_power =
                        Recorded::Value(Some(self.field(pointer, DEPLOYMENT_COMMAND_POWER)?));
                }
            }
            rows.push(row);
        }
        Ok(TableRows::UnitLeaders(rows))
    }

    fn commander_visibility(
        &self,
        character: &Character,
        mut role: usize,
        template_visibility: u8,
    ) -> Result<(u8, Option<ScientistTemplateOrigin>)> {
        if role == 0 && template_visibility != 0 {
            let template = character.body.pointer(TEMPLATE_POINTER)?;
            if template != 0 {
                self.check(
                    template,
                    TEMPLATE,
                    "native commander template type mismatch",
                )?;
                role = self.pointer(template, TEMPLATE_ROLE)?;
            }
        }
        if role == 0 {
            return Ok((UnitLeaderRow::NO_ROLE, None));
        }
        self.check(role, ROLE, "native commander role type mismatch")?;
        self.visible_origin(role + ROLE_VISIBLE)
    }

    fn commander_traits(
        &self,
        leaders: &[Commander<'_>],
        traits: &mut Traits,
    ) -> Result<TableRows> {
        let mut rows = Vec::new();
        for leader in leaders {
            for (ordinal, pointer) in self
                .pointers(leader.pointer, TRAIT_DATA)?
                .into_iter()
                .enumerate()
            {
                let (token_id, definition_ordinal) = traits.read(self, pointer)?;
                rows.push(UnitLeaderTraitRow {
                    leader_reference: leader.reference,
                    ordinal: ordinal as u32,
                    token_id,
                    definition_ordinal,
                    token: self.text(pointer + traits::TOKEN)?,
                });
            }
        }
        Ok(TableRows::UnitLeaderTraits(rows))
    }

    fn commander_progress(
        &self,
        leaders: &[Commander<'_>],
        traits: &mut Traits,
    ) -> Result<TableRows> {
        let mut rows = Vec::new();
        for leader in leaders {
            if !matches!(leader.kind, leader::KIND_ARMY | leader::KIND_NAVY) {
                continue;
            }
            for (list, offset) in [TRAIT_PROGRESS, TRAIT_FACTORS].into_iter().enumerate() {
                let records = self.array(leader.pointer, offset, 16)?;
                visit_entries::<16>(self, records, |ordinal, record| {
                    let (token_id, definition_ordinal) = traits.read(self, record.pointer(0)?)?;
                    rows.push(UnitLeaderTraitExperienceRow {
                        leader_reference: leader.reference,
                        list: list as u8,
                        ordinal,
                        token_id,
                        definition_ordinal,
                        experience: record.field(8)?,
                    });
                    Ok(())
                })?;
            }
        }
        Ok(TableRows::UnitLeaderTraitExperience(rows))
    }
}
