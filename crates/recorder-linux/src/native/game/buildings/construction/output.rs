use super::{
    BUILDING, CANCELLED, Game, Locations, ROUTE, Result, Rva, building, cbuilding, cgame_state,
    cgeneral_production_line, crailway_production_line, line,
};
use crate::native::game::{
    CURRENT_DATE, CURRENT_GAME, production::deliveries::INSTANT_CONSTRUCTION,
};
use collector_output::construction_ic::{Entry, Levels, advanced, linked_levels, spending};
use engine_production::construction_ic_sites::{AdvanceLevels, Identity, Operands};
use engine_sites::linux::{
    BUILDING_RESET, BUILDING_SPEND, CONSTRUCTION_LINE, CONSTRUCTION_RESULT, LINKED_COMPLETION,
    RAIL_PROGRESS,
};
use replay_data::rows::ConstructionCompletion;

const ADVANCE_PARTNER_LOCAL: usize = 0x38;

struct Line {
    pointer: usize,
    handle: u64,
    country: u32,
    kind: u8,
    identity: Option<Identity>,
    before: Option<AdvanceLevels>,
    partner: Option<(u64, Option<i32>)>,
    spent: bool,
}

#[derive(Default)]
pub(in crate::native::game) struct Batch {
    current: Option<Line>,
    entries: Vec<Entry>,
    pub(in crate::native::game) failure: Option<&'static str>,
}

impl Batch {
    pub(in crate::native::game) fn is_empty(&self) -> bool {
        self.current.is_none() && self.entries.is_empty() && self.failure.is_none()
    }

    pub(in crate::native::game) fn finish(mut self) -> (Vec<Entry>, Option<&'static str>) {
        if self.current.is_some() {
            self.failure
                .get_or_insert("native construction line did not finish");
        }
        (self.entries, self.failure)
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::native::game) fn observe(
        &mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> Result<()> {
        if self.failure.is_some() {
            return Ok(());
        }
        // Transferring ownership resets an outstanding order independently
        // of the daily advance. Capture the count before the setter clears it.
        if site == BUILDING_RESET {
            let pointer = regs.rdi as usize;
            let manager = game.pointer(pointer, line::PRODUCTION_STATUS)?;
            let reset = Line::read(game, manager, pointer)?;
            if reset.kind != building::KIND_BUILDING {
                return Err("native construction reset on non-building line");
            }
            self.entries.push(Entry {
                line: reset.handle,
                identity: reset.identity,
                count_reset: Some(game.field(pointer, line::AMOUNT)?),
                ..Entry::default()
            });
            return Ok(());
        }
        if site == CONSTRUCTION_LINE {
            if self.current.is_some() {
                return Err("native construction line nested");
            }
            self.current = Some(Line::read(game, regs.r15 as usize, regs.rdi as usize)?);
            return Ok(());
        }
        let line = self
            .current
            .as_mut()
            .ok_or("native construction line missing")?;
        match site {
            BUILDING_SPEND if line.pointer == regs.rdi as usize => {
                // At the speed call the advance routine has resolved the linked
                // line or cleared it. Its local holds the surviving partner.
                let address = (regs.rbp as usize)
                    .checked_sub(ADVANCE_PARTNER_LOCAL)
                    .ok_or("invalid native construction stack")?;
                let partner = game.pointer(address, 0)?;
                self.entries.push(line.building_spend(game, partner)?);
            }
            RAIL_PROGRESS if line.pointer == regs.rbx as usize => {
                self.entries.push(line.rail_spend(game, regs.rcx as i64)?);
            }
            LINKED_COMPLETION => {
                let partner = Line::read(game, regs.rdi as usize, regs.rsi as usize)?;
                if line.partner.map(|pair| pair.0) != Some(partner.handle)
                    || game.field::<i32>(partner.pointer, line::AMOUNT)? != 0
                {
                    return Err("native linked construction completion mismatch");
                }
                self.entries.push(partner.completion(game, true)?);
            }
            CONSTRUCTION_RESULT => {
                let offset = (regs.rbx as usize)
                    .checked_mul(8)
                    .ok_or("invalid native construction line index")?;
                if game.pointer(regs.r14 as usize, offset)? != line.pointer
                    || game.field::<u64>(line.pointer, line::REFERENCE_TYPE)? != line.handle
                {
                    return Err("native construction result changed line");
                }
                if line.kind != building::KIND_RAILWAY_GUN_REPAIR {
                    line.levels(game, &mut self.entries);
                    if regs.rax as u8 != 0 {
                        self.entries.push(line.completion(game, false)?);
                    }
                }
                self.current = None;
            }
            _ => return Err("unexpected native construction observation"),
        }
        Ok(())
    }
}

impl Line {
    fn read(game: &Game, manager: usize, pointer: usize) -> Result<Self> {
        let (body, kind) = game.construction_line(manager, pointer)?;
        let country = game.production_owner(manager)?;
        Ok(Self {
            pointer,
            handle: body.field(line::REFERENCE_TYPE)?,
            country,
            kind,
            identity: game.construction_identity(pointer, kind, country).ok(),
            before: None,
            partner: None,
            spent: false,
        })
    }

