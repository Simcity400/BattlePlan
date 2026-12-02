pub const TAKEN: u8 = 0;
pub const REENABLE: u8 = 1;
pub const REMOVAL: u8 = 2;
pub const TIMED: u8 = 3;
pub const TARGETED: u8 = 4;
pub const TARGETED_TIMED: u8 = 5;

pub const EVENT_FEED_HISTORY_NOT_RECORDED: &str = "event feed history was not recorded at this hour";
pub const EVENT_FEED_HISTORY_INCOMPLETE: &str = "event feed history was incomplete or refused at this hour";
pub const COUNTRY_DECISION_STATE_REFUSED: &str = "decision state for this country was refused at this hour";
pub const DECISION_OCCURRENCE_NOT_FOUND: &str = "decision occurrence was not found in event feed history";
pub const DECISION_CONTAINER_NOT_RECORDED: &str = "decision container or instance metadata was not recorded";
pub const DECISION_INSTANCE_MISMATCH: &str = "decision card edges belong to different decision instances";
pub const DECISION_NO_MISSION_LIFECYCLE: &str = "decision has no mission lifecycle state";

pub const NO_SELECTION_COST: &str = "No selection cost";
pub const NO_PP_COST: &str = "No political power cost";
pub const NO_CP_COST: &str = "No command power cost";
pub const PP_COST_NOT_RECORDED: &str = "Political power cost was not recorded";
pub const CP_COST_NOT_RECORDED: &str = "Command power cost was not recorded";
pub const PARTIAL_PP_COST: &str = "Part of the political power cost was not recorded";
pub const PARTIAL_CP_COST: &str = "Part of the command power cost was not recorded";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifecycle {
    Active,
    Available,
    Completed,
    Failed { observed_hour: i32 },
    Aborted,
    ReEnableCooldown,
    Unsupported { raw: i32 },
    NotApplicable { reason: &'static str },
    NotRecorded { reason: &'static str },
}

impl Lifecycle {
    pub fn is_applicable(self) -> bool {
        !matches!(self, Self::NotApplicable { .. })
    }
}

pub fn decode_lifecycle(container: u8, lifecycle: i32, observed_hour: i32) -> Lifecycle {
    match container {
        TIMED => match lifecycle {
            0 => Lifecycle::Active,
            1 => Lifecycle::Completed,
            2 => Lifecycle::Failed { observed_hour },
            3 => Lifecycle::Aborted,
            4 => Lifecycle::ReEnableCooldown,
            raw => Lifecycle::Unsupported { raw },
        },
        TARGETED | TARGETED_TIMED => match lifecycle {
            0 => Lifecycle::Available,
            1 => Lifecycle::Completed,
            2 => Lifecycle::ReEnableCooldown,
            3 => Lifecycle::Failed { observed_hour },
            4 => Lifecycle::Aborted,
            raw => Lifecycle::Unsupported { raw },
        },
        TAKEN | REENABLE | REMOVAL => Lifecycle::NotApplicable { reason: DECISION_NO_MISSION_LIFECYCLE },
        _ => Lifecycle::NotRecorded { reason: DECISION_CONTAINER_NOT_RECORDED },
    }
}

#[expect(clippy::too_many_arguments, reason = "Decision lifecycle verification checks every recorded witness field together")]
pub fn resolve_lifecycle_change(
    container: Option<u8>,
    valid_operation: bool,
    expects_lifecycle: bool,
    event_instance: Option<u32>,
    script_instance: Option<u32>,
    event_lifecycle: Option<i32>,
    script_lifecycle: Option<i32>,
    observed_hour: i32,
) -> Lifecycle {
    if container.is_some_and(|c| matches!(c, TAKEN | REENABLE | REMOVAL)) {
        return Lifecycle::NotApplicable { reason: DECISION_NO_MISSION_LIFECYCLE };
    }
    if event_lifecycle.is_none() && script_lifecycle.is_none() {
        if expects_lifecycle {
            return Lifecycle::NotRecorded { reason: DECISION_CONTAINER_NOT_RECORDED };
        }
        return Lifecycle::NotApplicable { reason: DECISION_NO_MISSION_LIFECYCLE };
    }
    let Some(container) = container else {
        return Lifecycle::NotRecorded { reason: DECISION_CONTAINER_NOT_RECORDED };
    };
    if !valid_operation {
        return Lifecycle::NotRecorded { reason: DECISION_CONTAINER_NOT_RECORDED };
    }
    let Some(instance) = script_instance else {
        return Lifecycle::NotRecorded { reason: DECISION_CONTAINER_NOT_RECORDED };
    };
    if event_instance.is_some_and(|recorded| recorded != instance) {
        return Lifecycle::NotRecorded { reason: DECISION_CONTAINER_NOT_RECORDED };
    }
    let Some(lifecycle) = script_lifecycle else {
        return Lifecycle::NotRecorded { reason: DECISION_CONTAINER_NOT_RECORDED };
    };
    if event_lifecycle != Some(lifecycle) {
        return Lifecycle::NotRecorded { reason: DECISION_CONTAINER_NOT_RECORDED };
    }
    decode_lifecycle(container, lifecycle, observed_hour)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndKind {
    Completed,
    Cancelled,
    TimedOut,
    Removed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardStatus {
    Active,
    Available,
    Taken,
    Completed,
    Failed,
    Aborted,
    Cancelled,
    TimedOut,
    Removed,
    Unsupported(i32),
}

pub fn resolve_card_status(
    end: Option<EndKind>,
    has_timer: bool,
    has_active_edge: bool,
    has_selected_edge: bool,
    lifecycle: Option<Lifecycle>,
) -> CardStatus {
    let mut status = match end {
        Some(EndKind::Completed) => CardStatus::Completed,
        Some(EndKind::Cancelled) => CardStatus::Cancelled,
        Some(EndKind::TimedOut) => CardStatus::TimedOut,
        Some(EndKind::Removed) => CardStatus::Removed,
        None if has_timer || has_active_edge => CardStatus::Active,
        None => CardStatus::Taken,
    };
    if end.is_none() && !has_timer && !has_selected_edge && matches!(lifecycle, Some(Lifecycle::Available)) {
        return CardStatus::Available;
    }
    match lifecycle {
        Some(Lifecycle::Failed { .. }) => status = CardStatus::Failed,
        Some(Lifecycle::Unsupported { raw }) => status = CardStatus::Unsupported(raw),
        Some(Lifecycle::Completed) if end.is_none() && status == CardStatus::Active => status = CardStatus::Completed,
        Some(Lifecycle::Aborted) if end.is_none() && status == CardStatus::Active => status = CardStatus::Aborted,
        _ => {}
    }
    status
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CostReading {
    pub chargeable: bool,
    pub partial_read: bool,
    pub political: Option<Option<i64>>,
    pub command: Option<Option<i64>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurrencyCost {
    NotApplicable(&'static str),
    NotRecorded(&'static str),
    Known(i128),
    Partial { spent_raw: i128, reason: &'static str },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CurrencyAcc {
    sum: i128,
    seen_value: bool,
    nonzero: bool,
    unread: bool,
}

impl CurrencyAcc {
    fn push(&mut self, reading: Option<Option<i64>>, chargeable: bool, proven: bool) {
        match reading {
            Some(Some(raw)) => {
                self.sum = self.sum.saturating_add(i128::from(raw));
                self.seen_value = true;
                if raw != 0 {
                    self.nonzero = true;
                }
            }
            Some(None) => {}
            None => {
                if chargeable || proven {
                    self.unread = true;
                }
            }
        }
    }

    fn resolve(self, any_chargeable: bool, any_proven: bool, no_cost: &'static str, missing: &'static str, partial: &'static str) -> CurrencyCost {
        if !any_chargeable && !any_proven {
            return CurrencyCost::NotApplicable(NO_SELECTION_COST);
        }
        if self.seen_value && (self.nonzero || self.unread) {
            let spent_raw = self.sum.saturating_neg();
            if self.unread {
                return CurrencyCost::Partial { spent_raw, reason: partial };
            }
            return CurrencyCost::Known(spent_raw);
        }
        if self.unread {
            return CurrencyCost::NotRecorded(missing);
        }
        CurrencyCost::NotApplicable(no_cost)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CostAccumulator {
    any_chargeable: bool,
    any_proven: bool,
    political: CurrencyAcc,
    command: CurrencyAcc,
}

impl CostAccumulator {
    pub fn push(&mut self, reading: CostReading) {
        let (pp, cp) = if reading.partial_read { (None, None) } else { (reading.political, reading.command) };
        let proven = matches!(pp, Some(Some(_))) || matches!(cp, Some(Some(_)));
        self.any_chargeable |= reading.chargeable;
        self.any_proven |= proven;
        self.political.push(pp, reading.chargeable, proven);
        self.command.push(cp, reading.chargeable, proven);
    }

    pub fn political(&self) -> CurrencyCost {
        self.political.resolve(self.any_chargeable, self.any_proven, NO_PP_COST, PP_COST_NOT_RECORDED, PARTIAL_PP_COST)
    }

    pub fn command(&self) -> CurrencyCost {
        self.command.resolve(self.any_chargeable, self.any_proven, NO_CP_COST, CP_COST_NOT_RECORDED, PARTIAL_CP_COST)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_lifecycle_maps_each_container_without_guessing() {
        assert_eq!(decode_lifecycle(TIMED, 0, 100), Lifecycle::Active);
        assert_eq!(decode_lifecycle(TIMED, 1, 100), Lifecycle::Completed);
        assert_eq!(decode_lifecycle(TIMED, 2, 100), Lifecycle::Failed { observed_hour: 100 });
        assert_eq!(decode_lifecycle(TIMED, 3, 100), Lifecycle::Aborted);
        assert_eq!(decode_lifecycle(TIMED, 4, 100), Lifecycle::ReEnableCooldown);
        assert_eq!(decode_lifecycle(TIMED, 99, 100), Lifecycle::Unsupported { raw: 99 });

        for container in [TARGETED, TARGETED_TIMED] {
            assert_eq!(decode_lifecycle(container, 0, 100), Lifecycle::Available);
            assert_eq!(decode_lifecycle(container, 1, 100), Lifecycle::Completed);
            assert_eq!(decode_lifecycle(container, 2, 100), Lifecycle::ReEnableCooldown);
            assert_eq!(decode_lifecycle(container, 3, 100), Lifecycle::Failed { observed_hour: 100 });
            assert_eq!(decode_lifecycle(container, 4, 100), Lifecycle::Aborted);
            assert_eq!(decode_lifecycle(container, -7, 100), Lifecycle::Unsupported { raw: -7 });
        }
        for container in [TAKEN, REENABLE, REMOVAL] {
            assert_eq!(decode_lifecycle(container, 2, 100), Lifecycle::NotApplicable { reason: DECISION_NO_MISSION_LIFECYCLE });
        }
        assert_eq!(decode_lifecycle(255, 2, 100), Lifecycle::NotRecorded { reason: DECISION_CONTAINER_NOT_RECORDED });
    }

    #[test]
    fn resolve_lifecycle_change_verifies_container_operation_instance_and_value() {
        assert_eq!(
            resolve_lifecycle_change(Some(TIMED), true, true, Some(50), Some(50), Some(2), Some(2), 101),
            Lifecycle::Failed { observed_hour: 101 }
        );
        assert_eq!(
            resolve_lifecycle_change(Some(TARGETED_TIMED), true, true, Some(50), Some(50), Some(4), Some(4), 101),
            Lifecycle::Aborted
        );
        assert_eq!(
            resolve_lifecycle_change(Some(TAKEN), true, false, None, None, None, None, 101),
            Lifecycle::NotApplicable { reason: DECISION_NO_MISSION_LIFECYCLE }
        );
        assert_eq!(
            resolve_lifecycle_change(None, false, false, None, None, None, None, 101),
            Lifecycle::NotApplicable { reason: DECISION_NO_MISSION_LIFECYCLE }
        );
        assert_eq!(
            resolve_lifecycle_change(None, false, true, None, None, None, None, 101),
            Lifecycle::NotRecorded { reason: DECISION_CONTAINER_NOT_RECORDED }
        );
        assert_eq!(
            resolve_lifecycle_change(Some(TIMED), false, true, Some(50), Some(50), Some(2), Some(2), 101),
            Lifecycle::NotRecorded { reason: DECISION_CONTAINER_NOT_RECORDED }
        );
        assert_eq!(
            resolve_lifecycle_change(Some(TIMED), true, true, Some(50), Some(51), Some(2), Some(2), 101),
            Lifecycle::NotRecorded { reason: DECISION_CONTAINER_NOT_RECORDED }
        );
        assert_eq!(
            resolve_lifecycle_change(Some(TIMED), true, true, Some(50), Some(50), Some(2), Some(3), 101),
            Lifecycle::NotRecorded { reason: DECISION_CONTAINER_NOT_RECORDED }
        );
    }

    #[test]
    fn resolve_card_status_applies_failed_aborted_available_and_unsupported_rules() {
        assert_eq!(resolve_card_status(None, false, false, true, None), CardStatus::Taken);
        assert_eq!(resolve_card_status(None, true, false, true, None), CardStatus::Active);
        assert_eq!(resolve_card_status(None, false, true, false, Some(Lifecycle::Available)), CardStatus::Available);
        assert_eq!(resolve_card_status(Some(EndKind::TimedOut), true, true, false, Some(Lifecycle::Failed { observed_hour: 10 })), CardStatus::Failed);
        assert_eq!(resolve_card_status(None, true, true, false, Some(Lifecycle::Aborted)), CardStatus::Aborted);
        assert_eq!(resolve_card_status(None, true, true, false, Some(Lifecycle::Completed)), CardStatus::Completed);
        assert_eq!(resolve_card_status(Some(EndKind::Cancelled), true, true, false, Some(Lifecycle::Aborted)), CardStatus::Cancelled);
        assert_eq!(resolve_card_status(Some(EndKind::Removed), false, false, true, Some(Lifecycle::Unsupported { raw: 9 })), CardStatus::Unsupported(9));
    }

    #[test]
    fn cost_accumulator_sums_spent_power_and_reports_unread_or_partial_currencies() {
        let mut mission_only = CostAccumulator::default();
        mission_only.push(CostReading { chargeable: false, partial_read: false, political: None, command: None });
        assert_eq!(mission_only.political(), CurrencyCost::NotApplicable(NO_SELECTION_COST));
        assert_eq!(mission_only.command(), CurrencyCost::NotApplicable(NO_SELECTION_COST));

        let mut pp_only = CostAccumulator::default();
        pp_only.push(CostReading { chargeable: true, partial_read: false, political: Some(Some(-5_000_000)), command: Some(Some(0)) });
        assert_eq!(pp_only.political(), CurrencyCost::Known(5_000_000));
        assert_eq!(pp_only.command(), CurrencyCost::NotApplicable(NO_CP_COST));

        let mut mixed_unread = CostAccumulator::default();
        mixed_unread.push(CostReading { chargeable: true, partial_read: false, political: Some(Some(-2_500_000)), command: None });
        assert_eq!(mixed_unread.political(), CurrencyCost::Known(2_500_000));
        assert_eq!(mixed_unread.command(), CurrencyCost::NotRecorded(CP_COST_NOT_RECORDED));

        mixed_unread.push(CostReading { chargeable: true, partial_read: true, political: Some(Some(-1_000_000)), command: Some(Some(-500_000)) });
        assert_eq!(mixed_unread.political(), CurrencyCost::Partial { spent_raw: 2_500_000, reason: PARTIAL_PP_COST });
        assert_eq!(mixed_unread.command(), CurrencyCost::NotRecorded(CP_COST_NOT_RECORDED));

        let mut both_currencies = CostAccumulator::default();
        both_currencies.push(CostReading { chargeable: true, partial_read: false, political: Some(Some(-5_000_000)), command: Some(Some(-2_500_000)) });
        both_currencies.push(CostReading { chargeable: true, partial_read: false, political: Some(Some(1_000_000)), command: Some(None) });
        assert_eq!(both_currencies.political(), CurrencyCost::Known(4_000_000));
        assert_eq!(both_currencies.command(), CurrencyCost::Known(2_500_000));
    }
}
