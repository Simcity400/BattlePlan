use super::{Cause, Event, Game, Registers, Result, Source, World, site};
use crate::native::game::diplomacy::{FIRST_COUNTRY, SECOND_COUNTRY, STATUS_WAR, WAR};
use engine_native::crelation::{self, status::TARGET_COUNTRY};
use engine_native_memory::country_identity::Country;
use engine_native_parts::cdiplomacy_status_layout::RELATIONS;
use engine_sites::FixedToken;

const SAVED_CREATOR_STATUS: usize = 0x18;

pub(super) fn endpoints(game: &Game, war: usize) -> Result<[u32; 2]> {
    game.check(war, WAR, "native war event relation type mismatch")?;
    if game.field::<u32>(war, crelation::TYPE_ID)? != engine_sites::proven(FixedToken::WarRelation)?
    {
        return Err("native war event type token mismatch");
    }
    Ok([
        game.field(war, FIRST_COUNTRY)?,
        game.field(war, SECOND_COUNTRY)?,
    ])
}

fn producer(game: &Game, frame: usize) -> Result<Source> {
    if game.pointer(frame, 8)? != game.site(site::INITIALIZE_RELATION)? {
        return Err("native war relation creator frame mismatch");
    }
    let creator = game.pointer(frame, 0)?;
    match game.image.which(game.pointer(creator, 8)?) {
        Some(site::DECLARATION) => Ok(Source::Declaration),
        Some(site::JOIN) => Ok(Source::Join),
        Some(site::TRANSFER) => Ok(Source::CivilWarWarTransfer),
        _ => Err("unclassified native war relation producer"),
    }
}

impl World<'_> {
    fn war_status(&self, owner: Country, other: Country) -> Result<usize> {
        let diplomacy = self.game.diplomacy(owner.pointer)?;
        let matrix = self.game.array(diplomacy, RELATIONS, 8)?;
        let cell = self
            .game
            .relation_cell(diplomacy, matrix, other.canonical_slot)?;
        let target = self.game.field(cell, TARGET_COUNTRY)?;
        if self.countries.resolve(target)? != other {
            return Err("native war relation cell target mismatch");
        }
        Ok(cell)
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Pending {
    frame: usize,
    state: usize,
    war: usize,
    pair: [u32; 2],
    countries: [Country; 2],
    event: Event,
}

impl Pending {
    fn capture(
        game: &Game,
        state: usize,
        regs: &Registers,
        cause: Cause,
        linked: bool,
    ) -> Result<Self> {
        let frame = regs.rbp as usize;
        let source = producer(game, frame)?;
        let war = regs.r13 as usize;
        let pair = endpoints(game, war)?;
        if game.field::<u8>(war, crelation::CANCEL)? != 0
            || game.field::<u8>(war, crelation::RETIRED)? != 0
        {
            return Err("native war relation cancelled or retired during link");
        }
        let world = World::read(game, state)?;
        let first = world.countries.resolve(pair[0])?;
        let second = world.countries.resolve(pair[1])?;
        let selected = world.war_status(first, second)?;
        let reciprocal = world.war_status(second, first)?;
        let saved = frame
            .checked_sub(SAVED_CREATOR_STATUS)
            .ok_or("invalid native war creator frame")?;
        if game.pointer(saved, 0)? != selected {
            return Err("native war creator differs from selected relation cell");
        }
        if !linked && (regs.rdi as usize != selected || regs.rsi as usize != war) {
            return Err("native war link operands differ from candidate");
        }
        if (game.pointer(selected, STATUS_WAR)? == war) != linked
            || game.pointer(reciprocal, STATUS_WAR)? != war
        {
            return Err("native war relation reciprocal attachment mismatch");
        }
        let actor = world.country_object(first.pointer)?;
        let target = world.country(game.field(selected, TARGET_COUNTRY)?)?.0;
        let event = world.war_event(state, source, actor, target, cause)?;
        Ok(Self {
            frame,
            state,
            war,
            pair,
            countries: [first, second],
            event,
        })
    }

    pub(super) fn read(game: &Game, state: usize, regs: &Registers, cause: Cause) -> Result<Self> {
        Self::capture(game, state, regs, cause, false)
    }

    pub(super) fn returned(
        self,
        game: &Game,
        state: usize,
        regs: &Registers,
        cause: Cause,
    ) -> Result<Event> {
        if Self::capture(game, state, regs, cause, true)? != self {
            return Err("native war relation changed during link");
        }
        Ok(self.event)
    }
}
