use content_reader_layers::ResolvedLayers;
use content_reader_localisation::localisation::{Argument, Localisation};
use content_reader_military::intelligence::{self, AgencyUpgrades};
use dashboard_text::catalogue::{self, View};
use std::sync::Arc;

pub type Shown = Result<String, String>;

pub struct AgencyContent {
    pub(super) localisation: Arc<Localisation>,
    pub(super) operations: Result<intelligence::Intelligence, String>,
    upgrades: Result<AgencyUpgrades, String>,
    pub(super) warnings: Vec<String>,
}

impl AgencyContent {
    pub(super) fn load(layers: &ResolvedLayers, localisation: Arc<Localisation>) -> Self {
        let operations = intelligence::read(layers).map_err(|error| error.to_string());
        let upgrades = intelligence::read_agency_upgrades(layers).map_err(|error| format!("Acquired upgrade content unavailable: {error}"));
        let warnings = match &upgrades {
            Ok(upgrades) => upgrades.warnings.clone(),
            Err(why) => vec![why.clone()],
        };
        Self { localisation, operations, upgrades, warnings }
    }

    pub fn upgrades(&self) -> Result<&AgencyUpgrades, String> {
        self.upgrades.as_ref().map_err(Clone::clone)
    }

    pub(super) fn defense(&self, raw: i64) -> Shown {
        catalogue::localised_with(&self.localisation, "AGENCY_DEFENSE_LEVEL", &[("LEVEL", Argument::Fixed5(raw))], View::Plain)
    }

    pub fn branch_name(&self, branch: &str) -> Shown {
        catalogue::localised_with(&self.localisation, branch, &[], View::Plain)
    }

    pub fn upgrade_name(&self, branch: &str, token: &str) -> Shown {
        let upgrades = self.upgrades.as_ref().map_err(Clone::clone)?;
        let definition = upgrades
            .branch_upgrade(branch, token)?
            .ok_or_else(|| format!("Agency upgrade {branch}/{token} is absent from the recorded content stack"))?;
        catalogue::localised_with(&self.localisation, &definition.name, &[], View::Plain)
    }
}
