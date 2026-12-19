use super::super::{COUNTRY, COUNTRY_PRODUCTION, equipment::entries, modifiers::Modifiers};
use super::{
    AGENCY, Array, Block, COUNTRY_AGENCY, CRYPTOLOGY, Country, Game, OPERATIVE, Recorded, Result,
    Rva, Snapshot, TableId, TableRows, country_slot,
};
use engine_executable::modifier_keys::{AGENCY_UPGRADE_TIME, CIVILIAN_FACTORY_USE};
use engine_native::{cfaction, cproduction_status, creference_registry};
use engine_native_intelligence::{
    agency_upgrade_levels as levels, ccaptured_operative_reference as captured,
    ccountry_decryption_state as decrypt, ccryptology as crypto, cintelligence_agency as agency,
    coperative_leader as leader,
};
use engine_native_parts::civ_factory_consumer;
use replay_data::rows::{
    AgencyUpgradeLevelRow, CapturedOperativeReferenceRow, CryptologyRow, IntelligenceAgencyRow,
};
use std::collections::{HashMap, HashSet};

const DECRYPTION_STATE: Rva = Rva(0x43a9fb8);
const BONUS_DAYS: usize = 0x0c;
const CAPTURED: Rva = Rva(0x4499e08);
const CAPTIVE_HANDLE: usize = 0x0c;
const UPGRADE_DATABASE: Rva = Rva(0x454d060);
const UPGRADE_DATABASE_TYPE: Rva = Rva(0x43a9d28);
const UPGRADE: Rva = Rva(0x43a9bf8);
const BRANCH: Rva = Rva(0x43a9c58);
const VALID: usize = 0x0c;
const UPGRADE_BRANCH: usize = 0x240;
const BRANCH_UPGRADES: usize = 0x38;
const PROJECTS_CONSUMER: Rva = Rva(0x449b730);
const FACTION_POINTER: usize = 0x2c8;
const FACTION_UPGRADES: usize = 0x808;
const FACTION_UPGRADE_TYPE: Rva = Rva(0x436cd40);
const ADVISORS: usize = 0x90;
const ADVISOR_STRIDE: usize = 0x188;
const UPGRADE_OWNER: usize = 0xa8;

type Body = Block<{ agency::DEFENSE + 8 }>;

pub(super) struct Agency {
    pub country: Country,
    pub body: Body,
    pub pointer: usize,
}

#[derive(Clone, Copy)]
struct Upgrade {
    branch: usize,
    branch_token: u32,
    token: u32,
}

impl Game {
    pub(super) fn agencies(
        &self,
        state: usize,
        countries: &[Country],
        links: Array,
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        let agencies = self.agency_roster(countries);
        let roster = agencies.as_deref().map_err(|&reason| reason);
        snapshot.group(
            [TableId::IntelligenceAgencies, TableId::AgencyUpgradeLevels],
            roster.and_then(|rows| self.agency_levels(rows)),
        );
        snapshot.scheduled(TableId::Cryptology, hour, full, || {
            self.cryptology_rows(roster?, links)
        });
        snapshot.scheduled(TableId::CapturedOperativeReferences, hour, full, || {
            self.captured_operatives(roster?)
        });
        snapshot.scheduled(TableId::OperativeMemberships, hour, full, || {
            self.operative_members(roster?, links)
        });
        snapshot.scheduled(TableId::OperativeMissions, hour, full, || {
            self.operative_missions(roster?, links, state)
        });
    }

    fn agency_roster(&self, countries: &[Country]) -> Result<Vec<Agency>> {
        let mut rows = Vec::with_capacity(countries.len());
        for &country in countries {
            let pointer = self.pointer(country.pointer, COUNTRY_AGENCY)?;
            if pointer == 0 {
                continue;
            }
            let body = Body::read(self, pointer)?;
            if body.pointer(0)? != self.site(AGENCY)?
                || body.pointer(agency::OWNER_COUNTRY)? != country.pointer
            {
                return Err("native intelligence agency identity mismatch");
            }
            rows.push(Agency {
                country,
                body,
                pointer,
            });
        }
        Ok(rows)
    }

