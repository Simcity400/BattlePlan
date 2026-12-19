mod clock;
mod combat;
mod daily;

use super::{Context, Game, Mode, Update};
use crate::native::collector::Hit;
use engine_sites::{
    Rva,
    linux::{self, BUILDING_RESET, scheduled},
};
use std::{
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
    },
    thread,
    time::{Duration, Instant},
};

const POLL_INTERVAL: Duration = Duration::from_micros(100);

#[derive(Clone, Copy, Default)]
struct Event {
    site: Option<Rva>,
}

impl Event {
    fn execute(&mut self, game: &Game, site: Rva) -> io::Result<()> {
        if !scheduled::SITES.contains(&site) || game.image.at(site).is_none() {
            return Err(io::Error::other(format!(
                "Unknown native scheduled site: {site:?}"
            )));
        }
        self.site = Some(site);
        Ok(())
    }

    fn clear(&mut self) {
        self.site = None;
    }
}

struct Capture {
    daily: daily::Schedule,
    events: [Event; 4],
}

impl Capture {
    fn new(game: &Game) -> io::Result<Self> {
        let mut events = [Event::default(); 4];
        events[3].execute(game, BUILDING_RESET)?;
        Ok(Self {
            daily: daily::Schedule::new(),
            events,
        })
    }

    fn clock(&mut self, context: &mut Context, hit: &Hit<'_>) -> io::Result<()> {
        let update = clock::read(context, &hit.regs, hit.site);
        let boundary = match &update {
            Ok(event @ (Update::Command(_) | Update::Executed(_, _))) => {
                self.daily
                    .command(context, &mut self.events, hit.regs.rsp, event)?
            }
            _ => false,
        };
        context.publish(update);
        if boundary {
            context.hold_hour(false);
        }
        Ok(())
    }

    fn collect(&mut self, context: &mut Context, hit: &Hit<'_>) -> io::Result<()> {
        if context.check_campaign().is_err() {
            return Ok(());
        }
        if linux::clock::SITES.contains(&hit.site) {
            return self.clock(context, hit);
        }
        if linux::COMBAT_SITES.contains(&hit.site) {
            return self.daily.combat.combat_event(context, &hit.regs, hit.site);
        }
        if hit.site == linux::LEND_LEASE_CREATED {
            let action = context
                .pending_commands
                .iter_mut()
                .rev()
                .find_map(|cmd| cmd.lease.as_mut());
            match action {
                Some(Ok(action)) => action.created(&context.game, hit.regs.rbx as usize),
                Some(Err(_)) => {}
                None => context.publish(Ok(Update::LeaseAction(Err(
                    "native lend-lease creation outside a diplomatic command",
                )))),
            }
            return Ok(());
        }
        if linux::power::SITES.contains(&hit.site) {
            return self.daily.power_writer(context, &hit.regs, hit.site);
        }
        if hit.site == linux::BUILDING_DAMAGE_BEFORE {
            context
                .damage
                .before(&context.game, &hit.regs, context.state);
            return Ok(());
        }
        if hit.site == linux::BUILDING_DAMAGE_AFTER {
            context.damage.after(&context.game, &hit.regs);
            return Ok(());
        }
        if linux::destruction::SITES.contains(&hit.site) {
            context
                .destruction
                .hit(&context.game, context.state, &hit.regs, hit.site);
            return Ok(());
        }
        if linux::map::SITES.contains(&hit.site) {
            self.daily
                .map_events
                .hit(&context.game, context.state, &hit.regs, hit.site);
            if !self.events.iter().any(|event| event.site == Some(hit.site)) {
                return Ok(());
            }
        }
        if scheduled::SITES.contains(&hit.site) {
            return self
                .daily
                .hit(context, &mut self.events, &hit.regs, hit.site);
        }
        if linux::war::SITES.contains(&hit.site) {
            self.daily.power_scope(context, &hit.regs, hit.site);
        }
        match context
            .feed
            .hit(&context.game, context.state, &hit.regs, hit.site)
        {
            Ok(choices) => {
                for choice in choices {
                    context.publish(Ok(Update::Choice(Ok(choice))));
                }
            }
            Err(reason) => {
                eprintln!("Native event {:?}: {reason}", hit.site);
                context.publish(Ok(Update::Choice(Err(reason))));
            }
        }
        Ok(())
    }
}

pub(super) fn run(
    mut context: Context,
    stop: &AtomicBool,
    initial: Mode,
    ready: &SyncSender<Option<u64>>,
) -> io::Result<()> {
    let collector = context.game.collector.clone();
    if !collector.ready(context.game.pid) {
        return Err(io::Error::other(
            "Native event collector did not initialize. Check your BattlePlan installation.",
        ));
    }
    let mut capture = Capture::new(&context.game)?;
    let before = context
        .game
        .field::<u32>(context.session, super::EXECUTED_COUNT)
        .map_err(io::Error::other)?;
    collector.schedule(capture.events.map(|event| event.site));
    let _recording = collector.start();
    if context.mode() != Ok(initial)
        || context.executing().map_err(io::Error::other)?
        || context
            .game
            .field::<u8>(context.state, super::super::TICK_BUSY)
            .map_err(io::Error::other)?
            != 0
        || context
            .game
            .field::<u32>(context.session, super::EXECUTED_COUNT)
            .map_err(io::Error::other)?
            != before
    {
        let _ = ready.send(None);
        return Ok(());
    }
    capture
        .daily
        .combat
        .land
        .begin(&context.game, context.state);
    context.begin().map_err(io::Error::other)?;
    let _ = ready.send(Some(context.epoch.elapsed().as_nanos() as u64));
    let mut resumed = Instant::now();
    while !stop.load(Ordering::Acquire) {
        if let Some(hit) = collector.next(&context.game.memory, &context.game.image)? {
            capture.collect(&mut context, &hit)?;
            collector.schedule(capture.events.map(|event| event.site));
            resumed = Instant::now();
            continue;
        }
        if !collector.ready(context.game.pid) {
            return Err(io::Error::other(
                "Native event collector lost synchronization",
            ));
        }
        if context.shared.verify.swap(false, Ordering::AcqRel) && context.check_campaign().is_err()
        {
            break;
        }
        if resumed.elapsed() < POLL_INTERVAL {
            thread::yield_now();
        } else {
            thread::park_timeout(POLL_INTERVAL);
        }
    }
    if let Some(mode) = context.verify() {
        context.publish(Ok(Update::Check(mode)));
    }
    Ok(())
}
