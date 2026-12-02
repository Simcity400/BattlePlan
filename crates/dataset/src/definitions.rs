use std::fmt;
use std::sync::Arc;

use replay_data::rows::TableId;

use crate::fold::{In, Input};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Idea {
    pub name_key: Option<String>,
    pub law: bool,
    pub slot: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub category: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Focus {
    pub name_key: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goal {
    pub name: Result<String, String>,
    pub term: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaderTrait {
    pub token: String,
    pub sprite: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    pub name_key: String,
    pub icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StrategicRegion {
    pub name_key: String,
    pub sea: Result<bool, String>,
    pub naval_terrain: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Terrain {
    pub minimum_seazone_dominance: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub name_key: Result<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Building {
    pub name_key: String,
    pub icon_frame: Option<u32>,
    pub special_icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sprite {
    pub texture: Option<String>,
    pub frames: u32,
}

pub type Hasher = blake3::Hasher;

pub type TokenOf<'a> = dyn FnMut(&[u8]) -> Result<Option<u32>, String> + 'a;

pub trait DefinitionSource: Send + Sync {
    fn idea(&self, token: &str) -> Result<Option<Idea>, String>;

    fn idea_category(&self, slot: &str) -> Result<Option<String>, String>;

    fn decision(&self, token: &str) -> Result<Option<Decision>, String>;

    fn focus(&self, token: &str) -> Result<Option<Focus>, String>;

    fn faction_template(&self, template: &str, token_of: &mut TokenOf<'_>) -> Result<Option<String>, String>;

    fn faction_goal(&self, goal: &str, token_of: &mut TokenOf<'_>) -> Result<Option<Goal>, String>;

    fn leader_trait(&self, ordinal: u32) -> Result<Option<LeaderTrait>, String>;

    fn operation(&self, token: &str) -> Result<Option<Operation>, String>;

    fn strategic_region(&self, _id: u32) -> Result<Option<StrategicRegion>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn terrain(&self, _name: &str) -> Result<Option<Terrain>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn state(&self, _id: u32) -> Result<Option<State>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn building(&self, _token: &str) -> Result<Option<Building>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn rocket_building(&self) -> Result<Option<Building>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn define_fixed5(&self, _section: &str, _name: &str) -> Result<i64, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn define_i32(&self, _section: &str, _name: &str) -> Result<i32, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn leader_skill_cost(&self, _skill: i32, _category: i32) -> Result<Option<i32>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn sprite(&self, _name: &str) -> Result<Option<Sprite>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn digest(&self, hash: &mut Hasher);
}

#[derive(Clone)]
enum Backing {
    Source(Arc<dyn DefinitionSource>),
    Unavailable(Arc<str>),
}

#[derive(Clone)]
pub struct Definitions {
    backing: Backing,
}

pub const NOT_OPENED: &str = "The recording's content definitions were not opened for this bake";

impl Default for Definitions {
    fn default() -> Self {
        Self::unavailable(NOT_OPENED)
    }
}

impl fmt::Debug for Definitions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.backing {
            Backing::Source(_) => f.write_str("Definitions(..)"),
            Backing::Unavailable(reason) => f.debug_tuple("Definitions::Unavailable").field(reason).finish(),
        }
    }
}

impl Definitions {
    pub fn unavailable(reason: impl Into<Arc<str>>) -> Self {
        Self { backing: Backing::Unavailable(reason.into()) }
    }

    pub fn with_source(source: Arc<dyn DefinitionSource>) -> Self {
        Self { backing: Backing::Source(source) }
    }

    fn source(&self) -> Result<&dyn DefinitionSource, String> {
        match &self.backing {
            Backing::Source(source) => Ok(&**source),
            Backing::Unavailable(reason) => Err(reason.to_string()),
        }
    }

    pub fn idea(&self, token: &str) -> Result<Option<Idea>, String> {
        self.source()?.idea(token)
    }

    pub fn idea_category(&self, slot: &str) -> Result<Option<String>, String> {
        self.source()?.idea_category(slot)
    }

    pub fn decision(&self, token: &str) -> Result<Option<Decision>, String> {
        self.source()?.decision(token)
    }

    pub fn focus(&self, token: &str) -> Result<Option<Focus>, String> {
        self.source()?.focus(token)
    }

    pub fn faction_template(&self, template: &str, lexicon: &mut Lexicon, tokens: &In<'_>) -> Result<Option<String>, String> {
        self.source()?.faction_template(template, &mut |name| lexicon.token_of(tokens, name))
    }

    pub fn faction_goal(&self, goal: &str, lexicon: &mut Lexicon, tokens: &In<'_>) -> Result<Option<Goal>, String> {
        self.source()?.faction_goal(goal, &mut |name| lexicon.token_of(tokens, name))
    }

    pub fn leader_trait(&self, ordinal: u32) -> Result<Option<LeaderTrait>, String> {
        self.source()?.leader_trait(ordinal)
    }

    pub fn operation(&self, token: &str) -> Result<Option<Operation>, String> {
        self.source()?.operation(token)
    }

    pub fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
        self.source()?.strategic_region(id)
    }

    pub fn terrain(&self, name: &str) -> Result<Option<Terrain>, String> {
        self.source()?.terrain(name)
    }

    pub fn naval_terrain_minimum(&self, naval_terrain: Option<&str>) -> Result<i64, String> {
        if let Some(name) = naval_terrain
            && let Some(terrain) = self.terrain(name)?
        {
            return Ok(terrain.minimum_seazone_dominance);
        }
        match self.terrain("ocean")? {
            Some(terrain) => Ok(terrain.minimum_seazone_dominance),
            None => Err("Naval terrain and ocean fallback are absent from recorded content".to_owned()),
        }
    }

    pub fn state(&self, id: u32) -> Result<Option<State>, String> {
        self.source()?.state(id)
    }

    pub fn building(&self, token: &str) -> Result<Option<Building>, String> {
        self.source()?.building(token)
    }

    pub fn rocket_building(&self) -> Result<Option<Building>, String> {
        self.source()?.rocket_building()
    }

    pub fn define_fixed5(&self, section: &str, name: &str) -> Result<i64, String> {
        self.source()?.define_fixed5(section, name)
    }

    pub fn define_i32(&self, section: &str, name: &str) -> Result<i32, String> {
        self.source()?.define_i32(section, name)
    }

    pub fn leader_skill_cost(&self, skill: i32, category: i32) -> Result<Option<i32>, String> {
        self.source()?.leader_skill_cost(skill, category)
    }

    pub fn sprite(&self, name: &str) -> Result<Option<Sprite>, String> {
        self.source()?.sprite(name)
    }

    pub fn digest(&self, hash: &mut blake3::Hasher) {
        match &self.backing {
            Backing::Unavailable(reason) => {
                hash.update(&[0]);
                hash.update(&(reason.len() as u64).to_le_bytes());
                hash.update(reason.as_bytes());
            }
            Backing::Source(source) => {
                hash.update(&[1]);
                source.digest(hash);
            }
        }
    }
}

pub const LEXICON: Input = Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true };

#[derive(Default)]
pub struct Lexicon {
    spellings: Option<Result<game_model::lexicon::Spellings, String>>,
}

impl Lexicon {
    pub fn hour(&mut self, tokens: &In<'_>) {
        if !tokens.quiet() || tokens.moved {
            self.spellings = None;
        }
    }

    pub fn forget(&mut self) {
        self.spellings = None;
    }

    pub fn spelling<'a>(&self, tokens: &In<'a>, token: u32) -> Result<Option<&'a str>, String> {
        if !tokens.complete() {
            return Err(refusal(tokens));
        }
        let Some(slot) = tokens.find(u128::from(token)) else { return Ok(None) };
        match tokens.text(crate::fold::column(TableId::LexicalTokens, "literal"), slot) {
            None | Some([]) => Ok(None),
            Some(text) => std::str::from_utf8(text).map(Some).map_err(|_| format!("Lexer token {token} is not UTF-8")),
        }
    }

    fn token_of(&mut self, tokens: &In<'_>, name: &[u8]) -> Result<Option<u32>, String> {
        let spellings = self.spellings.get_or_insert_with(|| {
            if !tokens.complete() {
                return Err(refusal(tokens));
            }
            let literal = crate::fold::column(TableId::LexicalTokens, "literal");
            let rows = tokens.rows();
            Ok(game_model::lexicon::spellings(rows.iter().filter_map(|&(slot, key)| Some((u32::try_from(key).ok()?, tokens.text(literal, slot)?)))))
        });
        match spellings {
            Ok(spellings) => game_model::lexicon::token_of(spellings, name),
            Err(why) => Err(why.clone()),
        }
    }
}

fn refusal(tokens: &In<'_>) -> String {
    format!("The lexer's tokens are not known at this hour: {}", tokens.refusal(TableId::LexicalTokens))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use super::*;

    struct Stub {
        terrains: BTreeMap<String, Terrain>,
    }

    impl DefinitionSource for Stub {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
        fn terrain(&self, name: &str) -> Result<Option<Terrain>, String> {
            Ok(self.terrains.get(&name.to_ascii_lowercase()).cloned())
        }
        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"stub");
        }
    }

    #[test]
    fn naval_terrain_minimum_uses_named_terrain_then_ocean_then_refuses_by_name() {
        let with_ocean = Definitions::with_source(Arc::new(Stub {
            terrains: BTreeMap::from([
                ("zz_shoals".to_owned(), Terrain { minimum_seazone_dominance: 25_000 }),
                ("ocean".to_owned(), Terrain { minimum_seazone_dominance: 100_000 }),
            ]),
        }));
        assert_eq!(with_ocean.naval_terrain_minimum(Some("ZZ_SHOALS")), Ok(25_000));
        assert_eq!(with_ocean.naval_terrain_minimum(Some("zz_unknown")), Ok(100_000));
        assert_eq!(with_ocean.naval_terrain_minimum(None), Ok(100_000));

        let without_ocean = Definitions::with_source(Arc::new(Stub {
            terrains: BTreeMap::from([("zz_shoals".to_owned(), Terrain { minimum_seazone_dominance: 25_000 })]),
        }));
        assert_eq!(without_ocean.naval_terrain_minimum(Some("zz_shoals")), Ok(25_000));
        let err = without_ocean.naval_terrain_minimum(None).unwrap_err();
        assert!(err.contains("ocean"), "{err}");

        let unopened = Definitions::default();
        assert!(unopened.strategic_region(1).unwrap_err().contains("not opened"));
        assert!(unopened.define_i32("NOperatives", "ZZ_ABSENT").unwrap_err().contains("not opened"));
    }
}