    fn upgrade_database(&self) -> Result<HashMap<usize, Upgrade>> {
        let database = self.pointer(self.site(UPGRADE_DATABASE)?, 0)?;
        self.check(
            database,
            UPGRADE_DATABASE_TYPE,
            "native agency upgrade database mismatch",
        )?;
        let all = self.pointers(database, levels::DATABASE_UPGRADES)?;
        let branches = self.pointers(database, levels::DATABASE_BRANCHES)?;
        let mut by_address = HashMap::new();
        for &branch in branches
            .get(1..)
            .ok_or("native agency branches have no null slot")?
        {
            self.check(branch, BRANCH, "native agency branch type mismatch")?;
            let branch_token = self.field::<u32>(branch, levels::TOKEN)?;
            if self.field::<u8>(branch, VALID)? == 0 || branch_token == 0 {
                return Err("invalid native agency upgrade branch");
            }
            for pointer in self.pointers(branch, BRANCH_UPGRADES)? {
                self.check(pointer, UPGRADE, "native agency upgrade type mismatch")?;
                let token = self.field::<u32>(pointer, levels::TOKEN)?;
                if self.field::<u8>(pointer, VALID)? == 0
                    || token == 0
                    || self.pointer(pointer, UPGRADE_BRANCH)? != branch
                {
                    return Err("invalid native agency upgrade identity");
                }
                if by_address
                    .insert(
                        pointer,
                        Upgrade {
                            branch,
                            branch_token,
                            token,
                        },
                    )
                    .is_some()
                {
                    return Err("duplicate native agency upgrade");
                }
            }
        }
        if all.len() != by_address.len() + 1
            || all
                .iter()
                .skip(1)
                .any(|pointer| !by_address.contains_key(pointer))
        {
            return Err("native upgrade branches differ from the agency upgrade database");
        }
        Ok(by_address)
    }

    fn agency_levels(&self, agencies: &[Agency]) -> Result<[TableRows; 2]> {
        let mut rows = Vec::with_capacity(agencies.len());
        let mut upgrades = Vec::new();
        let mut catalog = None;
        for agency in agencies {
            let country = agency.country;
            let current = agency.body.pointer(agency::CURRENT_UPGRADE)?;
            let held =
                Array::from_header(agency.body.field(levels::ACQUIRED)?, levels::ENTRY_STRIDE)
                    .ok_or("native agency upgrade list invalid")?;
            let mut progress = levels::Current::default();
            if held.count != 0 || current != 0 {
                if catalog.is_none() {
                    catalog = Some(self.upgrade_database()?);
                }
                let definitions = catalog.as_ref().ok_or("native upgrades unavailable")?;
                let mut level = 0;
                for ordinal in 0..held.count {
                    let entry = held
                        .element(ordinal, levels::ENTRY_STRIDE)
                        .ok_or("native agency upgrade outside roster")?;
                    let pointer = self.pointer(entry, 0)?;
                    let upgrade = definitions
                        .get(&pointer)
                        .ok_or("unregistered native agency upgrade")?;
                    let acquired = self.field(entry, 8)?;
                    if pointer == current {
                        level = acquired;
                    }
                    upgrades.push(AgencyUpgradeLevelRow {
                        country: country.id,
                        ordinal,
                        definition_pointer: pointer as u64,
                        branch_pointer: upgrade.branch as u64,
                        upgrade_token: Some(upgrade.token),
                        branch_token: Some(upgrade.branch_token),
                        level: acquired,
                        identity_status: levels::AUTHENTICATED,
                    });
                }
                if current != 0 {
                    let upgrade = definitions
                        .get(&current)
                        .ok_or("unregistered native active agency upgrade")?;
                    progress = self.upgrade_progress(country, current, *upgrade, level)?;
                }
            }
            let active = Array::from_header(agency.body.field(agency::OPERATIVES)?, 8)
                .ok_or("native active operative list invalid")?;
            rows.push(IntelligenceAgencyRow {
                country: country.id,
                upgrade_progress_raw: agency.body.field(agency::UPGRADE_PROGRESS)?,
                defense_raw: agency.body.field(agency::DEFENSE)?,
                active_count: active.count as i32,
                admission_ceiling: agency.body.field(agency::OPERATIVE_ADMISSION_CEILING)?,
                unknown_f0: agency.body.field(agency::UNKNOWN_F0)?,
                name: agency.body.text(self, agency.pointer, agency::NAME)?,
                created: agency.body.field(agency::CREATED)?,
                upgrade_token: progress.upgrade_token.into(),
                upgrade_branch_token: progress.branch_token.into(),
                upgrade_level: progress.level.into(),
                upgrade_identity_status: progress.identity_status.into(),
                upgrade_time_modifier_raw: progress.time_modifier_raw.into(),
                upgrade_factory_use_raw: progress.factory_use_raw.into(),
                upgrade_factories_available: progress.factories_available.into(),
                upgrade_shared_slots: progress.shared_slots.into(),
            });
        }
        Ok([
            TableRows::IntelligenceAgencies(rows),
            TableRows::AgencyUpgradeLevels(upgrades),
        ])
    }

