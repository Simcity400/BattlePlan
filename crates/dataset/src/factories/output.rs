use std::collections::HashMap;
use std::sync::Arc;

use engine_reference_values::modifier_keys::OUT_OF_POWER_IMPACT_FACTOR;
use replay_data::rows::{ProductionModifierTree, TableId};

use crate::definitions::Definitions;
use crate::fold::{self, In};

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

type Impact = Result<i64, Arc<str>>;

pub struct CivilianOutputs {
    speed: Result<CivilianSpeed, Arc<str>>,
    power: usize,
    trees: usize,
    who: &'static str,
    impacts: HashMap<u128, (Box<[u8]>, Impact)>,
}

impl CivilianOutputs {
    pub fn new(definitions: &Definitions, who: &'static str) -> Self {
        Self {
            speed: CivilianSpeed::read(definitions).map_err(Arc::from),
            power: fold::column(TableId::CountryProductionModifiers, "power_raw"),
            trees: fold::column(TableId::CountryProductionModifiers, "trees"),
            who,
            impacts: HashMap::new(),
        }
    }

    pub fn same_for_all(&self) -> Option<i64> {
        self.speed.as_ref().ok().filter(|speed| speed.powered == speed.unpowered).map(|speed| speed.powered)
    }

    pub fn read(&mut self, mods: &In<'_>, slot: u32, key: u128) -> Output {
        let who = self.who;
        let speed = *self.speed.as_ref().map_err(Arc::clone)?;
        let power = mods.number(self.power, slot).ok_or_else(|| Arc::from(format!("The {who}'s power share was not recorded at this hour")))?;
        let bytes = mods.list(self.trees, slot).ok_or_else(|| Arc::from(format!("The {who}'s production modifiers were not recorded at this hour")))?;
        let impact = match self.impacts.get(&key) {
            Some((read, impact)) if **read == *bytes => impact.clone(),
            _ => {
                let impact = self.impact(mods, slot);
                self.impacts.insert(key, (Box::from(bytes), impact.clone()));
                impact
            }
        };
        speed.output(power, impact?).ok_or_else(|| Arc::from(format!("The {who}'s civilian factory output is out of range")))
    }

    fn impact(&self, mods: &In<'_>, slot: u32) -> Impact {
        let who = self.who;
        let unknown = || Arc::from(format!("The {who}'s civilian factory output is not known"));
        let trees = mods.opaque::<Vec<ProductionModifierTree>>(self.trees, slot).and_then(Result::ok).ok_or_else(unknown)?;
        let tree = trees.iter().find(|tree| tree.key == OUT_OF_POWER_IMPACT_FACTOR).ok_or_else(|| Arc::from(format!("The {who}'s power impact modifier was not recorded")))?;
        if tree.failure.is_empty() { Ok(tree.nodes.first().map_or(0, |node| node.value)) } else { Err(unknown()) }
    }
}
