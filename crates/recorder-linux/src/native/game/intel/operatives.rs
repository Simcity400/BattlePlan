use super::agencies::Agency;
use super::{Array, Country, Game, OPERATION, OPERATIVE, Result, Rva, TableRows, country_slot};
use engine_native::{
    coperation_instance as instance, creference_registry, operative_action as action,
};
use engine_native_intelligence::{
    cintelligence_agency as agency, coperative_leader as leader,
    coperative_recruitment as recruitment, operative_action_implementation as mission,
};
use replay_data::rows::OperativeMembershipRow;
use std::collections::HashSet;

const RECRUITMENT: Rva = Rva(0x43aa358);
const SKILL: Rva = Rva(0x43ec4a0);
const NULL_SKILL: Rva = Rva(0x43ec7d0);
const SKILL_LEVEL: usize = 0x198;
const SKILL_OBJECT: usize = 0xd60;
const EXPERIENCE: usize = 0xd68;
pub(super) const COOLDOWN_KIND: usize = 0xd84;
pub(super) const COOLDOWN_START: usize = 0xd90;
pub(super) const COOLDOWN_END: usize = 0xda8;
const OPERATION_REFERENCE: usize = 0xe70;
const CAPTURER: usize = 0xea0;
const CAPTURE_HOUR: usize = 0xeb0;
pub(super) const ASSIGNMENT: usize = 0xf70;
const ACTION: usize = 0xf88;
const MISSION: Rva = Rva(0x43aa148);

impl Game {
    pub(super) fn operative_members(&self, agencies: &[Agency], links: Array) -> Result<TableRows> {
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        for agency in agencies {
            let recruitment = agency::RECRUITMENT;
            if agency.body.pointer(recruitment)? != self.site(RECRUITMENT)?
                || agency
                    .body
                    .pointer(recruitment + recruitment::OWNER_COUNTRY)?
                    != agency.country.pointer
            {
                return Err("native operative recruitment owner mismatch");
            }
            let rosters = [
                agency::OPERATIVES,
                recruitment + recruitment::POOL_A,
                recruitment + recruitment::RECRUITABLE_OPERATIVES,
                recruitment + recruitment::NOT_TO_SPY_MASTER,
            ];
            for (kind, offset) in rosters.into_iter().enumerate() {
                let roster = Array::from_header(agency.body.field(offset)?, 8)
                    .ok_or("invalid native operative roster")?;
                seen.clear();
                for (ordinal, pointer) in self.read_slots(roster)?.into_iter().enumerate() {
                    let row = self.operative_member(
                        pointer,
                        agency.country,
                        kind as u8,
                        ordinal as u32,
                        links,
                    )?;
                    if !seen.insert(row.id) {
                        return Err("duplicate native operative in agency roster");
                    }
                    rows.push(row);
                }
            }
        }
        Ok(TableRows::OperativeMemberships(rows))
    }

    fn operative_member(
        &self,
        pointer: usize,
        country: Country,
        roster_kind: u8,
        ordinal: u32,
        links: Array,
    ) -> Result<OperativeMembershipRow> {
        let id = self.reference(pointer, OPERATIVE, leader::HANDLE_TYPE)?;
        if id == 0 {
            return Err("native agency contains a null operative");
        }
        let owner_country = self.field(pointer, leader::OWNER_COUNTRY)?;
        let capturer_country = self.field(pointer, CAPTURER)?;
        let assignment = self.field(pointer, ASSIGNMENT)?;
        let cooldown = assignment == leader::COOLDOWN_ASSIGNMENT;
        let mission = self.mission_implementation(pointer)?;
        let operation = self.field::<u64>(pointer, OPERATION_REFERENCE)?;
        let operation = (operation != 0).then_some(operation);
        let target_country = match assignment {
            leader::MISSION_ASSIGNMENT => mission
                .map(|(_, object)| self.field(object, mission::TARGET_COUNTRY))
                .transpose()?,
            leader::OPERATION_ASSIGNMENT => {
                let handle = operation.ok_or("native operative has no assigned operation")?;
                let object = creference_registry::resolve_linux(self, &self.image, handle)?
                    .ok_or("native operative operation no longer present")?;
                if self.reference(object, OPERATION, instance::REFERENCE_TYPE)? != handle {
                    return Err("native operative operation identity mismatch");
                }
                Some(self.field(object, instance::TARGET_COUNTRY_ID)?)
            }
            _ => None,
        }
        .filter(|&target| target != 0);
        for id in [owner_country, capturer_country]
            .into_iter()
            .chain(target_country)
        {
            if id != 0 {
                country_slot(self, links, id)?;
            }
        }
        Ok(OperativeMembershipRow {
            id,
            owner_country,
            roster_country: country.id,
            roster_kind,
            legacy_description_length: 0,
            assignment,
            experience_raw: self.field(pointer, EXPERIENCE)?,
            skill: self.operative_skill(self.pointer(pointer, SKILL_OBJECT)?)?,
            capturer_country,
            captured_hour: self.field(pointer, CAPTURE_HOUR)?,
            action_variant: mission.map(|(variant, _)| variant),
            ordinal: ordinal.into(),
            target_country: target_country.into(),
            operation: operation.into(),
            name: self.text(pointer + leader::NAME)?.into(),
            cooldown_kind: cooldown
                .then(|| self.field(pointer, COOLDOWN_KIND))
                .transpose()?
                .into(),
            cooldown_start_hour: cooldown
                .then(|| self.field(pointer, COOLDOWN_START))
                .transpose()?
                .into(),
            cooldown_end_hour: cooldown
                .then(|| self.field(pointer, COOLDOWN_END))
                .transpose()?
                .into(),
        })
    }

    fn operative_skill(&self, pointer: usize) -> Result<Option<i32>> {
        if pointer == 0 {
            return Ok(None);
        }
        let class = self.pointer(pointer, 0)?;
        if class != self.site(SKILL)? && class != self.site(NULL_SKILL)? {
            return Err("native operative skill type mismatch");
        }
        (self.field::<u8>(pointer, engine_native_parts::cunit_leader_skill::VALID)? != 0)
            .then(|| self.field(pointer, SKILL_LEVEL))
            .transpose()
    }

    pub(in crate::native::game) fn mission_implementation(
        &self,
        operative: usize,
    ) -> Result<Option<(u32, usize)>> {
        let mission = operative + ACTION;
        self.check(mission, MISSION, "native operative mission type mismatch")?;
        if self.pointer(mission, 8)? != operative {
            return Err("native mission owner mismatch");
        }
        let variant = self.field(mission, action::VARIANT)?;
        let class = match variant {
            0 => return Ok(None),
            action::BUILD_NETWORK => Rva(0x4499400),
            action::QUIET_NETWORK => Rva(0x4499ad8),
            action::COUNTER_INTELLIGENCE => Rva(0x44995b0),
            action::ROOT_OUT_RESISTANCE => Rva(0x4499bd0),
            action::BOOST_IDEOLOGY => Rva(0x4499328),
            action::CONTROL_TRADE => Rva(0x44994d8),
            action::DIPLOMATIC_PRESSURE => Rva(0x4499778),
            action::PROPAGANDA => Rva(0x4499928),
            _ => return Err("unsupported native operative mission"),
        };
        let object = self.pointer(mission, action::IMPLEMENTATION)?;
        self.check(object, class, "native mission implementation mismatch")?;
        Ok(Some((variant, object)))
    }
}
