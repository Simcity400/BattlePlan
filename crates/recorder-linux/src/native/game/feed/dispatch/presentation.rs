use super::{CURRENT_DATE, Game, NEWS_CHROME, OPTIONS, Observer, Recorded, Result, Rva, World};
use engine_sites::linux::{
    WINDOW_BUILD, WINDOW_CREATED, WINDOW_FALLBACK, WINDOW_FALLBACK_TEST, WINDOW_OPTION,
    WINDOW_OPTION_TEST, WINDOW_PICTURE, WINDOW_REBUILT, windows::WINDOW_VISIBILITY,
};
use replay_data::event_feed_rows::{
    EventPresentation, OfferedOption, WindowKind, resolved_picture,
};

const WINDOW: Rva = Rva(0x44a6228);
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
const EVENT_DISPLAY_SETTINGS: usize = 0x27a;
const ZERO_FLAG: u64 = 1 << 6;

pub(super) struct Assembly {
    window: usize,
    frame: usize,
    ordinal: u32,
    options: Vec<OfferedOption>,
    row: EventPresentation,
}

fn local_text(game: &Game, frame: usize, offset: usize) -> Recorded<Vec<u8>> {
    frame
        .checked_sub(offset)
        .and_then(|address| game.text(address).ok())
        .map_or(Recorded::NotRecorded, Recorded::Value)
}

impl Assembly {
    fn begin(game: &Game, regs: &libc::user_regs_struct, state: usize) -> Result<(Self, Rva)> {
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
        let (identity, token) = World::read(game, state)?.definition(event)?;
        let leader = game.field::<u8>(event, LEADER_CHROME)? != 0;
        let operative = game.field::<u8>(event, OPERATIVE_CHROME)? != 0;
        let news = game.field::<u8>(event, NEWS_CHROME)? != 0;
        let kind = WindowKind::from_chrome(news, leader, operative);
        let assembly = Self {
            window,
            frame,
            ordinal: 0,
            options: Vec::new(),
            row: EventPresentation {
                native_hour: game.field(state, CURRENT_DATE + 8).ok(),
                instance,
                event_kind: identity.kind,
                event_id: identity.id,
                actor,
                rebuild,
                kind,
                option_count: game.array(event, OPTIONS, 8)?.count,
                token: Recorded::Value(token),
                picture: kind.picture(None),
                ..EventPresentation::default()
            },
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

    fn shown(&self, game: &Game, regs: &libc::user_regs_struct) -> Result<bool> {
        if regs.rdx as usize != self.window {
            return Err("native event window changed before display");
        }
        if self.row.kind == WindowKind::News {
            return Ok(regs.rbx as u8 != 0);
        }
        let setting = EVENT_DISPLAY_SETTINGS + usize::from(regs.r14 as u8 != 0);
        Ok(game.field::<u8>(regs.rax as usize, setting)? != 0)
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
                WINDOW_VISIBILITY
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
                    return Ok(WINDOW_VISIBILITY);
                }
                self.ordinal += 1;
                Ok(self.next_option())
            }
            WINDOW_VISIBILITY => {
                self.row.shown = Some(self.shown(game, regs)?);
                self.row.title = local_text(game, frame, TITLE_LOCAL);
                self.row.description = local_text(game, frame, DESCRIPTION_LOCAL);
                self.row.options = Recorded::Value(std::mem::take(&mut self.options));
                Ok(WINDOW_BUILD)
            }
            _ => Err("unknown native window build step"),
        }
    }
}

impl Observer {
    pub(super) fn presentation(
        &mut self,
        game: &Game,
        state: usize,
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> Result<()> {
        if site == WINDOW_BUILD {
            let build = Assembly::begin(game, regs, state)?;
            self.builds.push(build);
            return Ok(());
        }
        let (mut assembly, expected) = self
            .builds
            .pop()
            .ok_or("native event presentation outside a window build")?;
        if site != expected {
            return Err("native event window build out of order");
        }
        let next = assembly.hit(game, regs, site)?;
        if next == WINDOW_BUILD {
            self.presentations.push(assembly.row);
        } else {
            self.builds.push((assembly, next));
        }
        Ok(())
    }
}
