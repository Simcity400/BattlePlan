use std::sync::Arc;

use dataset::army::Groups;
use dataset::definitions::Definitions;
use dataset::tenures::Tenures;
use dataset::{Commands, Facts, Identities, Names};
use recording::Reader;

pub const SESSION_FACTS: &str = "session facts";

pub const CONTENT_NOT_OPENED: &str = "The recording's content is in its facts, but it is not yet opened from this recording format, so names and definitions are not read from it";
pub const NO_CONTENT: &str = "The recording holds no content facts, so names and definitions are not read from it";
pub const NO_LIFETIMES: &str = "Who held each tag over the branch is not yet read from this recording format, so country names show their tags";
pub const NO_COMMANDS: &str = "Player commands are not written in this recording format";

pub fn of(reader: &Reader) -> Facts {
    let content = match reader.facts().raw(SESSION_FACTS) {
        Some(_) => CONTENT_NOT_OPENED,
        None => NO_CONTENT,
    };
    Facts {
        identities: Arc::new(Identities::unavailable(NO_LIFETIMES)),
        groups: Arc::new(Groups::default()),
        names: Arc::new(Names::unavailable(content)),
        definitions: Arc::new(Definitions::unavailable(content)),
        commands: Arc::new(Commands::unavailable(NO_COMMANDS)),
        tenures: Arc::new(Tenures::unavailable(NO_LIFETIMES)),
    }
}
