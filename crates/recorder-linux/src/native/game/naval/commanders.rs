use super::{Block, Game, Result, Rva};
use crate::native::game::{
    appearance::CHARACTER,
    equipment::entries,
    land::combat::commander as combat,
    modifiers::{FEATURE_FLAGS, Modifiers},
    politics::leaders,
};
use engine_native::{
    ccharacter, creference_registry, cunit_leader, modifier_definition as definition,
};
use engine_native_parts::{cunit_leader_skill as skill, cunit_leader_trait as traits};
use engine_native_politics::character_portrait_entry as portrait;
use replay_data::rows::{
    CombatCommanderPortraitEntry, CombatCommanderPresentation, CombatCommanderSkillDefinition,
    LandCombatCommanderLearningTrait, LandCombatCommanderPortraitModifier,
    LandCombatCommanderPortraitTooltip, NavalCommanderInputs, NavalShipModifierSource,
    NavalShipModifierTerm, Recorded,
};

const PORTRAITS: Rva = Rva(0x435f120);
const PORTRAIT_HOLDER: usize = 0x70;
const PORTRAIT_ARRAY: usize = 0x78;
const COUNTRY: usize = 0x60;
const GENDER: usize = 0x68;
const DIRECT_LEADER: usize = 0xc0;
const FALLBACK_LEADER: usize = 0x100;
pub(super) const NAVY_LEADER: Rva = Rva(0x43ebad0);
pub(super) const MODIFIER: Rva = Rva(0x447a178);
const HQ_SKILL_MODIFIER: usize = 0xc0;
const SKILL_MODIFIER: usize = 0x10;
const ACCUMULATOR: usize = 0x10;
const TOOLTIPS: usize = 0x68;
const DESCRIPTION: usize = 0x60;
const ATTACK: usize = 0xe70;
const DEFENSE: usize = 0xe80;
const MANEUVERING: usize = 0xe90;
const COORDINATION: usize = 0xea0;
const SKILL_OFFSETS: [usize; 4] = [ATTACK, DEFENSE, MANEUVERING, COORDINATION];

impl Game {
    fn commander_character(&self, handle: u64) -> Result<Option<usize>> {
        let Some(pointer) = creference_registry::resolve_linux(self, &self.image, handle)? else {
            return Ok(None);
        };
        if self.reference(pointer, CHARACTER, ccharacter::REFERENCE_TYPE)? != handle {
            return Err("native commander portrait character identity mismatch");
        }
        Ok(Some(pointer))
    }

    fn character_leader(&self, character: usize, fallback: u64) -> Result<Option<(u8, usize)>> {
        let direct = self.pointer(character, DIRECT_LEADER)?;
        if direct != 0 {
            return Ok(Some((1, direct)));
        }
        Ok(
            creference_registry::resolve_linux(self, &self.image, fallback)?
                .map(|pointer| (2, pointer)),
        )
    }

    pub(in crate::native::game) fn commander_presentation(
        &self,
        leader: usize,
    ) -> Result<CombatCommanderPresentation> {
        self.commander_handle(leader)?;
        let character = self.field(leader, leaders::CHARACTER)?;
        let mut row = CombatCommanderPresentation {
            character,
            ..Default::default()
        };
        let Some(pointer) = self.commander_character(character)? else {
            row.character_state = u8::from(character != 0);
            for (text, offset) in row
                .fallback_text
                .iter_mut()
                .zip(cunit_leader::PORTRAIT_STRINGS)
            {
                *text = self.text(leader + offset)?;
            }
            return Ok(row);
        };
        row.character_state = 2;
        row.character_country = self.field(pointer, COUNTRY)?;
        row.character_gender = self.field(pointer, GENDER)?;
        self.check(
            pointer + PORTRAIT_HOLDER,
            PORTRAITS,
            "native commander portraits type mismatch",
        )?;
        let entries = self.array(pointer, PORTRAIT_ARRAY, portrait::STRIDE)?;
        for index in 0..entries.count {
            let entry = entries
                .element(index, portrait::STRIDE)
                .ok_or("invalid native commander portrait slot")?;
            let body = Block::<{ portrait::STRIDE }>::read(self, entry)?;
            row.portraits.push(CombatCommanderPortraitEntry {
                role: body.field(portrait::ROLE)?,
                size: body.field(portrait::SIZE)?,
                is_set: body.field(8)?,
                kind: body.field(portrait::KIND)?,
                text: body.text(self, entry, portrait::IDENTITY)?,
            });
        }
        row.character_fallback_leader = self.field(pointer, FALLBACK_LEADER)?;
        if let Some((source, role)) =
            self.character_leader(pointer, row.character_fallback_leader)?
        {
            row.character_role_source = source;
            row.character_role_leader = self.commander_handle(role)?;
            row.role_traits = self.combat_commander_traits(role)?;
        }
        Ok(row)
    }

