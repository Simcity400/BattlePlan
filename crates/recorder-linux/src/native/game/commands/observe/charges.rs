use super::{Charge, Context, Event, Game, Update, Watch};
use crate::native::game::{
    Result,
    commands::EXECUTED_COUNT,
    politics::leaders::CATEGORY,
    progress::{COUNTRY_PROGRESS, FOCUS, FOCUS_PROGRESS, focus_token},
};
use collector_politics::events::{Event as PowerEvent, Identity, delta_operation};
use engine_executable::executable_tables::commands::Object;
use engine_focus::cnational_focus_progress as focus;
use engine_native::{ccountry, cunit_leader};
use engine_native_parts::cpolitical_status_layout::POLITICAL_POWER;
use engine_sites::{
    Rva,
    linux::{
        FOCUS_REFUND, FOCUS_REFUNDED, FOCUS_SPEND, FOCUS_SPENT, PROMOTION_SPEND, PROMOTION_SPENT,
        RECRUITMENT_SPEND, RECRUITMENT_SPENT,
    },
};
use replay_data::rows::{
    PowerAction, PowerCause, PowerCurrency, PowerObjectKind, PowerOriginKind, PowerSite,
};
use std::io;

const COMMAND_COUNTRY: usize = 0x24;
const COMMAND_FOCUS: usize = 0x28;
const COMMAND_LEADER: usize = 0x24;

enum Stage {
    Pending,
    Paid,
    Declined,
}

impl Charge {
    pub(in crate::native::game::commands) fn read(
        context: &Context,
        command: usize,
        name: &str,
        hour: i32,
    ) -> Option<Result<Box<Self>>> {
        match name {
            "CSetNationalFocusCommand" => {
                Some(Self::focus(context, command, hour, false).map(Box::new))
            }
            "CDropCurrentNationalFocusCommand" => {
                Some(Self::focus(context, command, hour, true).map(Box::new))
            }
            "CPromoteUnitLeaderCommand" => Self::promotion(context, command, hour).transpose(),
            "CCreateUnitLeaderCommand" => {
                Some(Self::recruitment(context, command, hour).map(Box::new))
            }
            _ => None,
        }
    }

    fn recruitment(context: &Context, command: usize, hour: i32) -> Result<Self> {
        let game = &context.game;
        let country = context.canonical(game.field(command, COMMAND_COUNTRY)?)?;
        Ok(Self {
            account: country.pointer,
            subject: command,
            focus: Vec::new(),
            event: PowerEvent {
                country: country.id,
                instance: game.field(country.pointer, ccountry::SURRENDER_TARGET)?,
                hour,
                currency: PowerCurrency::Command,
                cause: PowerCause::LeaderRecruitment,
                site: PowerSite::AddCommandPower,
                ..Default::default()
            },
        })
    }

    fn promotion(context: &Context, command: usize, hour: i32) -> Result<Option<Box<Self>>> {
        let game = &context.game;
        let handle = game.field(command, COMMAND_LEADER)?;
        let Some(leader) = context.reference(handle, Object::Leader)? else {
            return Ok(None);
        };
        if game.field::<u32>(leader, CATEGORY)? != 1 {
            return Ok(None);
        }
        let country = context.canonical(game.field(leader, cunit_leader::OWNER)?)?;
        let mut identity = Identity {
            action: PowerAction::Promote,
            object_kind: PowerObjectKind::Leader,
            ..Default::default()
        };
        identity.set_reference(Some(handle));
        Ok(Some(Box::new(Self {
            account: country.pointer,
            subject: leader,
            focus: Vec::new(),
            event: PowerEvent {
                country: country.id,
                instance: game.field(country.pointer, ccountry::SURRENDER_TARGET)?,
                hour,
                currency: PowerCurrency::Command,
                cause: PowerCause::LeaderPromotion,
                site: PowerSite::SpendCommandPower,
                identity,
                ..Default::default()
            },
        })))
    }

