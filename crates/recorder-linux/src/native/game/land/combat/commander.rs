use super::{Game, Result, Rva};
use crate::native::game::{equipment::entries, politics::leaders};
use engine_native_parts::cunit_leader_trait as traits;
use game_base::fixed5::fraction;
use replay_data::rows::{
    LandCombatCommanderTimedTrait, LandCombatCommanderTrait, LandCombatLearningProgress,
    LandCombatSideInputs,
};

pub(in crate::native::game) const SKILL_DATABASE: Rva = Rva(0x454d4e0);
pub(in crate::native::game) const DATABASE_TYPE: Rva = Rva(0x43ec608);
pub(in crate::native::game) const NULL_SKILL: Rva = Rva(0x43ec7d0);
pub(in crate::native::game) const LEARNING_THRESHOLD: Rva = Rva(0x45a8a30);
pub(in crate::native::game) const LEARNING_REGISTRATION: Rva = Rva(0x4445af0);
const TRAIT_KIND: usize = 0x8c0;
const TRAIT_RELEVANT: usize = 0xa14;
pub(in crate::native::game) const TRAIT_REQUIRED: usize = 0x850;
pub(in crate::native::game) const SKILL_REQUIRED: usize = 0x19c;
pub(in crate::native::game) const SKILL_CATEGORY: usize = 0x1a0;

impl Game {
    pub(in crate::native::game) fn combat_commander_traits(
        &self,
        leader: usize,
    ) -> Result<Vec<LandCombatCommanderTrait>> {
        let mut cache = leaders::Traits::default();
        self.pointers(leader, leaders::TRAIT_DATA)?
            .into_iter()
            .map(|pointer| {
                let (token_id, definition_ordinal) = cache.read(self, pointer)?;
                Ok(LandCombatCommanderTrait {
                    token_id,
                    definition_ordinal,
                    kind: self.field(pointer, TRAIT_KIND)?,
                    relevant: self.field(pointer, TRAIT_RELEVANT)?,
                    token: self.text(pointer + traits::TOKEN)?,
                })
            })
            .collect()
    }

    pub(in crate::native::game) fn combat_timed_traits(
        &self,
        leader: usize,
    ) -> Result<Vec<LandCombatCommanderTimedTrait>> {
        let mut cache = leaders::Traits::default();
        entries::<16, _>(
            self,
            self.array(leader, leaders::TIMED_TRAITS, 16)?,
            |entry| {
                let (token_id, definition_ordinal) = cache.read(self, entry.pointer(0)?)?;
                Ok(LandCombatCommanderTimedTrait {
                    token_id,
                    definition_ordinal,
                    remaining_days: entry.field(8)?,
                })
            },
        )
    }

    pub(in crate::native::game) fn combat_learning_traits(
        &self,
        leader: usize,
    ) -> Result<Vec<LandCombatLearningProgress>> {
        let threshold = self.site(LEARNING_THRESHOLD)?;
        self.check(
            threshold + 8,
            LEARNING_REGISTRATION,
            "native combat trait threshold mismatch",
        )?;
        let threshold = self.field::<i64>(threshold, 0)?;
        let mut cache = leaders::Traits::default();
        let mut learning = entries::<16, _>(
            self,
            self.array(leader, leaders::TRAIT_PROGRESS, 16)?,
            |entry| {
                let pointer = entry.pointer(0)?;
                let (token_id, definition_ordinal) = cache.read(self, pointer)?;
                let needed = self.field::<i32>(pointer, TRAIT_REQUIRED)?;
                Ok(LandCombatLearningProgress {
                    token_id,
                    definition_ordinal,
                    progress: fraction(entry.field(8)?, i64::from(needed) * 100_000)?,
                    token: self.text(pointer + traits::TOKEN)?,
                })
            },
        )?;
        learning.retain(|row| row.progress > threshold);
        Ok(learning)
    }

    pub(in crate::native::game) fn combat_skill_progress(&self, leader: usize) -> Result<i64> {
        let pointer = self.pointer(leader, leaders::SKILL)?;
        self.check(
            pointer,
            leaders::SKILL_TYPE,
            "native combat commander skill mismatch",
        )?;
        let level = self.field::<i32>(pointer, leaders::LEVEL)?;
        let category = self.field::<i32>(leader, leaders::CATEGORY)?;
        if !(0..4).contains(&category) {
            return Err("native combat commander category invalid");
        }
        let database = self.pointer(self.site(SKILL_DATABASE)?, 0)?;
        self.check(
            database,
            DATABASE_TYPE,
            "native combat skill database type mismatch",
        )?;
        let list = self.array(database, 0xe8 + category as usize * 0x18, 8)?;
        let next = level.wrapping_add(1);
        let index = if next > 0 && (next as u32) < list.count {
            next as u32
        } else {
            0
        };
        let pointer = self.pointer(
            list.element(index, 8)
                .ok_or("native combat skill database empty")?,
            0,
        )?;
        if pointer == 0 || self.pointer(pointer, 0)? == self.site(NULL_SKILL)? {
            return Ok(LandCombatSideInputs::NO_PROGRESS);
        }
        self.check(
            pointer,
            leaders::SKILL_TYPE,
            "native combat next skill type mismatch",
        )?;
        if self.field::<u8>(pointer, 8)? == 0 {
            return Ok(LandCombatSideInputs::NO_PROGRESS);
        }
        if self.field::<i32>(pointer, SKILL_CATEGORY)? != category
            || self.field::<i32>(pointer, leaders::LEVEL)? != next
        {
            return Err("native combat next skill differs from database index");
        }
        let required = self.field::<i32>(pointer, SKILL_REQUIRED)?;
        fraction(
            self.field(leader, leaders::EXPERIENCE)?,
            i64::from(required) * 100_000,
        )
    }
}
