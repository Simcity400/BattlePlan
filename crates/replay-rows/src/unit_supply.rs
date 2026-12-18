use super::*;
use crate::value::value_struct;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct UnitSupplyDemand {
    pub count: i32,
    pub value: i64,
}
value_struct!(UnitSupplyDemand {
    count: i32,
    value @ UnitSupplyInputs::STEP: i64
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct UnitSupplyOrigin {
    pub province: i32,
    pub requested: i64,
    pub received: i64,
}
value_struct!(UnitSupplyOrigin {
    province: i32,
    requested @ UnitSupplyInputs::STEP: i64,
    received @ UnitSupplyInputs::STEP: i64
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct UnitSupplyInputs {
    pub asked: i64,
    pub received: i64,
    pub from_state: i64,
    pub air_drops: i64,
    pub disruption: i64,
    pub division_demand: UnitSupplyDemand,
    pub airplane_demand: UnitSupplyDemand,
    pub ship_demand: UnitSupplyDemand,
    pub origins: Option<Vec<UnitSupplyOrigin>>,
}
impl UnitSupplyInputs {
    pub const STEP: crate::display::Step =
        crate::display::Step::fixed5(1_000, crate::display::Rounding::HalfAwayFromZeroNonzero);
}
value_struct!(UnitSupplyInputs {
    asked @ Self::STEP: i64,
    received @ Self::STEP: i64,
    from_state @ Self::STEP: i64,
    air_drops @ Self::STEP: i64,
    disruption @ Self::STEP: i64,
    division_demand: UnitSupplyDemand,
    airplane_demand: UnitSupplyDemand,
    ship_demand: UnitSupplyDemand,
    origins: Option<Vec<UnitSupplyOrigin>>
});
impl OpaqueValue for UnitSupplyInputs {}