    fn focus(context: &Context, command: usize, hour: i32, refund: bool) -> Result<Self> {
        let game = &context.game;
        let country = context.canonical(game.field(command, COMMAND_COUNTRY)?)?;
        let progress = game.pointer(country.pointer, COUNTRY_PROGRESS)?;
        if game.pointer(progress, 0)? != game.site(FOCUS_PROGRESS)?
            || game.pointer(progress, focus::COUNTRY)? != country.pointer
        {
            return Err("native focus charge owner mismatch");
        }
        let definition = if refund {
            game.pointer(progress, focus::CURRENT)?
        } else {
            game.pointer(command, COMMAND_FOCUS)?
        };
        let key = focus_token(game, definition, FOCUS, |rva| game.site(rva))?
            .ok_or("native focus command without a focus")?;
        Ok(Self {
            account: game.political_status(country.pointer)?,
            subject: progress,
            focus: key,
            event: PowerEvent {
                country: country.id,
                instance: game.field(country.pointer, ccountry::SURRENDER_TARGET)?,
                hour,
                currency: PowerCurrency::Political,
                cause: if refund {
                    PowerCause::FocusRefund
                } else {
                    PowerCause::Focus
                },
                site: PowerSite::AddPoliticalPower,
                identity: Identity {
                    action: if refund {
                        PowerAction::Stop
                    } else {
                        PowerAction::Start
                    },
                    origin_kind: PowerOriginKind::Focus,
                    ..Default::default()
                },
                ..Default::default()
            },
        })
    }

    fn sites(&self) -> Result<(Rva, Rva)> {
        match self.event.cause {
            PowerCause::Focus => Ok((FOCUS_SPEND, FOCUS_SPENT)),
            PowerCause::FocusRefund => Ok((FOCUS_REFUND, FOCUS_REFUNDED)),
            PowerCause::LeaderPromotion => Ok((PROMOTION_SPEND, PROMOTION_SPENT)),
            PowerCause::LeaderRecruitment => Ok((RECRUITMENT_SPEND, RECRUITMENT_SPENT)),
            _ => Err("unknown native power charge"),
        }
    }

    pub(super) fn arm(self: Box<Self>, game: &Game, slot: &mut Event) -> Result<Box<Self>> {
        slot.execute(game, self.sites()?.0)
            .map_err(|_| "native charge watch unavailable")?;
        Ok(self)
    }

    pub(super) fn hit(
        mut self: Box<Self>,
        context: &mut Context,
        regs: &libc::user_regs_struct,
        slot: &mut Event,
        session: Watch,
    ) -> io::Result<Option<Box<Self>>> {
        let outcome = self.sample(context, regs, slot);
        if matches!(outcome, Ok(Stage::Pending)) {
            return Ok(Some(self));
        }
        slot.retarget(session)?;
        if !matches!(outcome, Ok(Stage::Declined)) {
            context.publish(Ok(Update::Charge(outcome.map(|_| self))));
        }
        Ok(None)
    }

    fn sample(
        &mut self,
        context: &Context,
        regs: &libc::user_regs_struct,
        slot: &mut Event,
    ) -> Result<Stage> {
        let game = &context.game;
        let count = game.field(context.session, EXECUTED_COUNT)?;
        let subject = match self.event.cause {
            PowerCause::FocusRefund => regs.r12,
            PowerCause::LeaderRecruitment => regs.r15,
            _ => regs.r14,
        };
        if !context.executing()?
            || context.expected_count != Some(count)
            || regs.rip != slot.watch.address as u64
            || subject as usize != self.subject
        {
            return Err("native power charge left its command");
        }
        let field = match self.event.currency {
            PowerCurrency::Command => ccountry::COMMAND_POWER,
            PowerCurrency::Political => POLITICAL_POWER,
        };
        let balance = game.field::<i64>(self.account, field)?;
        if let Some(requested) = self.event.requested {
            if self.event.site == PowerSite::SpendCommandPower {
                if regs.rax as u8 == 0 && balance == self.event.before {
                    return Ok(Stage::Declined);
                }
                if regs.rax as u8 != 1 || balance != self.event.before.wrapping_add(requested) {
                    return Err("native promotion result and command power balance disagree");
                }
            }
            self.event.after = balance;
            return Ok(Stage::Paid);
        }
        if regs.rdi as usize != self.account {
            return Err("native power charge owner mismatch");
        }
        let requested = match self.event.site {
            PowerSite::SpendCommandPower => game.field::<i64>(regs.rsi as usize, 0)?.wrapping_neg(),
            PowerSite::AddCommandPower => game.field::<i64>(regs.rsi as usize, 0)?,
            PowerSite::AddPoliticalPower => regs.rsi as i64,
            _ => return Err("unknown native power writer"),
        };
        self.event.before = balance;
        self.event.requested = Some(requested);
        self.event.operation = delta_operation(self.event.cause, self.event.requested);
        slot.execute(game, self.sites()?.1)
            .map_err(|_| "native charge result watch unavailable")?;
        Ok(Stage::Pending)
    }
}
