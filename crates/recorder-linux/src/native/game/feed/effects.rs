use super::{Choice, Event, Game, Recorded, Result, Rva, Script, Source, World};
use crate::native::game::{
    CURRENT_DATE,
    politics::decisions::{TARGETED, TIMED},
};
use engine_decisions::{ctargeted_decision as targeted, ctimed_decision as timed};
use engine_sites::linux::effects as sites;

const SELECTOR: targeted::SelectorLayout = targeted::SelectorLayout {
    instance: TARGETED,
    target: Rva(0x43abdb8),
};

#[derive(Default)]
pub(super) struct Observer;

impl Observer {
    pub(super) fn hit(
        &mut self,
        game: &Game,
        state: usize,
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> Result<Vec<Choice>> {
        let mut definition = regs.rdi as usize;
        let selector = Some(regs.rdx as usize);
        let (source, selector) = match site {
            sites::SELECT => (Source::DecisionSelected, None),
            sites::SELECT_TIMED => {
                game.check(definition, TIMED, "native timed selection type mismatch")?;
                definition = game.pointer(definition, timed::DEFINITION)?;
                (Source::DecisionSelected, None)
            }
            sites::REMOVE => (Source::DecisionRemovalEffect, None),
            sites::CANCEL => (Source::DecisionCancellationEffect, None),
            sites::TARGETED_EXECUTE => (Source::DecisionSelected, selector),
            sites::TARGETED_REMOVE => (Source::DecisionRemovalEffect, selector),
            sites::TARGETED_CANCEL => (Source::DecisionCancellationEffect, selector),
            sites::TARGETED_TIMEOUT => (Source::DecisionTimeoutEffect, selector),
            _ => return Err("unknown native decision effect"),
        };
        Ok(vec![decision_choice(
            game,
            state,
            definition,
            regs.rsi as usize,
            selector,
            source,
            (None, None),
        )?])
    }

    pub(super) fn settled(&self) -> bool {
        true
    }
}

pub(super) fn decision_choice(
    game: &Game,
    state: usize,
    definition: usize,
    country: usize,
    selector: Option<usize>,
    mut source: Source,
    (lifecycle, days): (Option<i32>, Option<i32>),
) -> Result<Choice> {
    let token = game.decision_token(definition)?;
    let world = World::read(game, state)?;
    let actor = world.country_object(country)?;
    let mut script = Script {
        lifecycle,
        days,
        ..Script::default()
    };
    let mut target = 0;
    if let Some(address) = selector {
        let selector = targeted::Selector::read(game, address, definition, SELECTOR, |key| {
            game.image.at(key)
        })?;
        if source == Source::DecisionSelected && selector.is_completion(game)? {
            source = Source::DecisionCompletionEffect;
        }
        let (country, numeric) = selector.target(game)?;
        script.country_target = Some(country);
        script.numeric_target = numeric;
        if numeric.is_none() {
            target = country;
        }
    }
    Ok(Choice {
        event: Event {
            sequence: 0,
            generation: 0,
            hour: game.field(state, CURRENT_DATE + 8)?,
            source,
            actor,
            target: world.country(target)?.0,
            cause: Recorded::NotRecorded,
            script: Some(script),
        },
        token,
        scopes: Vec::new(),
        verdict: None,
    })
}
