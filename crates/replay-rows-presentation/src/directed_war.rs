
use super::*;

type Fact<T> = Result<T, String>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct WarCell {
    pub target_slot: u32,
    pub active: bool,
}
value_struct!(WarCell {
    target_slot: u32,
    active: bool
});

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct DirectedWars {
    pub sample_hour: PacketHour,
    pub receiver_raw_id: i32,
    pub receiver_slot: u32,
    pub matrix_count: u32,
    pub complete_active_domain: bool,
    pub cells: Vec<WarCell>,
    pub refused_slots: Vec<u32>,
}

value_struct!(DirectedWars { sample_hour: PacketHour, receiver_raw_id: i32, receiver_slot: u32, matrix_count: u32, complete_active_domain: bool, cells: Vec<WarCell>, refused_slots: Vec<u32> });
impl OpaqueValue for DirectedWars {}

#[derive(Clone, Copy, Debug)]
pub struct DirectedWarContext<'a> {
    packet: &'a DirectedWars,
}

impl DirectedWars {
    fn validate(&self) -> Fact<()> {
        if self.matrix_count == 0
            || self.matrix_count > i32::MAX as u32
            || self.receiver_slot >= self.matrix_count
            || !self
                .cells
                .windows(2)
                .all(|p| p[0].target_slot < p[1].target_slot)
            || !self.refused_slots.windows(2).all(|p| p[0] < p[1])
            || self
                .cells
                .iter()
                .any(|c| c.target_slot >= self.matrix_count)
            || self.refused_slots.iter().any(|&s| s >= self.matrix_count)
            || self
                .cells
                .iter()
                .any(|c| self.refused_slots.binary_search(&c.target_slot).is_ok())
        {
            return Err("directed war sparse domains invalid or ambiguous".into());
        }
        Ok(())
    }

    pub fn admit(
        &self,
        hour: i32,
        receiver_raw_id: i32,
        receiver_slot: u32,
    ) -> Fact<DirectedWarContext<'_>> {
        self.validate()?;
        if !self.sample_hour.fresh_at(hour) {
            return Err("directed war sample hour mismatch".into());
        }
        if (self.receiver_raw_id, self.receiver_slot) != (receiver_raw_id, receiver_slot) {
            return Err("directed war receiver differs from current CountryLinks".into());
        }
        Ok(DirectedWarContext { packet: self })
    }
}

impl DirectedWarContext<'_> {
    pub fn pointer_active(&self, target_slot: u32) -> Fact<bool> {
        let p = self.packet;
        if target_slot >= p.matrix_count {
            return Err("directed war target outside native matrix".into());
        }
        if p.refused_slots.binary_search(&target_slot).is_ok() {
            return Err(format!("directed war target {target_slot} capture refused"));
        }
        match p
            .cells
            .binary_search_by_key(&target_slot, |cell| cell.target_slot)
        {
            Ok(index) => Ok(p.cells[index].active),
            Err(_) if p.complete_active_domain => Ok(false),
            Err(_) => Err(format!(
                "directed war target {target_slot} has no certified observation"
            )),
        }
    }
}
