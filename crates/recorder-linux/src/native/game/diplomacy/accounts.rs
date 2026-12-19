use super::super::{equipment::entries, modifiers::Modifiers};
use super::{Block, Country, FactionMemberRow, Game, Result, Rva, TableRows, canonical_slot};
use engine_native::cfaction_member_status as account;
use engine_native_memory::cpdx_array::Array;
use replay_data::rows::FactionAccountRow;
use std::collections::HashMap;

const UPGRADE: Rva = Rva(0x4496288);
const EMPTY_UPGRADES: Rva = Rva(0x454e300);
const STRIDE: usize = 0xc8;
const CONTRIBUTION: usize = 0x70;
const CONTRIBUTION_GAIN: usize = 0x78;
const PREVIOUS_WAR_SCORE: usize = 0xa8;
const COMPLETED_GOALS: usize = 0xb0;

impl Game {
    pub(super) fn faction_accounts(
        &self,
        system: usize,
        countries: &[(Country, usize)],
        members: &[FactionMemberRow],
        links: Result<&[u32]>,
    ) -> Result<TableRows> {
        let accounts = self.array(system, account::ACCOUNTS, STRIDE)?;
        let mut active = HashMap::new();
        for &(country, _) in countries {
            if members
                .binary_search_by_key(&country.id, |row| row.country)
                .is_ok()
            {
                if country.canonical_slot >= accounts.count {
                    return Err("native faction member missing account");
                }
                active.insert(country.canonical_slot, country);
            }
        }
        let modifiers = Modifiers::read(self).and_then(|source| {
            let [population_growth, subject_gain] = account::SUBJECT_MODIFIERS;
            Ok([
                source.operands(
                    self,
                    population_growth,
                    b"MODIFIER_GLOBAL_MONTHLY_POPULATION",
                )?,
                source.operands(
                    self,
                    subject_gain,
                    b"MODIFIER_FACTION_SUBJECT_CONTRIBUTION_GAIN",
                )?,
            ])
        });
        let mut rows = Vec::new();
        let bodies = entries::<STRIDE, _>(self, accounts, Ok)?;
        for (index, body) in bodies.into_iter().enumerate() {
            let account = index as u32;
            let country = body.field(account::COUNTRY)?;
            let [population_growth, contribution_subject_gain] =
                if let Some(member) = active.get(&account) {
                    if country == 0
                        || country != member.id && canonical_slot(links?, country)? != account
                    {
                        return Err("native faction account country differs from member");
                    }
                    self.country_modifiers(member.pointer, account::SUBJECT_MODIFIERS, modifiers?)?
                        .map(Some)
                } else {
                    [None; 2]
                };
            let upgrades = self.account_upgrades(&body, account::UPGRADES)?;
            let (upgrade_groups, upgrade_tokens) = upgrades
                .into_iter()
                .map(|entry| (entry.group, entry.token))
                .unzip();
            let goals = Array::from_header(body.field(COMPLETED_GOALS)?, 8)
                .ok_or("invalid native faction member goals")?;
            let mut completed_goals = Vec::new();
            for goal in self.read_slots(goals)? {
                completed_goals.push(self.faction_goal_token(goal)?.map_or(u64::MAX, u64::from));
            }
            rows.push(FactionAccountRow {
                account,
                country,
                contribution_subject_gain,
                population_growth,
                influence_share_raw: body.field(account::INFLUENCE_SHARE)?,
                projection_share_raw: body.field(account::POWER_PROJECTION_SHARE)?,
                projection_rank: body.field(account::POWER_PROJECTION_RANK)?,
                initiative_raw: body.field(account::INITIATIVE)?,
                contribution_raw: body.field(CONTRIBUTION)?,
                contribution_gain_a_raw: body.field(CONTRIBUTION_GAIN)?,
                contribution_gain_b_raw: body.field(CONTRIBUTION_GAIN + 8)?,
                previous_war_score_raw: body.field(PREVIOUS_WAR_SCORE)?,
                upgrade_groups,
                upgrade_tokens,
                completed_goals,
                ..Default::default()
            });
            for (kind, offset) in [(1, account::INFLUENCE), (2, account::POWER_PROJECTION)] {
                let list = Array::from_header(body.field(offset)?, 8)
                    .ok_or("invalid native faction account statistics")?;
                let values = entries(self, list, |value: Block<8>| {
                    Ok(i64::from_le_bytes(value.0))
                })?;
                for (ordinal, statistic_raw) in values.into_iter().enumerate() {
                    rows.push(FactionAccountRow {
                        account,
                        kind,
                        ordinal: ordinal as u32,
                        statistic_raw,
                        ..Default::default()
                    });
                }
            }
        }
        Ok(TableRows::FactionAccounts(rows))
    }

    pub(super) fn faction_upgrades(&self, address: usize) -> Result<Vec<account::Upgrade>> {
        self.account_upgrades(&Block::<0x18>::read(self, address)?, 0)
    }

    fn account_upgrades<const N: usize>(
        &self,
        body: &Block<N>,
        offset: usize,
    ) -> Result<Vec<account::Upgrade>> {
        const NODE: usize = 0x18;
        const DISTANCE: usize = 4;
        const GROUP: usize = 8;
        const DEFINITION: usize = 0x10;
        const TOKEN: usize = 8;
        let storage = body.pointer(offset)?;
        let count = body.field::<u32>(offset + 8)?;
        let mask = body.field::<u32>(offset + 0xc)?;
        let tail = body.field::<u8>(offset + 0x10)?;
        let mut upgrades = Vec::new();
        if storage == self.site(EMPTY_UPGRADES)? {
            if count != 0 || mask != 0 || tail != 0 {
                return Err("invalid native faction upgrade sentinel");
            }
            return Ok(upgrades);
        }
        let buckets = mask
            .checked_add(1)
            .ok_or("native faction upgrade mask overflow")?;
        if storage == 0
            || !buckets.is_power_of_two()
            || count > mask
            || u32::from(tail) != buckets.trailing_zeros() + 2
        {
            return Err("invalid native faction upgrade storage");
        }
        let slots = buckets as usize + usize::from(tail);
        if self.field::<u8>(storage, slots * NODE + DISTANCE)? != u8::MAX {
            return Err("native faction upgrade end sentinel mismatch");
        }
        for index in 0..slots {
            let node = Block::<NODE>::read(self, storage + index * NODE)?;
            let distance = node.field::<u8>(DISTANCE)?;
            if distance == 0 {
                continue;
            }
            let home = (node.field::<u32>(0)? & mask) as usize;
            if distance > tail
                || home + usize::from(distance) - 1 != index
                || upgrades.len() == count as usize
            {
                return Err("invalid native faction upgrade probe");
            }
            let definition = node.pointer(DEFINITION)?;
            self.check(
                definition,
                UPGRADE,
                "native faction upgrade definition type mismatch",
            )?;
            upgrades.push(account::Upgrade {
                group: node.field(GROUP)?,
                token: self.field(definition, TOKEN)?,
            });
        }
        if upgrades.len() != count as usize {
            return Err("native faction upgrade selection incomplete");
        }
        Ok(upgrades)
    }
}
