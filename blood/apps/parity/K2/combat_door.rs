
pub mod parity {
    #[cfg(feature = "test-support")]
    pub use super::family::parity::{GAME, made};
    pub fn experience_ratio(experience: i64, required: i32) -> i64 { super::experience_ratio(experience, required) }
    pub fn skill_progress(experience: i64, next: Option<engine_native_naval::naval_commander_inputs::SkillDefinition>, refused: bool) -> i64 { super::skill_progress(experience, next, refused) }
}