    fn upgrade_progress(
        &self,
        country: Country,
        pointer: usize,
        upgrade: Upgrade,
        level: i32,
    ) -> Result<levels::Current> {
        let registry = Modifiers::read(self)?;
        let [factory_use, time] = self.country_modifiers(
            country.pointer,
            [CIVILIAN_FACTORY_USE, AGENCY_UPGRADE_TIME],
            [
                registry.operands(self, CIVILIAN_FACTORY_USE, b"MODIFIER_CIVILIAN_FACTORY_USE")?,
                registry.operands(self, AGENCY_UPGRADE_TIME, b"MODIFIER_AGENCY_UPGRADE_TIME")?,
            ],
        )?;
        let status = self.pointer(country.pointer, COUNTRY_PRODUCTION)?;
        let consumer = status + cproduction_status::SPECIAL_PROJECTS;
        self.check(
            consumer,
            PROJECTS_CONSUMER,
            "native agency factory consumer mismatch",
        )?;
        Ok(levels::Current {
            upgrade_token: Some(upgrade.token),
            branch_token: Some(upgrade.branch_token),
            level: Some(level.saturating_add(1)),
            identity_status: levels::AUTHENTICATED,
            time_modifier_raw: Some(time),
            factory_use_raw: Some(factory_use),
            factories_available: Some(self.field(consumer, civ_factory_consumer::AVAILABLE)?),
            shared_slots: Some(self.shared_agency_slots(country, pointer, level)?),
        })
    }

    fn shared_agency_slots(&self, country: Country, upgrade: usize, held: i32) -> Result<i32> {
        let diplomacy = self.diplomacy(country.pointer)?;
        if self.country_faction(diplomacy)?.is_none() {
            return Ok(0);
        }
        let faction = self.pointer(diplomacy, FACTION_POINTER)?;
        let status = faction + FACTION_UPGRADES;
        self.check(
            status,
            FACTION_UPGRADE_TYPE,
            "native agency faction upgrade type mismatch",
        )?;
        if self.pointer(status, UPGRADE_OWNER)? != faction {
            return Err("native agency faction upgrade owner mismatch");
        }
        let slots = self.array(status, ADVISORS, ADVISOR_STRIDE)?;
        let mut occupied = 0;
        for ordinal in 0..slots.count {
            let slot = slots
                .element(ordinal, ADVISOR_STRIDE)
                .ok_or("invalid native faction advisor slot")?;
            if self.field::<i32>(slot, cfaction::ADVISOR_SLOT_COUNTRY)? > 0 {
                occupied += 1;
            }
        }
        if occupied > 0 {
            for member in self.pointers(faction, cfaction::MEMBERS)? {
                if member == country.pointer {
                    continue;
                }
                self.check(member, COUNTRY, "native agency sharing country mismatch")?;
                let other = self.pointer(member, COUNTRY_AGENCY)?;
                if other == 0 {
                    continue;
                }
                self.check(other, AGENCY, "native agency sharing partner mismatch")?;
                if self.pointer(other, agency::OWNER_COUNTRY)? != member {
                    return Err("native agency sharing partner owner mismatch");
                }
                let list = self.array(other, levels::ACQUIRED, levels::ENTRY_STRIDE)?;
                for ordinal in 0..list.count {
                    let item = list
                        .element(ordinal, levels::ENTRY_STRIDE)
                        .ok_or("native partner upgrade outside roster")?;
                    if self.pointer(item, 0)? == upgrade && self.field::<i32>(item, 8)? > held {
                        return Ok(occupied);
                    }
                }
            }
        }
        Ok(0)
    }

