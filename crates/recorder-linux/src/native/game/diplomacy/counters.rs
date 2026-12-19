use super::super::cores::words;
use super::relations::{MILITARY_ACCESS, STATUS_SUBJECT};
use super::{
    Array, Country, Game, PacketHour, Result, STATUS_WAR, WAR, canonical_slot, crelation,
    diplomacy, status,
};
use replay_data::rows::{
    ReservedReverseVisibilityInputs, ReverseZeroVisibilityInputs, ZeroSubjectInputs,
};

const CO_BELLIGERENT: usize = 0x300;

#[derive(Default)]
pub(in crate::native::game) struct CounterDiplomacy {
    pub co_belligerents: Option<Vec<u32>>,
    pub zero_war: Option<[u8; 2]>,
    pub zero_subject: Option<ZeroSubjectInputs>,
    pub forward_visibility: Option<ReverseZeroVisibilityInputs>,
}

impl Game {
    pub(in crate::native::game) fn counter_diplomacy(
        &self,
        country: Country,
        links: &[u32],
    ) -> Result<CounterDiplomacy> {
        let owner = self.diplomacy(country.pointer)?;
        let matrix = self.array(owner, diplomacy::RELATIONS, 8)?;
        let zero = self.relation_cell(owner, matrix, 0)?;
        let forward = self.visibility_inputs(zero, 0, links, false);
        let mut result = CounterDiplomacy {
            forward_visibility: Some(forward),
            ..Default::default()
        };
        if self.field::<u32>(zero, status::TARGET_COUNTRY)? == 0 {
            result.co_belligerents = self.co_belligerents(owner, matrix, zero, links).ok();
            result.zero_war = forward.war;
            result.zero_subject = forward.subject.or_else(|| {
                self.pointer(zero, STATUS_SUBJECT)
                    .and_then(|pointer| self.subject_inputs(pointer, 0, links))
                    .ok()
            });
        }
        Ok(result)
    }

    fn co_belligerents(
        &self,
        owner: usize,
        matrix: Array,
        zero: usize,
        links: &[u32],
    ) -> Result<Vec<u32>> {
        let mut targets = Vec::new();
        if self.field::<u8>(zero, CO_BELLIGERENT)? != 0 {
            targets.push(0);
        }
        for offset in [diplomacy::WARTIME_ALLIES, diplomacy::ENEMY_COUNTRIES] {
            for raw in words(self, self.array(owner, offset, 4)?)? {
                let slot = canonical_slot(links, raw)?;
                if slot == 0 {
                    continue;
                }
                let pair = self.relation_cell(owner, matrix, slot)?;
                if canonical_slot(links, self.field(pair, status::TARGET_COUNTRY)?)? != slot {
                    return Err("native co-belligerent target disagrees with matrix");
                }
                if self.field::<u8>(pair, CO_BELLIGERENT)? != 0 {
                    targets.push(slot);
                }
            }
        }
        targets.sort_unstable();
        targets.dedup();
        Ok(targets)
    }

    pub(in crate::native::game) fn reverse_visibility(
        &self,
        owner: usize,
        links: Array,
        faction: Option<u64>,
    ) -> Result<ReservedReverseVisibilityInputs> {
        let matrix = self.array(owner, diplomacy::RELATIONS, 8)?;
        let links = words(self, links)?;
        let cells = (0..matrix.count)
            .map(|slot| {
                let skip_subject = faction.is_none_or(|handle| slot == 0 && handle != 0);
                self.relation_cell(owner, matrix, slot)
                    .map(|pair| self.visibility_inputs(pair, slot, &links, skip_subject))
                    .ok()
            })
            .collect();
        Ok(ReservedReverseVisibilityInputs {
            sample_hour: PacketHour::Host,
            cells,
        })
    }

    fn visibility_inputs(
        &self,
        pair: usize,
        slot: u32,
        links: &[u32],
        skip_subject: bool,
    ) -> ReverseZeroVisibilityInputs {
        let mut row = ReverseZeroVisibilityInputs {
            war: self.visibility_war(pair).ok(),
            ..Default::default()
        };
        if matches!(row.war, None | Some([1, 0])) {
            return row;
        }
        row.military_access = self
            .pointer(pair, MILITARY_ACCESS)
            .ok()
            .map(|pointer| u8::from(pointer != 0));
        if skip_subject {
            return row;
        }
        row.target = self
            .field(pair, status::TARGET_COUNTRY)
            .ok()
            .filter(|&raw| canonical_slot(links, raw) == Ok(slot));
        row.subject = row.target.and_then(|raw| {
            self.pointer(pair, STATUS_SUBJECT)
                .and_then(|pointer| self.subject_inputs(pointer, raw, links))
                .ok()
        });
        row
    }

    fn visibility_war(&self, pair: usize) -> Result<[u8; 2]> {
        let war = self.pointer(pair, STATUS_WAR)?;
        if war == 0 {
            return Ok([0, 0]);
        }
        self.check(war, WAR, "native visibility war type mismatch")?;
        Ok([1, self.field(war, crelation::RETIRED)?])
    }
}
