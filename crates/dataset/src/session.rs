use std::sync::Arc;

use crate::army::Groups;
use crate::definitions::Definitions;
use crate::tenures::Tenures;
use crate::{Commands, Facts, Identities, Names};

pub const SESSION_FACTS: &str = "session facts";
pub const SESSION_FACTS_FORMAT: u32 = 1;

pub const CONTENT_NOT_OPENED: &str = "The recording's content is in its facts, but it is not yet opened from this recording format, so names and definitions are not read from it";
pub const NO_CONTENT: &str = "The recording holds no content facts, so names and definitions are not read from it";
pub const NO_LIFETIMES: &str = "Who held each tag over the branch is not yet read from this recording format, so country names show their tags";
pub const NO_COMMANDS: &str = "Player commands are not written in this recording format";

fn content(pack: Option<(u32, &[u8])>) -> Arc<str> {
    match pack {
        None => Arc::from(NO_CONTENT),
        Some((SESSION_FACTS_FORMAT, _)) => Arc::from(CONTENT_NOT_OPENED),
        Some((format, _)) => Arc::from(format!("The recording's content facts are in format {format}, which this build does not read, so names and definitions are not read from them")),
    }
}

pub fn facts(pack: Option<(u32, &[u8])>) -> Facts {
    let content = content(pack);
    Facts {
        identities: Arc::new(Identities::unavailable(NO_LIFETIMES)),
        groups: Arc::new(Groups::default()),
        names: Arc::new(Names::unavailable(Arc::clone(&content))),
        definitions: Arc::new(Definitions::unavailable(content)),
        commands: Arc::new(Commands::unavailable(NO_COMMANDS)),
        tenures: Arc::new(Tenures::unavailable(NO_LIFETIMES)),
    }
}
