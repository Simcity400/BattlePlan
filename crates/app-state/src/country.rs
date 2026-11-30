use serde::{Deserialize, Serialize};

use crate::machine::{table, Event, Ignored, Kind, Machine, Mint, Outcome, Token, Transition};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Settled,
    Asking(Token),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeaderCountry {
    Player,
    Picked { tag: String, slot: u32, check: Check },
    Gone { tag: String, slot: u32, check: Check },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    state: HeaderCountry,
    mint: Mint,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeaderEvent {
    Pick { tag: String, slot: u32 },
    Follow,
    #[serde(skip)]
    At { branch: u64, hour: i32 },
    Resolved { token: Token, holder: Option<String> },
    #[serde(skip)]
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderEffect {
    Resolve { token: Token, slot: u32, branch: u64, hour: i32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Followed<'a> {
    Player,
    Country { tag: &'a str, slot: u32 },
    Gone { tag: &'a str },
}

impl Kind for HeaderEvent {
    fn kind(&self) -> &'static str {
        match self {
            HeaderEvent::Pick { .. } => "pick",
            HeaderEvent::Follow => "follow",
            HeaderEvent::At { .. } => "at",
            HeaderEvent::Resolved { .. } => "resolved",
            HeaderEvent::Reset => "reset",
        }
    }
}

impl Event for HeaderEvent {
    fn reply(&self) -> Option<Token> {
        match self {
            HeaderEvent::Resolved { token, .. } => Some(*token),
            _ => None,
        }
    }
}

impl Kind for HeaderEffect {
    fn kind(&self) -> &'static str {
        "resolve"
    }
}

pub fn gone(tag: &str) -> String {
    format!("{tag} doesn’t exist at this date. Choose another country, or follow the player’s country.")
}

impl Default for Header {
    fn default() -> Self {
        Header { state: HeaderCountry::Player, mint: Mint::default() }
    }
}

impl Header {
    pub fn state(&self) -> &HeaderCountry {
        &self.state
    }

    pub fn followed(&self) -> Followed<'_> {
        match &self.state {
            HeaderCountry::Player => Followed::Player,
            HeaderCountry::Picked { tag, slot, .. } => Followed::Country { tag, slot: *slot },
            HeaderCountry::Gone { tag, .. } => Followed::Gone { tag },
        }
    }
}

impl Machine for Header {
    type Event = HeaderEvent;
    type Effect = HeaderEffect;

    const TABLE: &'static [Transition] = table! {
        "player", "pick" => "picked";
        "picked", "pick" => "picked";
        "gone", "pick" => "picked";
        "picked", "follow" => "player";
        "gone", "follow" => "player";
        "picked", "at" => "picked" ["resolve"];
        "gone", "at" => "gone" ["resolve"];
        "picked", "resolved" => "picked";
        "picked", "resolved" => "gone";
        "gone", "resolved" => "picked";
        "gone", "resolved" => "gone";
        "picked", "reset" => "player";
        "gone", "reset" => "player";
    };
    const RESTING: &'static [&'static str] = &["player", "picked", "gone"];

    fn step(&mut self, event: HeaderEvent) -> Outcome<HeaderEffect> {
        if let Some(token) = event.reply() {
            if !self.awaiting().contains(&token) {
                return Outcome::Ignored(Ignored::Stale);
            }
        }
        match (&self.state, event) {
            (HeaderCountry::Picked { tag, slot, .. }, HeaderEvent::Pick { tag: next, slot: at }) if *tag == next && *slot == at => Outcome::Ignored(Ignored::Unchanged),
            (_, HeaderEvent::Pick { tag, slot }) => {
                if tag.trim().is_empty() {
                    return Outcome::refuse("Choose a country from the list.");
                }
                self.state = HeaderCountry::Picked { tag, slot, check: Check::Settled };
                Outcome::none()
            }
            (HeaderCountry::Player, HeaderEvent::Follow | HeaderEvent::Reset | HeaderEvent::At { .. }) => Outcome::Ignored(Ignored::Unchanged),
            (_, HeaderEvent::Follow | HeaderEvent::Reset) => {
                self.state = HeaderCountry::Player;
                Outcome::none()
            }
            (HeaderCountry::Picked { tag, slot, .. } | HeaderCountry::Gone { tag, slot, .. }, HeaderEvent::At { branch, hour }) => {
                let (tag, slot, token) = (tag.clone(), *slot, self.mint.next());
                let check = Check::Asking(token);
                self.state = match self.state {
                    HeaderCountry::Picked { .. } => HeaderCountry::Picked { tag, slot, check },
                    _ => HeaderCountry::Gone { tag, slot, check },
                };
                Outcome::one(HeaderEffect::Resolve { token, slot, branch, hour })
            }
            (HeaderCountry::Picked { tag, slot, .. } | HeaderCountry::Gone { tag, slot, .. }, HeaderEvent::Resolved { holder, .. }) => {
                let slot = *slot;
                self.state = match holder {
                    Some(holder) => HeaderCountry::Picked { tag: holder, slot, check: Check::Settled },
                    None => HeaderCountry::Gone { tag: tag.clone(), slot, check: Check::Settled },
                };
                Outcome::none()
            }
            _ => Outcome::Ignored(Ignored::NotNow),
        }
    }

    fn kind(&self) -> &'static str {
        match self.state {
            HeaderCountry::Player => "player",
            HeaderCountry::Picked { .. } => "picked",
            HeaderCountry::Gone { .. } => "gone",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        match &self.state {
            HeaderCountry::Picked { check: Check::Asking(token), .. } | HeaderCountry::Gone { check: Check::Asking(token), .. } => vec![*token],
            _ => Vec::new(),
        }
    }
}
