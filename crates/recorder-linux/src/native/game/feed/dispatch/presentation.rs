use super::{Choice, Dispatch, Frame, Game, NEWS_CHROME, OPTIONS, Recorded, Result, Rva};
use engine_sites::linux::{
    WINDOW_BUILD, WINDOW_COMMIT, WINDOW_CREATED, WINDOW_FALLBACK, WINDOW_FALLBACK_TEST,
    WINDOW_OPTION, WINDOW_OPTION_TEST, WINDOW_PICTURE, WINDOW_REBUILT,
};
use replay_data::event_feed_rows::{
    EventPresentation, OfferedOption, WindowKind, resolved_picture,
};
use std::io;

const WINDOW: Rva = Rva(0x44a6228);
const WIDGET: usize = 0x50;
const INSTANCE: usize = 0x60;
const DEFINITION: usize = 0x68;
const ACTOR: usize = 0x70;
const PICTURE_KEY: usize = 0x3d8;
const OPERATIVE_CHROME: usize = 0x40d;
const LEADER_CHROME: usize = 0x40e;
const TITLE_LOCAL: usize = 0x150;
const DESCRIPTION_LOCAL: usize = 0x2e0;
const PICTURE_PROCESSED_LOCAL: usize = 0xf0;
const PICTURE_KEY_LOCAL: usize = 0xb0;
const SHOW: usize = 0x48;
const HIDE: usize = 0x50;
const ZERO_FLAG: u64 = 1 << 6;

pub(super) struct Assembly {
    window: usize,
    frame: usize,
    ordinal: u32,
    options: Vec<OfferedOption>,
    row: Box<EventPresentation>,
}

fn local_text(game: &Game, frame: usize, offset: usize) -> Recorded<Vec<u8>> {
    frame
        .checked_sub(offset)
        .and_then(|address| game.text(address).ok())
        .map_or(Recorded::NotRecorded, Recorded::Value)
}

impl Assembly {
    fn begin(
        game: &Game,
        regs: &libc::user_regs_struct,
        dispatch: &Frame,
        choice: &Choice,
    ) -> Result<(Self, Rva)> {
        let window = regs.rbx as usize;
        game.check(window, WINDOW, "native event window type mismatch")?;
        let frame = regs.rbp as usize;
        let rebuild = match game.image.which(game.pointer(frame, 8)?) {
            Some(WINDOW_CREATED) => false,
            Some(WINDOW_REBUILT) => true,
            _ => return Err("unknown native event window caller"),
        };
        let event = game.pointer(window, DEFINITION)?;
        let actor = game.field(window, ACTOR)?;
        let instance = game.field(window, INSTANCE)?;
        let script = choice
            .event
            .script
            .ok_or("native event window script missing")?;
        if event != dispatch.definition
            || actor != choice.event.actor.reference
            || script.instance.is_some_and(|expected| expected != instance)
        {
            return Err("native event window belongs to another firing");
        }
        let identity = script
            .native_event
            .ok_or("native window definition missing")?;
        let leader = game.field::<u8>(event, LEADER_CHROME)? != 0;
        let operative = game.field::<u8>(event, OPERATIVE_CHROME)? != 0;
        let news = game.field::<u8>(event, NEWS_CHROME)? != 0;
        let kind = WindowKind::from_chrome(news, leader, operative);
        let assembly = Self {
            window,
            frame,
            ordinal: 0,
            options: Vec::new(),
            row: Box::new(EventPresentation {
                native_hour: Some(choice.event.hour),
                instance,
                event_kind: identity.kind,
                event_id: identity.id,
                actor,
                rebuild,
                kind,
                option_count: game.array(event, OPTIONS, 8)?.count,
                token: Recorded::Value(choice.token.clone()),
                picture: kind.picture(None),
                ..EventPresentation::default()
            }),
        };
        let next = if !leader && !operative && !game.text(event + PICTURE_KEY)?.is_empty() {
            WINDOW_PICTURE
        } else {
            assembly.next_option()
        };
        Ok((assembly, next))
    }