    pub(super) fn naval_influence(&self, reference: u64) -> Result<Option<[usize; 4]>> {
        let Some(character) = self.commander_character(reference)? else {
            return Ok(None);
        };
        let Some((_, leader)) =
            self.character_leader(character, self.field(character, FALLBACK_LEADER)?)?
        else {
            return Ok(None);
        };
        self.commander_handle(leader)?;
        if self.field::<i32>(leader, leaders::CATEGORY)? != 2 {
            return Ok(None);
        }
        let mut sources = [0; 4];
        for (source, offset) in sources
            .iter_mut()
            .zip([ATTACK, DEFENSE, COORDINATION, MANEUVERING])
        {
            let skill = self.pointer(leader, offset)?;
            self.check(
                skill,
                leaders::SKILL_TYPE,
                "native naval influence skill type mismatch",
            )?;
            *source = skill + HQ_SKILL_MODIFIER;
        }
        Ok(Some(sources))
    }

    pub(super) fn naval_influence_sources(
        &self,
        headquarters: &[u64],
    ) -> Result<Vec<NavalShipModifierSource>> {
        let mut rows = Vec::new();
        if headquarters.is_empty() {
            return Ok(rows);
        }
        let definitions = Modifiers::read(self)?;
        for (index, &reference) in headquarters.iter().enumerate() {
            let Some(sources) = self.naval_influence(reference)? else {
                continue;
            };
            for (scope, modifier) in (12..).zip(sources) {
                let terms = self
                    .commander_modifiers(&definitions, modifier, scope)?
                    .into_iter()
                    .map(|term| NavalShipModifierTerm {
                        key: term.id,
                        raw: term.value,
                        metadata_flags: term.metadata_flags,
                        feature_selector: term.feature_selector,
                    })
                    .collect();
                rows.push(NavalShipModifierSource {
                    scope,
                    index: index as u32,
                    reference,
                    terms,
                    ..Default::default()
                });
            }
        }
        Ok(rows)
    }

    pub(super) fn naval_commander(&self, handle: u64) -> Result<Option<NavalCommanderInputs>> {
        let Some(leader) = creference_registry::resolve_linux(self, &self.image, handle)? else {
            return Ok(None);
        };
        self.check(
            leader,
            NAVY_LEADER,
            "native naval combat leader type mismatch",
        )?;
        if self.commander_handle(leader)? != handle {
            return Err("native naval combat commander identity mismatch");
        }
        let definitions = Modifiers::read(self)?;
        let threshold = self.site(combat::LEARNING_THRESHOLD)?;
        self.check(
            threshold + 8,
            combat::LEARNING_REGISTRATION,
            "native naval trait threshold mismatch",
        )?;
        let mut row = NavalCommanderInputs {
            commander: handle,
            country: self.field(leader, cunit_leader::COUNTRY)?,
            category: self.field(leader, leaders::CATEGORY)?,
            experience: self.field(leader, leaders::EXPERIENCE)?,
            name: self.text(leader + cunit_leader::NAME)?,
            description: self.text(leader + DESCRIPTION)?,
            presentation: self.commander_presentation(leader)?,
            traits: self.combat_commander_traits(leader)?,
            timed_traits: Recorded::Value(self.combat_timed_traits(leader)?),
            learning_threshold: self.field(threshold, 0)?,
            modifier_feature_flags: self.field(self.site(FEATURE_FLAGS)?, 0)?,
            modifier_callback_kind: definitions.eligibility,
            ..Default::default()
        };
        let mut cache = leaders::Traits::default();
        row.learning_traits = entries::<16, _>(
            self,
            self.array(leader, leaders::TRAIT_PROGRESS, 16)?,
            |entry| {
                let pointer = entry.pointer(0)?;
                let (token_id, definition_ordinal) = cache.read(self, pointer)?;
                Ok(LandCombatCommanderLearningTrait {
                    token_id,
                    definition_ordinal,
                    required_experience: self.field(pointer, combat::TRAIT_REQUIRED)?,
                    experience: entry.field(8)?,
                    token: self.text(pointer + traits::TOKEN)?,
                })
            },
        )?;
        for (source, offset) in std::iter::once(leaders::SKILL)
            .chain(SKILL_OFFSETS)
            .enumerate()
        {
            let skill = self.pointer(leader, offset)?;
            row.skill_definitions[source] = self.combat_skill_definition(skill)?;
            if skill != 0 {
                let modifier = skill + SKILL_MODIFIER;
                row.modifiers.extend(self.commander_modifiers(
                    &definitions,
                    modifier,
                    source as u8,
                )?);
                self.commander_tooltips(modifier, source as u8, &mut row.tooltips)?;
            }
        }
        row.skills[0] = row.skill_definitions[0].level;
        for (index, value) in row.skills[1..].iter_mut().enumerate() {
            *value = self.field(leader, leaders::NAVY_SKILLS + index * 16)?;
        }
        row.next_skill = self.combat_next_skill(row.skills[0], row.category)?;
        Ok(Some(row))
    }

