use super::*;
use replay_rows::value::value_struct;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct ProductionModifierTree {
    pub key: u32,
    pub nodes: Vec<ModifierBreakdownNode>,
    pub failure: Vec<u8>,
}
value_struct!(ProductionModifierTree { key: u32, nodes: Vec<ModifierBreakdownNode>, failure: Vec<u8> });
impl OpaqueValue for ProductionModifierTree {}

pub const CONSTRUCTION_BUILDING: u8 = 0;
pub const CONSTRUCTION_RAILWAY: u8 = 1;
pub const CONSTRUCTION_RAILWAY_GUN_REPAIR: u8 = 2;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct ConstructionFactoryUse {
    pub kind: u8,
    pub building_type: u32,
    pub repairing: bool,
    pub factories: i32,
}
value_struct!(ConstructionFactoryUse { kind: u8, building_type: u32, repairing: bool, factories: i32 });

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct CivilianFactorySinks {
    pub projects: Vec<ModifierBreakdownNode>,
    pub projects_failure: Vec<u8>,
    pub construction: Vec<ConstructionFactoryUse>,
    pub construction_failure: Vec<u8>,
}
value_struct!(CivilianFactorySinks { projects: Vec<ModifierBreakdownNode>, projects_failure: Vec<u8>, construction: Vec<ConstructionFactoryUse>, construction_failure: Vec<u8> });
opaque_value!(CivilianFactorySinks);

impl CivilianFactorySinks {
    pub fn check(&self) -> io::Result<()> {
        if !self.projects.is_empty() {
            if !self.projects_failure.is_empty() {
                return Err(invalid("failed national project sources retain partial nodes"));
            }
            check_tree(&self.projects)?;
        }
        if !self.construction.is_empty() && !self.construction_failure.is_empty() {
            return Err(invalid("failed construction factory read retains partial entries"));
        }
        if self.construction.iter().any(|entry| entry.factories <= 0 || entry.kind > CONSTRUCTION_RAILWAY_GUN_REPAIR) {
            return Err(invalid("construction factory entry holds no factories or an unknown kind"));
        }
        Ok(())
    }
}
