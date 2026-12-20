#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AirInputs {
    pub reached: bool,
    pub mission_first: u32,
    pub mission_selected: u32,
    pub mask: u32,
    pub veto: u8,
    pub counter: i32,
    pub limit: i32,
    pub override_reference: u64,
    pub override_resolved: bool,
    pub planes: i32,
    pub capacity_threshold: i64,
    pub capacity_divisor: i32,
    pub active_count: i32,
    pub base_fuel: i64,
    pub country_modifier: Modifier,
    pub ace: u64,
    pub ace_alive: u8,
    pub ace_assigned_wing: u64,
    pub ace_assigned_planes: Option<i32>,
    pub ace_count: i64,
    pub ace_cap: i64,
    pub ace_modifier: Modifier,
    pub ace_country_modifier: Modifier,
    pub air_weight: i64,
    pub mission_cost: i64,
    pub period: u8,
    pub region: Option<u32>,
    pub context_counts: [i32; 24],
    pub context_thresholds: [i64; 24],
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RequestedOperand {
    pub raw: Option<i64>,
    pub present: bool,
    pub effective: i64,
}

pub use RequestedOperand as Modifier;