    fn operands(&self, game: &Game) -> Result<Operands> {
        let building = self.kind == building::KIND_BUILDING;
        Ok(Operands {
            line: self.handle,
            identity: self.identity,
            bank: game.field(self.pointer, cgeneral_production_line::CIC_BANK_DRAW)?,
            cost: game.field(self.pointer, line::COST)?,
            speed: game.field(self.pointer, line::SPEED)?,
            repair: building
                && game.field::<i32>(self.pointer, building::REPAIR_LEVELS_REMAINING)? > 0,
            partner: self.partner.map(|pair| pair.0),
            instant: building && game.field::<u8>(game.site(INSTANT_CONSTRUCTION)?, 0)? != 0,
        })
    }

    fn building_spend(&mut self, game: &Game, partner: usize) -> Result<Entry> {
        if self.kind != building::KIND_BUILDING || self.spent {
            return Err("unexpected building expenditure");
        }
        self.spent = true;
        self.before = self.advance_levels(game).ok();
        if partner != 0 {
            game.check(
                partner,
                super::BUILDING_LINE,
                "native linked construction type mismatch",
            )?;
            let handle = game.field::<u64>(partner, line::REFERENCE_TYPE)?;
            if handle == 0 || game.field::<u64>(self.pointer, building::LINKED_LINE)? != handle {
                return Err("native linked construction identity mismatch");
            }
            self.partner = Some((handle, game.field(partner, line::AMOUNT).ok()));
        }
        let operands = self.operands(game)?;
        spending(operands, false, 0, false, operands.instant)
    }

    fn rail_spend(&mut self, game: &Game, amount: i64) -> Result<Entry> {
        if self.kind != building::KIND_RAILWAY {
            return Err("native railway progress belongs to another line kind");
        }
        let instant = game.field::<u8>(game.site(INSTANT_CONSTRUCTION)?, 0)? != 0
            && game.viewing_owner(self.country)?;
        let carry = std::mem::replace(&mut self.spent, true);
        spending(self.operands(game)?, true, amount, carry, instant)
    }

    fn advance_levels(&self, game: &Game) -> Result<AdvanceLevels> {
        let target = game.pointer(self.pointer, building::BUILDING)?;
        game.check(target, BUILDING, "native construction target mismatch")?;
        Ok(AdvanceLevels {
            line: game.field(self.pointer, line::REFERENCE_TYPE)?,
            amount: game.field(self.pointer, line::AMOUNT)?,
            repair_levels: game.field(self.pointer, building::REPAIR_LEVELS_REMAINING)?,
            level: game.field(target, cbuilding::LEVEL)?,
            healthy_level: game.field(target, cbuilding::HEALTHY_LEVEL)?,
        })
    }

    fn levels(&self, game: &Game, entries: &mut Vec<Entry>) {
        if !self.spent || self.kind != building::KIND_BUILDING {
            return;
        }
        let levels = self
            .before
            .zip(self.advance_levels(game).ok())
            .and_then(|(before, after)| advanced(before, after))
            .unwrap_or(Levels {
                unknown: true,
                ..Levels::default()
            });
        if levels == Levels::default() {
            return;
        }
        entries.push(Entry {
            line: self.handle,
            levels: Some(levels),
            ..Entry::default()
        });
        if let Some((line, amount)) = self.partner
            && let Some(levels) = linked_levels(levels, amount)
        {
            entries.push(Entry {
                line,
                levels: Some(levels),
                ..Entry::default()
            });
        }
    }

    fn completion(&self, game: &Game, linked: bool) -> Result<Entry> {
        let state = game.pointer(game.site(CURRENT_GAME)?, 0)?;
        let railway = self.kind == building::KIND_RAILWAY;
        let completion = ConstructionCompletion {
            hour: game.field(state, CURRENT_DATE + 8)?,
            cancelled: railway && game.field::<u8>(self.pointer, CANCELLED)? != 0,
        };
        Ok(Entry {
            line: self.handle,
            identity: self.identity,
            railway,
            completion: Some(completion),
            linked_completion: linked,
            ..Entry::default()
        })
    }
}

impl Game {
    fn construction_identity(&self, pointer: usize, kind: u8, country: u32) -> Result<Identity> {
        let mut identity = Identity {
            country,
            ..Identity::default()
        };
        if kind == building::KIND_RAILWAY {
            let route = self.array(
                pointer,
                ROUTE,
                crailway_production_line::ROUTE_PROVINCE_STRIDE,
            )?;
            if route.count != 0 {
                identity.route_first = Some(self.field(route.data, 0)?);
                let last = route
                    .element(
                        route.count - 1,
                        crailway_production_line::ROUTE_PROVINCE_STRIDE,
                    )
                    .ok_or("native railway endpoint unavailable")?;
                identity.route_last = Some(self.field(last, 0)?);
            }
        } else if kind == building::KIND_BUILDING {
            let state = self.pointer(self.site(CURRENT_GAME)?, 0)?;
            let locations = Locations {
                states: self.array(state, cgame_state::STATES, 8)?,
                provinces: self.array(state, cgame_state::PROVINCES, 8)?,
            };
            let (building_type, status, _) = self.construction_building(pointer)?;
            let (target, target_state) = locations.target(self, status)?;
            identity.building_type = building_type;
            identity.target_state = target_state;
            identity.target_flags = target.flags;
            identity.target_location = target.location;
            identity.target_country = target.country;
        }
        Ok(identity)
    }
}