    fn next_option(&self) -> Rva {
        if self.ordinal == self.row.option_count {
            WINDOW_FALLBACK_TEST
        } else {
            WINDOW_OPTION_TEST
        }
    }

    fn hit(&mut self, game: &Game, regs: &libc::user_regs_struct, site: Rva) -> Result<Rva> {
        let frame = regs.rbp as usize;
        if site == WINDOW_PICTURE {
            if regs.r13 as usize != self.window || game.pointer(frame, 0)? != self.frame {
                return Err("native event picture window mismatch");
            }
            let processed = local_text(game, frame, PICTURE_PROCESSED_LOCAL);
            let key = resolved_picture(processed, || local_text(game, frame, PICTURE_KEY_LOCAL));
            self.row.picture = self.row.kind.picture(Some(key));
            return Ok(self.next_option());
        }
        if frame != self.frame {
            return Err("native event window frame changed");
        }
        match site {
            WINDOW_OPTION_TEST => {
                if regs.r14 != u64::from(self.ordinal) {
                    return Err("native event option skipped");
                }
                if regs.rax as u8 != 0 {
                    return Ok(WINDOW_OPTION);
                }
                self.ordinal += 1;
                Ok(self.next_option())
            }
            WINDOW_FALLBACK_TEST => Ok(if regs.eflags & ZERO_FLAG != 0 {
                WINDOW_FALLBACK
            } else {
                WINDOW_COMMIT
            }),
            WINDOW_OPTION | WINDOW_FALLBACK => {
                if regs.rcx as usize != self.window {
                    return Err("native option belongs to another window");
                }
                let ordinal = (site == WINDOW_OPTION).then_some(self.ordinal);
                self.options.push(OfferedOption {
                    ordinal,
                    label: game.text(regs.r9 as usize).ok(),
                });
                if ordinal.is_none() {
                    return Ok(WINDOW_COMMIT);
                }
                self.ordinal += 1;
                Ok(self.next_option())
            }
            WINDOW_COMMIT => {
                let widget = game.pointer(self.window, WIDGET)?;
                if regs.rdx as usize != self.window || regs.rdi as usize != widget {
                    return Err("native event window changed before display");
                }
                let methods = game.pointer(widget, 0)?;
                self.row.shown = match (regs.rax as usize).checked_sub(methods) {
                    Some(SHOW) => Some(true),
                    Some(HIDE) => Some(false),
                    _ => return Err("native event window visibility call differs"),
                };
                self.row.title = local_text(game, frame, TITLE_LOCAL);
                self.row.description = local_text(game, frame, DESCRIPTION_LOCAL);
                self.row.options = Recorded::Value(std::mem::take(&mut self.options));
                Ok(WINDOW_BUILD)
            }
            _ => Err("unknown native window build step"),
        }
    }
}

impl Dispatch {
    pub(in crate::native::game) fn presentation(
        &mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> io::Result<Rva> {
        let frame = self
            .frames
            .last()
            .ok_or_else(|| io::Error::other("native event window outside dispatch"))?;
        let choice = self.choices[frame.index]
            .as_mut()
            .map_err(|reason| io::Error::other(*reason))?;
        if matches!(choice.presentation, Some(Ok(_))) {
            return Ok(WINDOW_BUILD);
        }
        let next = if site == WINDOW_BUILD {
            Assembly::begin(game, regs, frame, choice).map(|(assembly, next)| {
                self.assembly = Some(assembly);
                next
            })
        } else {
            self.assembly
                .as_mut()
                .ok_or("native window build was not observed")
                .and_then(|assembly| assembly.hit(game, regs, site))
        };
        match next {
            Ok(WINDOW_BUILD) => {
                choice.presentation = Some(
                    self.assembly
                        .take()
                        .map(|assembly| assembly.row)
                        .ok_or("native event window commit without a build"),
                );
            }
            Ok(next) => return Ok(next),
            Err(reason) => {
                self.assembly = None;
                choice.presentation = Some(Err(reason));
            }
        }
        Ok(WINDOW_BUILD)
    }
}