    fn cryptology_rows(&self, agencies: &[Agency], links: Array) -> Result<TableRows> {
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        for agency in agencies {
            let root = agency.body.pointer(agency::CRYPTOLOGY)?;
            if root == 0 {
                continue;
            }
            self.check(root, CRYPTOLOGY, "native cryptology type mismatch")?;
            if self.pointer(root, crypto::OWNER_COUNTRY)? != agency.country.pointer {
                return Err("native cryptology owner mismatch");
            }
            let list = self.array(root, crypto::DECRYPTION_STATES, decrypt::STRIDE)?;
            seen.clear();
            let first = rows.len();
            rows.extend(entries::<{ decrypt::STRIDE }, _>(self, list, |body| {
                let target_country = body.field(decrypt::TARGET_COUNTRY)?;
                if body.pointer(0)? != self.site(DECRYPTION_STATE)?
                    || !seen.insert(country_slot(self, links, target_country)?)
                {
                    return Err("native decryption state type mismatch or duplicate target");
                }
                Ok(CryptologyRow {
                    owner_country: agency.country.id,
                    target_country,
                    amount_raw: body.field(decrypt::AMOUNT)?,
                    bonus_days: body.field(BONUS_DAYS)?,
                    bonus_active: body.field(decrypt::BONUS_ACTIVE)?,
                    decrypting: body.field(decrypt::DECRYPTING)?,
                    ordinal: Recorded::Value((seen.len() - 1) as u32),
                })
            })?);
            if rows.len() - first != list.count as usize {
                return Err("native cryptology roster incomplete");
            }
        }
        Ok(TableRows::Cryptology(rows))
    }

    fn captured_operatives(&self, agencies: &[Agency]) -> Result<TableRows> {
        let mut rows = Vec::new();
        for agency in agencies {
            let list = Array::from_header(
                agency.body.field(agency::CAPTURED_OPERATIVE_REFERENCES)?,
                captured::STRIDE,
            )
            .ok_or("invalid native captive roster")?;
            for ordinal in 0..list.count {
                let pointer = list
                    .element(ordinal, captured::STRIDE)
                    .ok_or("native captive outside roster")?;
                self.check(pointer, CAPTURED, "native captive type mismatch")?;
                let operative = self.field(pointer, CAPTIVE_HANDLE)?;
                let owner = self
                    .operative_reference(operative)?
                    .map(|object| self.field(object, leader::OWNER_COUNTRY))
                    .transpose()?;
                rows.push(CapturedOperativeReferenceRow {
                    country: agency.country.id,
                    ordinal,
                    operative,
                    owner,
                });
            }
        }
        Ok(TableRows::CapturedOperativeReferences(rows))
    }

    pub(in crate::native::game) fn operative_reference(
        &self,
        handle: u64,
    ) -> Result<Option<usize>> {
        let Some(object) = creference_registry::resolve_linux(self, &self.image, handle)? else {
            return Ok(None);
        };
        if self.reference(object, OPERATIVE, leader::HANDLE_TYPE)? != handle {
            return Err("native operative reference identity mismatch");
        }
        Ok(Some(object))
    }
}
