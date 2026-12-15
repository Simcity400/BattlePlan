use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, State as StateDef, TokenOf};
use dataset::{Arg, NameSource, Names};

pub struct StateDefs(pub BTreeMap<u32, &'static str>);

impl DefinitionSource for StateDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> {
        Ok(None)
    }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn decision(&self, _: &str) -> Result<Option<Decision>, String> {
        Ok(None)
    }
    fn focus(&self, _: &str) -> Result<Option<Focus>, String> {
        Ok(None)
    }
    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> {
        Ok(None)
    }
    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> {
        Ok(None)
    }
    fn operation(&self, _: &str) -> Result<Option<Operation>, String> {
        Ok(None)
    }
    fn state(&self, id: u32) -> Result<Option<StateDef>, String> {
        Ok(self.0.get(&id).map(|key| StateDef { name_key: Ok((*key).to_owned()) }))
    }
    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"diplomacy-state-defs/v1");
    }
}

pub struct TemplateNames(pub BTreeMap<&'static str, &'static str>);

impl NameSource for TemplateNames {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.0.get(key).map(|text| (*text).to_owned()))
    }

    fn format(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        let Some(mut text) = self.lookup(key)? else { return Ok(None) };
        for &(name, arg) in args {
            if let Arg::Text(value) = arg {
                text = text.replace(&format!("${name}$"), value);
            }
        }
        Ok(Some(text))
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"diplomacy-template-names/v1");
    }
}

pub fn names(entries: &[(&'static str, &'static str)]) -> Arc<Names> {
    Arc::new(Names::with_source(Arc::new(TemplateNames(entries.iter().copied().collect()))))
}

pub fn states(entries: &[(u32, &'static str)]) -> Arc<Definitions> {
    Arc::new(Definitions::with_source(Arc::new(StateDefs(entries.iter().copied().collect()))))
}

pub struct TierDefs(pub &'static [&'static str]);

impl DefinitionSource for TierDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> {
        Ok(None)
    }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn decision(&self, _: &str) -> Result<Option<Decision>, String> {
        Ok(None)
    }
    fn focus(&self, _: &str) -> Result<Option<Focus>, String> {
        Ok(None)
    }
    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> {
        Ok(None)
    }
    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> {
        Ok(None)
    }
    fn operation(&self, _: &str) -> Result<Option<Operation>, String> {
        Ok(None)
    }
    fn autonomy_tiers(&self) -> Result<Arc<[String]>, String> {
        Ok(self.0.iter().map(|tier| (*tier).to_owned()).collect())
    }
    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"diplomacy-tier-defs/v1");
    }
}

pub fn tiers(defined: &'static [&'static str]) -> Arc<Definitions> {
    Arc::new(Definitions::with_source(Arc::new(TierDefs(defined))))
}
