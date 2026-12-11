use std::collections::HashMap;

use replay_data::rows::SubunitDesignRow;

pub const UNATTRIBUTED: &str = "The recording does not say which country's version of a battalion this template uses";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    One(u32),
    Several,
}

#[derive(Debug, Default)]
pub struct Holders {
    by_token: HashMap<u32, Held>,
}

impl Holders {
    pub fn of(designs: impl IntoIterator<Item = (u32, u32)>) -> Self {
        let mut by_token = HashMap::new();
        for (scope, token) in designs {
            if scope == SubunitDesignRow::GLOBAL {
                continue;
            }
            by_token
                .entry(token)
                .and_modify(|held| {
                    if *held != Held::One(scope) {
                        *held = Held::Several;
                    }
                })
                .or_insert(Held::One(scope));
        }
        Self { by_token }
    }

    pub fn attributed(&self, composition: u32, token: u32) -> bool {
        self.by_token.get(&token) == Some(&Held::One(composition))
    }
}