    pub(in crate::native::game) fn combat_skill_definition(
        &self,
        pointer: usize,
    ) -> Result<CombatCommanderSkillDefinition> {
        if pointer == 0 {
            return Ok(CombatCommanderSkillDefinition::default());
        }
        let class = self.pointer(pointer, 0)?;
        if class != self.site(leaders::SKILL_TYPE)? && class != self.site(combat::NULL_SKILL)? {
            return Err("native combat commander skill definition type mismatch");
        }
        Ok(CombatCommanderSkillDefinition {
            present: 1,
            valid: self.field(pointer, skill::VALID)?,
            level: self.field(pointer, leaders::LEVEL)?,
            required_experience: self.field(pointer, combat::SKILL_REQUIRED)?,
            category: self.field(pointer, combat::SKILL_CATEGORY)?,
        })
    }

    pub(in crate::native::game) fn combat_next_skill(
        &self,
        level: i32,
        category: i32,
    ) -> Result<CombatCommanderSkillDefinition> {
        if !(0..4).contains(&category) {
            return Err("native combat commander category invalid");
        }
        let db = self.pointer(self.site(combat::SKILL_DATABASE)?, 0)?;
        self.check(
            db,
            combat::DATABASE_TYPE,
            "native commander skill database type mismatch",
        )?;
        let list = self.array(db, 0xe8 + category as usize * 0x18, 8)?;
        let next = level.wrapping_add(1) as u32;
        let key = if next < list.count { next } else { 0 };
        let entry = list
            .element(key, 8)
            .ok_or("invalid native next skill entry")?;
        self.combat_skill_definition(self.pointer(entry, 0)?)
    }

    pub(in crate::native::game) fn commander_modifiers(
        &self,
        definitions: &Modifiers,
        modifier: usize,
        source: u8,
    ) -> Result<Vec<LandCombatCommanderPortraitModifier>> {
        self.check(
            modifier,
            MODIFIER,
            "native commander modifier type mismatch",
        )?;
        let values = self.array(modifier, ACCUMULATOR, 16)?;
        let mut previous = 0;
        entries::<16, _>(self, values, |entry| {
            let id = entry.field(0)?;
            if id <= previous {
                return Err("native commander modifier keys invalid");
            }
            previous = id;
            let (_, metadata) = definitions.row(self, id)?;
            Ok(LandCombatCommanderPortraitModifier {
                source,
                id,
                value: entry.field(8)?,
                metadata_flags: metadata.field(definition::FLAGS)?,
                category_mask: metadata.field(definition::CATEGORY_MASK)?,
                feature_selector: metadata.field(definition::FEATURE_SELECTOR)?,
            })
        })
    }

    pub(in crate::native::game) fn commander_tooltips(
        &self,
        modifier: usize,
        source: u8,
        rows: &mut Vec<LandCombatCommanderPortraitTooltip>,
    ) -> Result<()> {
        let header = Block::<17>::read(self, modifier + ACCUMULATOR + TOOLTIPS)?;
        let data = header.pointer(0)?;
        let count = header.field::<u32>(8)?;
        let capacity = header.field::<u32>(12)?;
        if count > capacity || (data == 0 && count != 0) {
            return Err("native commander tooltip header invalid");
        }
        if count == 0 {
            return Ok(());
        }
        let span = capacity
            .checked_add(u32::from(header.field::<u8>(16)?))
            .and_then(|value| value.checked_add(1))
            .ok_or("native commander tooltip span overflow")?;
        let first = rows.len();
        for bucket in 0..span {
            let address = data
                .checked_add(bucket as usize * 0x28)
                .ok_or("native commander tooltip offset overflow")?;
            let entry = Block::<0x28>::read(self, address)?;
            match entry.field::<u8>(4)? {
                0 => continue,
                255 => return Err("native commander tooltip premature sentinel"),
                _ => {}
            }
            rows.push(LandCombatCommanderPortraitTooltip {
                source,
                bucket,
                key: entry.field(0)?,
                text: entry.text(self, address, 8)?,
            });
        }
        if rows.len() - first != count as usize {
            return Err("native commander tooltip count mismatch");
        }
        Ok(())
    }
}
