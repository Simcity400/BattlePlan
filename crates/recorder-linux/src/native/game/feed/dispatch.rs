mod presentation;

use super::{Choice, Event, Game, OPTIONS, Recorded, Result, Rva, Script, Source, World};
use crate::native::game::CURRENT_DATE;
use engine_sites::linux::{
    SCRIPT_ACCEPTED, SCRIPT_BEFORE, SCRIPT_OPEN, SCRIPT_PLAYER,
    windows::{OPTION_EXECUTING, VIEWER_MATCHED, WINDOW_DECIDED},
};
use replay_data::event_feed_rows::{EventFeedCause, EventPresentation, WindowVerdict};

const OPTION: Rva = Rva(0x446ef90);
const OPTION_TRIGGER_COUNT: usize = 0x12c;
const MAJOR: usize = 0x410;
const HIDDEN: usize = 0x413;
const NEWS_CHROME: usize = 0x414;
const PLAYER_RIGHTS: usize = 0x94;
const STATE_LOCAL: usize = 0x90;
const EVENT_LOCAL: usize = 0x40;
const SCOPE_LOCAL: usize = 0x58;
const ACTOR_LOCAL: usize = 0x38;
const TARGET_LOCAL: usize = 0x50;
const INSTANCE_LOCAL: usize = 0x30;

enum Window {
    Watch(Rva),
    Decided(WindowVerdict),
}

struct Frame {
    address: usize,
    definition: usize,
    scope: usize,
    index: usize,
}

impl Frame {
    fn new(regs: &libc::user_regs_struct, index: usize) -> Self {
        Self {
            address: regs.rbp as usize,
            definition: regs.r15 as usize,
            scope: regs.r13 as usize,
            index,
        }
    }

    fn matches(&self, regs: &libc::user_regs_struct) -> bool {
        self.address == regs.rbp as usize
            && self.definition == regs.r15 as usize
            && self.scope == regs.r13 as usize
    }

    fn local(&self, distance: usize) -> Result<usize> {
        self.address
            .checked_sub(distance)
            .ok_or("invalid native event dispatch frame")
    }

    fn read(&self, game: &Game, state: usize) -> Result<Choice> {
        if game.pointer(self.local(STATE_LOCAL)?, 0)? != state
            || game.pointer(self.local(EVENT_LOCAL)?, 0)? != self.definition
            || game.pointer(self.local(SCOPE_LOCAL)?, 0)? != self.scope
        {
            return Err("native event dispatch identity mismatch");
        }
        let world = World::read(game, state)?;
        let (definition, token) = world.definition(self.definition)?;
        let operand =
            |distance| world.operand(game.field(game.pointer(self.local(distance)?, 0)?, 0)?);
        let source = match game.field::<u8>(self.definition, NEWS_CHROME)? {
            0 => Source::ScriptEvent,
            1 => Source::NewsEvent,
            _ => return Err("native event presentation flag invalid"),
        };
        Ok(Choice {
            event: Event {
                sequence: 0,
                generation: 0,
                hour: game.field(state, CURRENT_DATE + 8)?,
                source,
                actor: operand(ACTOR_LOCAL)?,
                target: operand(TARGET_LOCAL)?,
                cause: Recorded::NotRecorded,
                script: Some(Script {
                    native_event: Some(definition),
                    ..Script::default()
                }),
            },
            token,
            scopes: world.scopes(self.scope)?,
            verdict: None,
        })
    }

