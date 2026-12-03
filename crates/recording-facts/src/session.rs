use std::sync::Arc;

use dataset::army::Groups;
use dataset::definitions::Definitions;
use dataset::tenures::Tenures;
use dataset::{Commands, Facts, Identities, Names};
use replay_data::identity::Identity;

use crate::content::Content;

pub const SESSION_FACTS: &str = "session facts";
pub const SESSION_FACTS_FORMAT: u32 = 1;

pub const NO_CONTENT: &str = "The recording holds no content facts, so names and definitions are not read from it";
pub const NO_SESSION: &str = "The recording names no session its content facts belong to, so names and definitions are not read from them";
pub const NO_DEFINITIONS: &str = "Content definitions are not yet read from this recording format, so values that need them are not recorded";
pub const NO_IDENTITIES: &str = "Country identities are not yet read from this recording format, so countries show their tags";
pub const NO_TENURES: &str = "Who held each tag over the branch is read only from a written recording";
pub const NO_COMMANDS: &str = "Player commands are not written in this recording format";

fn content(pack: Option<(u32, Arc<Vec<u8>>)>, identity: Option<&Identity>, withheld: Option<&str>) -> Result<Content, Arc<str>> {
    if let Some(why) = withheld {
        return Err(Arc::from(why));
    }
    match (pack, identity) {
        (None, _) => Err(Arc::from(NO_CONTENT)),
        (Some((SESSION_FACTS_FORMAT, _)), None) => Err(Arc::from(NO_SESSION)),
        (Some((SESSION_FACTS_FORMAT, bytes)), Some(identity)) => Ok(Content::new(bytes, identity.clone())),
        (Some((format, _)), _) => Err(Arc::from(format!("The recording's content facts are in format {format}, which this build does not read, so names and definitions are not read from them"))),
    }
}

pub fn facts(pack: Option<(u32, Arc<Vec<u8>>)>, identity: Option<&Identity>, withheld: Option<&str>) -> Facts {
    let (names, groups, definitions) = match content(pack, identity, withheld) {
        Ok(content) => {
            let content = Arc::new(content);
            let named = Arc::clone(&content);
            (Names::later(move || named.names()), Groups::later(move || content.groups()), Definitions::unavailable(NO_DEFINITIONS))
        }
        Err(why) => (Names::unavailable(Arc::clone(&why)), Groups::default(), Definitions::unavailable(why)),
    };
    Facts {
        identities: Arc::new(Identities::unavailable(NO_IDENTITIES)),
        groups: Arc::new(groups),
        names: Arc::new(names),
        definitions: Arc::new(definitions),
        commands: Arc::new(Commands::unavailable(NO_COMMANDS)),
        tenures: Arc::new(Tenures::unavailable(NO_TENURES)),
    }
}
