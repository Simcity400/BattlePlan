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
    Choosing { tag: String, slot: u32, token: Token, asked: (u64, i32), shown: (u64, i32), before: Box<HeaderCountry> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    state: HeaderCountry,
    mint: Mint,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeaderEvent {
    Pick { tag: String, slot: u32 },
    #[serde(skip)]
    Choose { tag: String, slot: u32, branch: u64, hour: i32 },
    Follow,
    #[serde(skip)]
    At { branch: u64, hour: i32 },
    Resolved { token: Token, holder: Option<String> },
    #[serde(skip)]
    Reset,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeaderEffect {
    Resolve { token: Token, slot: u32, branch: u64, hour: i32 },
    Dropped { tag: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Followed<'a> {
    Player,
    Country { tag: &'a str, slot: u32 },
    Gone { tag: &'a str, slot: u32 },
}

impl<'a> Followed<'a> {
    pub fn selection(self) -> Option<(&'a str, u32)> {
        match self {
            Self::Player => None,
            Self::Country { tag, slot } | Self::Gone { tag, slot } => Some((tag, slot)),
        }
    }
}

impl Kind for HeaderEvent {
    fn kind(&self) -> &'static str {
        match self {
            HeaderEvent::Pick { .. } => "pick",
            HeaderEvent::Choose { .. } => "choose",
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
        match self {
            HeaderEffect::Resolve { .. } => "resolve",
            HeaderEffect::Dropped { .. } => "dropped",
        }
    }
}

pub const NO_HOUR: &str = "Choose a country once the recording shows an hour.";

pub fn not_chosen(tag: &str) -> String {
    format!("{tag} isn’t in the list for the hour shown, so it wasn’t chosen. Choose again from the list.")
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
        self.state.followed()
    }

    pub fn asked(&self) -> Followed<'_> {
        match &self.state {
            HeaderCountry::Choosing { tag, slot, .. } => Followed::Country { tag, slot: *slot },
            state => state.followed(),
        }
    }
}

impl HeaderCountry {
    fn followed(&self) -> Followed<'_> {
        match self {
            HeaderCountry::Player => Followed::Player,
            HeaderCountry::Picked { tag, slot, .. } => Followed::Country { tag, slot: *slot },
            HeaderCountry::Gone { tag, slot, .. } => Followed::Gone { tag, slot: *slot },
            HeaderCountry::Choosing { before, .. } => before.followed(),
        }
    }
}

impl Machine for Header {
    type Event = HeaderEvent;
    type Effect = HeaderEffect;

    const TABLE: &'static [Transition] = table! {
        "player", "choose" => "choosing" ["resolve"];
        "picked", "choose" => "choosing" ["resolve"];
        "gone", "choose" => "choosing" ["resolve"];
        "choosing", "choose" => "choosing" ["resolve"];
        "choosing", "at" => "choosing";
        "choosing", "resolved" => "picked";
        "choosing", "resolved" => "picked" ["resolve"];
        "choosing", "resolved" => "player" ["dropped"];
        "choosing", "resolved" => "picked" ["dropped", "resolve"];
        "choosing", "resolved" => "gone" ["dropped", "resolve"];
        "choosing", "follow" => "player";
        "choosing", "reset" => "player";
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
            (HeaderCountry::Picked { tag, slot, check: Check::Settled }, HeaderEvent::Choose { tag: next, slot: at, .. }) if *tag == next && *slot == at => Outcome::Ignored(Ignored::Unchanged),
            (_, HeaderEvent::Choose { mut tag, slot, branch, hour }) => {
                if let Some((raw, given)) = tag.rsplit_once('#')
                    && given.parse::<u32>() == Ok(slot)
                {
                    tag.truncate(raw.len());
                }
                if tag.trim().is_empty() {
                    return Outcome::refuse("Choose a country from the list.");
                }
                let before = match &self.state {
                    HeaderCountry::Choosing { before, .. } => before.clone(),
                    state => Box::new(state.clone()),
                };
                let token = self.mint.next();
                self.state = HeaderCountry::Choosing { tag, slot, token, asked: (branch, hour), shown: (branch, hour), before };
                Outcome::one(HeaderEffect::Resolve { token, slot, branch, hour })
            }
            (HeaderCountry::Choosing { .. }, HeaderEvent::At { branch, hour }) => {
                if let HeaderCountry::Choosing { shown, .. } = &mut self.state {
                    *shown = (branch, hour);
                }
                Outcome::none()
            }
            (HeaderCountry::Choosing { tag, slot, asked, shown, before, .. }, HeaderEvent::Resolved { holder, .. }) => {
                let ((branch, hour), moved) = (*shown, asked != shown);
                if holder.as_ref() == Some(tag) {
                    self.state = HeaderCountry::Picked { tag: tag.clone(), slot: *slot, check: Check::Settled };
                    return if moved { self.step(HeaderEvent::At { branch, hour }) } else { Outcome::none() };
                }
                let dropped = HeaderEffect::Dropped { tag: tag.clone() };
                self.state = (**before).clone();
                let mut effects = vec![dropped];
                if !matches!(self.state, HeaderCountry::Player) {
                    effects.extend(self.step(HeaderEvent::At { branch, hour }).effects());
                }
                Outcome::Applied(effects)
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
            HeaderCountry::Choosing { .. } => "choosing",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        match &self.state {
            HeaderCountry::Picked { check: Check::Asking(token), .. } | HeaderCountry::Gone { check: Check::Asking(token), .. } | HeaderCountry::Choosing { token, .. } => vec![*token],

            _ => Vec::new(),
        }
    }
}
