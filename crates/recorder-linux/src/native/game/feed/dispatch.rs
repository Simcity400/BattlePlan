mod presentation;

use super::{Choice, Event, Game, Identity, OPTIONS, Recorded, Result, Rva, Script, Source, World};
use crate::native::game::CURRENT_DATE;
use engine_sites::linux::{
    SCRIPT_ACCEPTED, SCRIPT_BEFORE, SCRIPT_OPEN, SCRIPT_PLAYER, SCRIPT_REQUEST_RETURN,
    SCRIPT_VIEWER,
};
use replay_data::event_feed_rows::WindowVerdict;
use std::io;

const OPTION: Rva = Rva(0x446ef90);
const OPTION_TRIGGER_COUNT: usize = 0x12c;
const MAJOR: usize = 0x410;
const HIDDEN: usize = 0x413;
const NEWS_CHROME: usize = 0x414;
const FIRE_FOR_SENDER: usize = 0x415;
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
    resume: Rva,
}

impl Frame {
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
            presentation: None,
        })
    }

    fn gate(
        &self,
        game: &Game,
        state: usize,
        regs: &libc::user_regs_struct,
        site: Rva,
        choice: &mut Choice,
    ) -> Result<Window> {
        if site == SCRIPT_ACCEPTED && game.array(self.definition, OPTIONS, 8)?.count != 0 {
            let instance = game.field(self.local(INSTANCE_LOCAL)?, 0)?;
            choice.event.script.as_mut().unwrap().instance = Some(instance);
        }
        let world = World::read(game, state)?;
        world.window(regs, site, self)
    }
}

#[derive(Default)]
pub(in crate::native::game) struct Dispatch {
    frames: Vec<Frame>,
    choices: Vec<Result<Choice>>,
    assembly: Option<presentation::Assembly>,
}

impl Dispatch {
    pub(in crate::native::game) fn hit(
        &mut self,
        game: &Game,
        state: usize,
        regs: &libc::user_regs_struct,
        site: Rva,
        previous: Rva,
    ) -> io::Result<(Rva, Vec<Result<Choice>>)> {
        if site == SCRIPT_BEFORE {
            let frame = Frame {
                address: regs.rbp as usize,
                definition: regs.r15 as usize,
                scope: regs.r13 as usize,
                index: self.choices.len(),
                resume: previous,
            };
            self.choices.push(frame.read(game, state));
            self.frames.push(frame);
            return Ok((SCRIPT_ACCEPTED, Vec::new()));
        }

        let frame = self
            .frames
            .last()
            .filter(|frame| {
                frame.address == regs.rbp as usize
                    && frame.definition == regs.r15 as usize
                    && frame.scope == regs.r13 as usize
            })
            .ok_or_else(|| io::Error::other("unpaired native event dispatch"))?;
        let entry = &mut self.choices[frame.index];
        if site == SCRIPT_REQUEST_RETURN {
            self.assembly = None;
        } else if let Ok(choice) = entry {
            match frame.gate(game, state, regs, site, choice) {
                Ok(Window::Watch(next)) => return Ok((next, Vec::new())),
                Ok(Window::Decided(verdict)) => {
                    choice.verdict = Some(Ok(verdict));
                    if verdict == WindowVerdict::Requested {
                        choice.presentation = Some(Err(
                            "native event window request returned without an observed presentation",
                        ));
                        return Ok((SCRIPT_REQUEST_RETURN, Vec::new()));
                    }
                }
                Err(reason) => choice.verdict = Some(Err(reason)),
            }
        }
        let resume = frame.resume;
        self.frames.pop();
        if self.frames.is_empty() {
            Ok((resume, std::mem::take(&mut self.choices)))
        } else {
            Ok((resume, Vec::new()))
        }
    }
}

impl World<'_> {
    fn window(&self, regs: &libc::user_regs_struct, site: Rva, frame: &Frame) -> Result<Window> {
        use Window::{Decided, Watch};
        let game = self.game;
        let event = regs.r15 as usize;
        Ok(match site {
            SCRIPT_ACCEPTED => {
                let hidden = game.field::<u8>(event, HIDDEN)? != 0;
                let past_ai = regs.rax as u8 == 0 && !hidden;
                WindowVerdict::control(past_ai, hidden).map_or(Watch(SCRIPT_VIEWER), Decided)
            }
            SCRIPT_VIEWER => {
                let target = self.operand(regs.rcx as u32)?;
                let sender = game.pointer(frame.local(ACTOR_LOCAL)?, 0)?;
                let actor = self.operand(game.field(sender, 0)?)?;
                let same = |other: Identity| {
                    target.reference == other.reference || (target.id != 0 && target.id == other.id)
                };
                let viewing = same(self.operand(regs.rsi as u32)?);
                let excluded =
                    viewing && same(actor) && game.field::<u8>(event, FIRE_FOR_SENDER)? == 0;
                WindowVerdict::viewer(viewing, excluded).map_or(Watch(SCRIPT_PLAYER), Decided)
            }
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
