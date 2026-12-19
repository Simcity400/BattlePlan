#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Operands {
    pub country: u32,
    pub random: [u32; 2],
    pub bindings: [u32; 3],
    pub state: i32,
    pub references: [u64; 9],
    pub strategic_region: Option<u32>,
    pub combat_context_unrecorded: bool,
    pub target_storage_unrecorded: bool,
    pub tooltip_storage_unrecorded: bool,
}
