
use crate::status::{self, DebugValue, DisplayValue};
use engine_fixed_layout::fixed_layout::Report;
use replay_data::rows::TABLE_COUNT;
use replay_derive::{fixed_layout::FAMILIES, fixed_layout::Family};
use replay_frame::{frame::TableInput, frame::TableView};
use serde::Serialize;
use std::{fmt, io};

pub type Layout = Result<Report, &'static str>;

pub fn task_force_eta_guard(layout: Option<&Layout>) -> Result<(), &'static str> {
    let Some(Ok(report)) = layout else {
        return Err("fresh task-force modifier layout unverified");
    };
    let family = replay_derive::fixed_layout::TASK_FORCE_COUNTER_ETA;
    if report.failure(family.keys, family.tokens).is_some() {
        Err("fresh task-force modifier layout mismatch")
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Refusal {
    Failure(engine_fixed_layout::fixed_layout::Failure),
    Unverified(&'static str),
}
impl fmt::Display for Refusal {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Failure(failure) => failure.fmt(out),
            Self::Unverified(reason) => write!(out, "fixed layout unverified: {reason}"),
        }
    }
}
#[derive(Clone, Copy)]
struct FamilyReason {
    family: Family,
    refusal: Refusal,
}
impl fmt::Display for FamilyReason {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{} refused: {}", self.family.name, self.refusal)
    }
}
fn refusal(layout: &Layout, family: Family) -> Option<FamilyReason> {
    let refusal = match layout {
        Ok(report) => Refusal::Failure(report.failure(family.keys, family.tokens)?),
        Err(reason) => Refusal::Unverified(reason),
    };
    Some(FamilyReason { family, refusal })
}

pub fn apply(tables: &mut [TableInput; TABLE_COUNT], layout: &Layout) -> io::Result<()> {
    if layout.is_ok_and(|report| report.is_verified()) {
        return Ok(());
    }
    for table in replay_data::rows::TableId::ALL {
        let mut reason = String::new();
        for family in FAMILIES
            .iter()
            .copied()
            .filter(|family| family.tables.contains(&table))
        {
            if let Some(refusal) = refusal(layout, family) {
                crate::roster::add_reason(&mut reason, format_args!("{refusal}"))?;
            }
        }
        if !reason.is_empty() {
            tables[table.index()] = TableInput::Sampled(TableView::Unavailable { reason });
        }
    }
    Ok(())
}

pub fn status(report: Option<&Report>) -> impl Serialize + '_ {
    let Some(report) = report else {
        return status::Choice::First(status::status!({"state": "unverified"}));
    };
    status::Choice::Second(status::status!({
        "state": if report.is_verified() { "verified" } else { "refused" },
        "static_token_maximum": report.static_token_maximum,
        "modifier_keys_checked": report.modifiers.len(),
        "static_tokens_checked": engine_fixed_layout::fixed_layout::TOKENS.len(),
        "layout_failures": status::sequence(report.failures().map(DisplayValue)),
        "refusals": status::sequence(FAMILIES.iter().copied().filter_map(move |family| {
            refusal(&Ok(*report), family).map(|reason| status::status!({
                "tables": status::sequence(family.tables.iter().map(DebugValue)),
                "reason": DisplayValue(reason),
            }))
        })),
    }))
}

