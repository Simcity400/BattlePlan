use std::sync::Arc;

use engine_reference_values::modifier_keys::OUT_OF_POWER_IMPACT_FACTOR;
use replay_data::rows::ProductionModifierTree;

use crate::definitions::Definitions;
use crate::fold::In;

const ONE: i64 = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CivilianSpeed {
    pub unpowered: i64,
    pub powered: i64,
}

impl CivilianSpeed {
    pub fn read(definitions: &Definitions) -> Result<Self, String> {
        let define = |name: &str| definitions.define_fixed5("NProduction", name).map_err(|_| "The game's factory speed could not be read from the recording's game content".to_owned());
        Ok(Self { unpowered: define("BASE_FACTORY_SPEED")?, powered: define("POWERED_FACTORY_SPEED")? })
    }

    pub fn output(self, power_raw: i64, power_impact: i64) -> Option<i64> {
        let power = (power_impact.checked_add(ONE)?.checked_mul(power_raw)? / ONE).max(0);
        (power.checked_mul(self.powered.checked_sub(self.unpowered)?)? / ONE).checked_add(self.unpowered)
    }
}

pub type Output = Result<i64, Arc<str>>;

pub fn civilian_output(speed: &Result<CivilianSpeed, Arc<str>>, mods_in: &In<'_>, slot: u32, (power_col, trees_col): (usize, usize), who: &str) -> Output {
    let speed = speed.as_ref().map_err(Arc::clone)?;
    let power = mods_in.number(power_col, slot).ok_or_else(|| Arc::from(format!("The {who}'s power share was not recorded at this hour")))?;
    let trees = match mods_in.opaque::<Vec<ProductionModifierTree>>(trees_col, slot) {
        Some(Ok(trees)) => trees,
        Some(Err(_)) => return Err(Arc::from(format!("The {who}'s civilian factory output is not known"))),
        None => return Err(Arc::from(format!("The {who}'s production modifiers were not recorded at this hour"))),
    };
    let tree = trees.iter().find(|tree| tree.key == OUT_OF_POWER_IMPACT_FACTOR).ok_or_else(|| Arc::from(format!("The {who}'s power impact modifier was not recorded")))?;
    if !tree.failure.is_empty() {
        return Err(Arc::from(format!("The {who}'s civilian factory output is not known")));
    }
    let impact = tree.nodes.first().map_or(0, |node| node.value);
    speed.output(power, impact).ok_or_else(|| Arc::from(format!("The {who}'s civilian factory output is out of range")))
}
