use super::{COUNTRY_INSTANCE, PowerBatch, Result};
use crate::native::game::{
    Block, COUNTRY, Game, diplomacy::SECOND_COUNTRY, equipment::ORGANISATION,
};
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
use replay_data::rows::{
    CountryPowerDailyCostRow, PowerCause, PowerDailyCostKind, PowerIdentity, PowerObjectKind,
    PowerSite,
};

const RATE_STATUS_LOCAL: usize = 0x98;

impl PowerBatch {
    pub(in crate::native) fn start(&mut self, country: usize, hour: i32) {
        self.owner = country;
        self.day.day_hour = hour;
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
                self.day.instance = country.field(COUNTRY_INSTANCE)?;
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
                    PowerIdentity::default(),
                )?;
            }
            DAILY_PP_RELATION => {
                // The relation's virtual call has returned. Its nonzero charge
                // is being added to the same accumulator as the modifier.
                let relation = regs.r14 as usize;
                let target = game.field::<u32>(relation, SECOND_COUNTRY)?;
                let identity = PowerIdentity {
                    item_token: Some(game.field(relation, crelation::TYPE_ID)?),
                    target_country: (target != 0).then_some(target),
                    ..Default::default()
                };
                self.component(PowerDailyCostKind::Relation, regs.rbx as i64, identity)?;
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
                let identity = PowerIdentity {
                    item_token: Some(game.field(organisation, mio::TOKEN)?),
                    object_kind: PowerObjectKind::Organisation,
                    object_reference: Some(reference),
                    ..Default::default()
                };
                let kind = if site == DAILY_PP_MIO_RESEARCH {
                    PowerDailyCostKind::MioResearch
                } else {
                    PowerDailyCostKind::MioProduction
                };
                self.component(kind, regs.rax as i64, identity)?;
            }
            DAILY_PP_RATE => {
                // The engine has added the blockade charge in rdx to r13.
                // Read both before it reuses the registers for tooltip work.
                self.component(
                    PowerDailyCostKind::Blockade,
                    regs.rdx as i64,
                    PowerIdentity::default(),
                )?;
                let total = regs.r13 as i64;
                if self
                    .costs
                    .iter()
                    .fold(0i64, |sum, row| sum.wrapping_add(row.cost_raw))
                    != total
                {
                    self.costs.clear();
                }
                self.day.pp_gross_gain_raw = Some(regs.r12 as i64);
                self.day.pp_cost_raw = Some(total);
                self.day.pp_net_gain_raw = Some((regs.r12 as i64).wrapping_sub(total));
            }
            DAILY_PP_ADD => {
                self.pp.requested = regs.rsi as i64;
                if regs.rdi as usize != self.status
                    || self.day.pp_net_gain_raw != Some(self.pp.requested)
                {
                    return Err("native daily political power rate and addition disagree");
                }
                self.pp.before = game.field(self.status, POLITICAL_POWER)?;
            }
            DAILY_PP_RESULT => {
                if regs.r13 as usize != self.status {
                    return Err("native daily political power owner changed");
                }
                self.pp.after = game.field(self.status, POLITICAL_POWER)?;
                self.day.pp_realized_delta_raw = Some(self.pp.after.wrapping_sub(self.pp.before));
            }
            DAILY_CP_ADD | DAILY_CP_RESULT => {
                if regs.r15 as usize != self.owner {
                    return Err("native daily command power owner changed");
                }
                let balance = game.field(self.owner, ccountry::COMMAND_POWER)?;
                if site == DAILY_CP_ADD {
                    self.cp.before = balance;
                    self.cp.requested = regs.rdx as i64;
                    self.day.cp_gain_raw = Some(self.cp.requested);
                } else {
                    self.cp.after = balance;
                    self.day.cp_realized_delta_raw = Some(balance.wrapping_sub(self.cp.before));
                }
            }
            _ => return Err("unexpected native daily power phase"),
        }
        Ok(())
    }

    fn component(
        &mut self,
        component: PowerDailyCostKind,
        cost_raw: i64,
        identity: PowerIdentity,
    ) -> Result<()> {
        self.costs.push(CountryPowerDailyCostRow {
            country: self.day.country,
            instance: self.day.instance,
            ordinal: u32::try_from(self.costs.len())
                .map_err(|_| "native daily power cost ordinal overflow")?,
            day_hour: self.day.day_hour,
            component,
            cost_raw,
            cause: match component {
                PowerDailyCostKind::Relation => PowerCause::Diplomacy,
                PowerDailyCostKind::Blockade => PowerCause::Blockade,
                _ => PowerCause::DailyGain,
            },
            site: PowerSite::AddPoliticalPowerNoDeficit,
            identity,
            ..Default::default()
        });
        Ok(())
    }
}