    fn gate(
        &self,
        game: &Game,
        regs: &libc::user_regs_struct,
        site: Rva,
        choice: &mut Choice,
    ) -> Result<Window> {
        use Window::{Decided, Watch};
        let event = self.definition;
        Ok(match site {
            SCRIPT_ACCEPTED => {
                if game.array(event, OPTIONS, 8)?.count != 0 {
                    let instance = game.field(self.local(INSTANCE_LOCAL)?, 0)?;
                    choice.event.script.as_mut().unwrap().instance = Some(instance);
                }
                let hidden = game.field::<u8>(event, HIDDEN)? != 0;
                let past_ai = regs.rax as u8 == 0 && !hidden;
                WindowVerdict::control(past_ai, hidden).map_or(Watch(VIEWER_MATCHED), Decided)
            }
            VIEWER_MATCHED => Watch(SCRIPT_PLAYER),
            SCRIPT_PLAYER => {
                let restriction = if game.field::<u8>(regs.rax as usize, PLAYER_RIGHTS)? & 1 == 0 {
                    let major = game.field::<u8>(event, MAJOR)? != 0;
                    WindowVerdict::player_restriction(major, || {
                        for option in game.pointers(event, OPTIONS)? {
                            game.check(option, OPTION, "native event option type mismatch")?;
                            if game.field::<i32>(option, OPTION_TRIGGER_COUNT)? != 0 {
                                return Ok(true);
                            }
                        }
                        Ok(false)
                    })?
                } else {
                    None
                };
                WindowVerdict::player(restriction, regs.rbx as u8 == 0)
                    .map_or(Watch(SCRIPT_OPEN), Decided)
            }
            SCRIPT_OPEN => Decided(WindowVerdict::open(regs.rax as u8 == 0)),
            _ => return Err("unknown native event window gate"),
        })
    }
}

#[derive(Default)]
pub(super) struct Observer {
    frames: Vec<(Frame, Window)>,
    choices: Vec<Choice>,
    builds: Vec<(presentation::Assembly, Rva)>,
    presentations: Vec<EventPresentation>,
}

impl Observer {
    pub(super) fn settled(&self) -> bool {
        self.frames.is_empty() && self.builds.is_empty()
    }

    pub(super) fn take_presentations(&mut self) -> Vec<EventPresentation> {
        std::mem::take(&mut self.presentations)
    }

    pub(super) fn interleave(&mut self, events: &mut Vec<Choice>) {
        if !self.frames.is_empty() {
            self.choices.append(events);
        }
    }

    pub(super) fn hit(
        &mut self,
        game: &Game,
        state: usize,
        regs: &libc::user_regs_struct,
        site: Rva,
        cause: EventFeedCause,
    ) -> Result<Vec<Choice>> {
        if site == SCRIPT_BEFORE {
            let frame = Frame::new(regs, self.choices.len());
            let mut choice = frame.read(game, state)?;
            choice.event.cause = Recorded::Value(cause);
            self.choices.push(choice);
            self.frames.push((frame, Window::Watch(SCRIPT_ACCEPTED)));
            return Ok(Vec::new());
        }
        if site == OPTION_EXECUTING {
            let world = World::read(game, state)?;
            let mut option = world.executing_option(regs, game.field(state, CURRENT_DATE + 8)?)?;
            option.event.cause = Recorded::Value(cause);
            return Ok(vec![option]);
        }
        if !matches!(
            site,
            SCRIPT_ACCEPTED | VIEWER_MATCHED | SCRIPT_PLAYER | SCRIPT_OPEN | WINDOW_DECIDED
        ) {
            self.presentation(game, state, regs, site)?;
            return Ok(Vec::new());
        }

        let (frame, window) = self
            .frames
            .last_mut()
            .filter(|(frame, _)| frame.matches(regs))
            .ok_or("unpaired native event window decision")?;
        let choice = &mut self.choices[frame.index];
        if site == WINDOW_DECIDED {
            let verdict = match *window {
                Window::Decided(verdict) => verdict,
                Window::Watch(VIEWER_MATCHED) => WindowVerdict::NotViewingCountry,
                Window::Watch(SCRIPT_PLAYER) => WindowVerdict::SenderExcluded,
                _ => return Err("native event window decision ended before its expected gate"),
            };
            choice.verdict = Some(verdict);
            self.frames.pop();
            if self.frames.is_empty() {
                return Ok(std::mem::take(&mut self.choices));
            }
        } else {
            *window = match *window {
                Window::Watch(expected) if site == expected => {
                    frame.gate(game, regs, site, choice)?
                }
                _ => return Err("native event window decision gate out of order"),
            };
        }
        Ok(Vec::new())
    }
}
