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
