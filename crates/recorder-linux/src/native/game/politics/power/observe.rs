use super::{PowerBatch, Result};
use crate::native::game::{
    Block, COUNTRY, Game, diplomacy::SECOND_COUNTRY, equipment::ORGANISATION,
};
use collector_politics::events::{Event, Identity, Kind, component_cause};
use engine_native::{ccountry, crelation};
use engine_native_parts::cpolitical_status_layout::POLITICAL_POWER;
use engine_production::nindustrial_organisation_corganisation as mio;
use engine_sites::{
    Rva,
    linux::{
        DAILY_CP_ADD, DAILY_CP_RESULT, DAILY_PP_ADD, DAILY_PP_MIO_PRODUCTION,
        DAILY_PP_MIO_RESEARCH, DAILY_PP_MODIFIER, DAILY_PP_RATE, DAILY_PP_RELATION,
        DAILY_PP_RESULT,
    },
};
use libc::user_regs_struct;
use replay_data::rows::{PowerDailyCostKind, PowerObjectKind, PowerSite};

const RATE_STATUS_LOCAL: usize = 0x98;

impl PowerBatch {
    pub(in crate::native) fn start(&mut self, country: usize, hour: i32) {
        self.owner = country;
        self.day.kind = Kind::Daily;
        self.day.hour = hour;
    }

    pub(in crate::native) fn fail(&mut self, reason: &'static str) {
        self.failure.get_or_insert(reason);
    }

    pub(in crate::native) fn hit(&mut self, game: &Game, regs: &user_regs_struct, site: Rva) {
        if self.failure.is_none()
            && let Err(reason) = self.observe(game, regs, site)
        {
            self.fail(reason);
        }
    }

    fn observe(&mut self, game: &Game, regs: &user_regs_struct, site: Rva) -> Result<()> {
        match site {
            DAILY_PP_MODIFIER => {
                let country = Block::<16>::read(game, self.owner)?;
                self.day.country = country.field(ccountry::ID)?;
                self.day.instance = country.field(ccountry::SURRENDER_TARGET)?;
                self.status = game.political_status(self.owner)?;
                let local = (regs.rbp as usize)
                    .checked_sub(RATE_STATUS_LOCAL)
                    .ok_or("invalid native PP rate local")?;
                if country.pointer(0)? != game.site(COUNTRY)?
                    || self.day.country == 0
                    || game.pointer(local, 0)? != self.status
                    || regs.r15 != 0
                {
                    return Err("native political power rate owner mismatch");
                }
                self.component(
                    PowerDailyCostKind::PoliticalPowerCostModifier,
                    regs.r12 as i64,
                    Identity::default(),
                );
            }
            DAILY_PP_RELATION => {
                let relation = regs.r14 as usize;
                let target = game.field::<u32>(relation, SECOND_COUNTRY)?;
                let mut identity = Identity::default();
                identity.set(0, Some(game.field(relation, crelation::TYPE_ID)?));
                identity.set(2, (target != 0).then_some(target));
                self.component(PowerDailyCostKind::Relation, regs.rbx as i64, identity);
            }
            DAILY_PP_MIO_RESEARCH | DAILY_PP_MIO_PRODUCTION => {
                let organisation = game.pointer(regs.r12 as usize, 0)?;
                game.check(
                    organisation,
                    ORGANISATION,
                    "native daily cost organisation mismatch",
                )?;
                let reference = game.field::<u64>(organisation, mio::REFERENCE)?;
                if reference as u32 != mio::REFERENCE_TYPE_ID || reference >> 32 == 0 {
                    return Err("invalid native daily cost organisation handle");
                }
                let mut identity = Identity {
                    object_kind: PowerObjectKind::Organisation,
                    ..Default::default()
                };
                identity.set(0, Some(game.field(organisation, mio::TOKEN)?));
                identity.set_reference(Some(reference));
                let kind = if site == DAILY_PP_MIO_RESEARCH {
                    PowerDailyCostKind::MioResearch
                } else {
                    PowerDailyCostKind::MioProduction
                };
                self.component(kind, regs.rax as i64, identity);
            }
            DAILY_PP_RATE => {
                self.component(
                    PowerDailyCostKind::Blockade,
                    regs.rdx as i64,
                    Identity::default(),
                );
                self.day.gross = regs.r12 as i64;
                self.day.cost = regs.r13 as i64;
                self.day.net = self.day.gross.wrapping_sub(self.day.cost);
            }
            DAILY_PP_ADD => {
                self.pp.requested = Some(regs.rsi as i64);
                if regs.rdi as usize != self.status {
                    return Err("native daily political power addition owner mismatch");
                }
                self.pp.before = game.field(self.status, POLITICAL_POWER)?;
            }
            DAILY_PP_RESULT => {
                if regs.r13 as usize != self.status {
                    return Err("native daily political power owner changed");
                }
                self.pp.after = game.field(self.status, POLITICAL_POWER)?;
            }
            DAILY_CP_ADD | DAILY_CP_RESULT => {
                if regs.r15 as usize != self.owner {
                    return Err("native daily command power owner changed");
                }
                let balance = game.field(self.owner, ccountry::COMMAND_POWER)?;
                if site == DAILY_CP_ADD {
                    self.cp.before = balance;
                    self.cp.requested = Some(regs.rdx as i64);
                } else {
                    self.cp.after = balance;
                }
            }
            _ => return Err("unexpected native daily power phase"),
        }
        Ok(())
    }

    fn component(&mut self, component: PowerDailyCostKind, cost_raw: i64, identity: Identity) {
        self.components.push(Event {
            kind: Kind::Cost,
            country: self.day.country,
            instance: self.day.instance,
            hour: self.day.hour,
            component,
            cost: cost_raw,
            cause: component_cause(component),
            site: PowerSite::AddPoliticalPowerNoDeficit,
            identity,
            ..Default::default()
        });
    }
}
