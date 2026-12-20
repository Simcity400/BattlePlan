use super::super::{
    appearance::{LEADER, LEADER_IDEOLOGY, PARTY},
    equipment::entries,
    ordered, read_blocks,
};
use super::{
    Block, Country, Game, Recorded, Result, Snapshot, TableRows,
    characters::{ADVISOR, Character},
    party, status,
};
use engine_native::{cadvisor, cscientist};
use engine_native_memory::cpdx_array::Array;
use engine_native_parts::{
    ccountry_leader_layout as leader, character_advisor_node as advisor_node,
    character_leader_node as leader_node, modifier_entry,
};
use engine_sites::Rva;
use replay_data::rows::{
    AdvisorModifierCache, AdvisorRoleRow, CachedModifier, CharacterRoleTraitRow,
    CountryLeaderRoleRow, PartyLeaderRow, TableId,
};
use std::collections::HashMap;

const LEADER_ROLES: usize = 0x98;
const ADVISOR_ROLES: usize = 0xd0;
const SCIENTIST: usize = 0xf8;
const LEADER_ID: usize = 0x138;
const ADVISOR_MODIFIERS: usize = 0x1a0;
const TOOLTIP_BUCKETS: usize = 0x208;
const TOOLTIP_STRIDE: usize = 0x28;
const LEADER_TRAIT: Rva = Rva(0x43ab6f8);
const TRAIT_ORDINAL: usize = 0x188;
const SCIENTIST_TYPE: Rva = Rva(0x435f998);
const SCIENTIST_TRAIT: Rva = Rva(0x435fd98);

struct Leader {
    pointer: usize,
    character: u32,
    country: u32,
    ideology: i32,
}

struct Advisor {
    pointer: usize,
    character: u32,
    country: u32,
    ordinal: u32,
    key: Vec<u8>,
}

impl Game {
    pub(super) fn character_roles(
        &self,
        characters: Result<&[Character]>,
        countries: &[Country],
        snapshot: &mut Snapshot,
    ) {
        let leaders = characters.and_then(|roster| self.leader_roles(roster));
        let advisors = characters.and_then(|roster| self.advisor_roles(roster));
        let leaders = leaders.as_deref().map_err(|&reason| reason);
        snapshot.record(
            TableId::CountryLeaderRoles,
            leaders.map(|roles| self.leader_rows(roles)),
        );
        snapshot.record(
            TableId::PartyLeaders,
            leaders.and_then(|roles| self.party_leaders(countries, roles)),
        );
        snapshot.record(
            TableId::CharacterRoleTraits,
            advisors
                .as_deref()
                .map_err(|&reason| reason)
                .and_then(|roles| self.role_traits(characters?, leaders?, roles)),
        );
        snapshot.record(
            TableId::AdvisorRoles,
            advisors.and_then(|roles| self.advisor_rows(roles)),
        );
    }

    fn leader_roles(&self, roster: &[Character]) -> Result<Vec<Leader>> {
        let mut roles = Vec::new();
        for character in roster {
            let mut previous = None;
            ordered::walk::<{ leader_node::SIZE }, _>(
                self,
                character.pointer + LEADER_ROLES,
                &character.body.0[LEADER_ROLES..],
                |_, _, node| {
                    let ideology = node.field::<i32>(leader_node::IDEOLOGY)?;
                    if previous.is_some_and(|key| key >= ideology) {
                        return Err("native character ideology keys out of order");
                    }
                    previous = Some(ideology);
                    let pointer = node.pointer(leader_node::LEADER)?;
                    let header = Block::<{ leader::CHARACTER + 8 }>::read(self, pointer)?;
                    if header.pointer(0)? != self.site(LEADER)? {
                        return Err("native character leader role type mismatch");
                    }
                    if header.pointer(leader::CHARACTER)? != character.pointer {
                        return Err("native leader role belongs to another character");
                    }
                    roles.push(Leader {
                        pointer,
                        character: character.id,
                        country: character.country,
                        ideology,
                    });
                    Ok(())
                },
            )?;
        }
        Ok(roles)
    }

    fn current_ideology(&self, role: usize) -> Result<Option<u32>> {
        let ideology = self.pointer(role, LEADER_IDEOLOGY)?;
        (ideology != 0)
            .then(|| self.ideology_id(ideology))
            .transpose()
    }

    fn leader_rows(&self, roles: &[Leader]) -> TableRows {
        let mut rows = Vec::with_capacity(roles.len());
        for role in roles {
            rows.push(CountryLeaderRoleRow {
                character: role.character,
                country: role.country,
                ideology: role.ideology,
                current_ideology: Recorded::Value(self.current_ideology(role.pointer).ok()),
            });
        }
        rows.sort_unstable_by_key(|row| (row.character, row.ideology as u32));
        TableRows::CountryLeaderRoles(rows)
    }

    fn party_leaders(&self, countries: &[Country], roles: &[Leader]) -> Result<TableRows> {
        let mut index = HashMap::with_capacity(roles.len());
        for role in roles {
            if index.insert(role.pointer, role).is_some() {
                return Err("duplicate native country leader role");
            }
        }
        let mut rows = Vec::new();
        for country in countries {
            let status = self.political_status(country.pointer)?;
            for party in self.pointers(status, status::PARTIES)? {
                self.check(party, PARTY, "native party leader roster type mismatch")?;
                let party_id = self.field(party, party::ID)?;
                for (ordinal, pointer) in self
                    .pointers(party, party::COUNTRY_LEADERS)?
                    .into_iter()
                    .enumerate()
                {
                    self.check(pointer, LEADER, "native party leader type mismatch")?;
                    let parent = self.pointer(pointer, leader::CHARACTER)?;
                    let role = if parent == 0 {
                        None
                    } else {
                        let role = index
                            .get(&pointer)
                            .ok_or("native party leader missing from character")?;
                        if role.character != self.character_id(parent)? {
                            return Err("native party leader parent mismatch");
                        }
                        Some(*role)
                    };
                    rows.push(PartyLeaderRow {
                        country: country.id,
                        party: party_id,
                        ordinal: ordinal as u32,
                        character: role.map(|entry| entry.character),
                        role: role.map(|entry| entry.ideology),
                        leader_id: self.field(pointer, LEADER_ID)?,
                    });
                }
            }
        }
        rows.sort_unstable_by_key(|row| (row.country, row.party, row.ordinal));
        Ok(TableRows::PartyLeaders(rows))
    }

    fn advisor_roles(&self, roster: &[Character]) -> Result<Vec<Advisor>> {
        let mut roles = Vec::new();
        for character in roster {
            let mut previous = None;
            ordered::walk::<{ advisor_node::SIZE }, _>(
                self,
                character.pointer + ADVISOR_ROLES,
                &character.body.0[ADVISOR_ROLES..],
                |ordinal, address, node| {
                    let hash = node.field::<u32>(advisor_node::KEY_HASH)?;
                    if previous.is_some_and(|key| key >= hash) {
                        return Err("native character advisor keys collide or are out of order");
                    }
                    previous = Some(hash);
                    let pointer = node.pointer(advisor_node::ADVISOR)?;
                    let header = Block::<{ cadvisor::CHARACTER + 8 }>::read(self, pointer)?;
                    if header.pointer(0)? != self.site(ADVISOR)? {
                        return Err("native character advisor role type mismatch");
                    }
                    if header.pointer(cadvisor::CHARACTER)? != character.pointer {
                        return Err("native advisor role belongs to another character");
                    }
                    roles.push(Advisor {
                        pointer,
                        character: character.id,
                        country: character.country,
                        ordinal: ordinal
                            .try_into()
                            .map_err(|_| "native advisor ordinal overflow")?,
                        key: node.text(self, address, advisor_node::KEY)?,
                    });
                    Ok(())
                },
            )?;
        }
        Ok(roles)
    }

    fn advisor_rows(&self, mut roles: Vec<Advisor>) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(roles.len());
        let pointers: Vec<_> = roles.iter().map(|role| role.pointer).collect();
        read_blocks::<{ TOOLTIP_BUCKETS + 17 }>(self.pid, &pointers, |index, pointer, body| {
            let role = &mut roles[index];
            let cache = self.advisor_modifiers(body.field(ADVISOR_MODIFIERS)?);
            let keys = self.advisor_keys::<TOOLTIP_STRIDE>(Block(body.field(TOOLTIP_BUCKETS)?));
            rows.push(AdvisorRoleRow {
                character: role.character,
                country: role.country,
                ordinal: role.ordinal,
                key: std::mem::take(&mut role.key),
                idea: body.text(self, pointer, cadvisor::IDEA_TOKEN)?,
                slot: body.text(self, pointer, cadvisor::SLOT)?,
                modifier_cache: Recorded::Value(cache.ok()),
                tooltip_keys: Recorded::Value(keys.ok()),
            });
            Ok(())
        })?;
        Ok(TableRows::AdvisorRoles(rows))
    }

    fn advisor_modifiers(&self, header: [u8; 16]) -> Result<AdvisorModifierCache> {
        let array = Array::from_header(header, modifier_entry::STRIDE)
            .ok_or("invalid native advisor modifier array")?;
        let entries = entries::<{ modifier_entry::STRIDE }, _>(self, array, |entry| {
            Ok(CachedModifier {
                definition: entry.field(modifier_entry::KEY)?,
                value: entry.field(modifier_entry::VALUE)?,
            })
        })?;
        Ok(AdvisorModifierCache { entries })
    }

    fn role_traits(
        &self,
        characters: &[Character],
        leaders: &[Leader],
        advisors: &[Advisor],
    ) -> Result<TableRows> {
        let mut rows = Vec::new();
        let mut shared = HashMap::new();
        for leader in leaders {
            self.collect_traits(
                &mut rows,
                &mut shared,
                leader.character,
                CharacterRoleTraitRow::COUNTRY_LEADER,
                leader.ideology as u32,
                leader.pointer + leader::TRAITS,
            )?;
        }
        for advisor in advisors {
            self.collect_traits(
                &mut rows,
                &mut shared,
                advisor.character,
                CharacterRoleTraitRow::ADVISOR,
                advisor.ordinal,
                advisor.pointer + cadvisor::TRAITS,
            )?;
        }
        for character in characters {
            let scientist = character.body.pointer(SCIENTIST)?;
            if scientist != 0 {
                self.check(scientist, SCIENTIST_TYPE, "native scientist type mismatch")?;
                self.collect_traits(
                    &mut rows,
                    &mut shared,
                    character.id,
                    CharacterRoleTraitRow::SCIENTIST,
                    0,
                    scientist + cscientist::TRAIT_DATA,
                )?;
            }
        }
        rows.sort_unstable_by_key(|row| (row.character, row.kind, row.role));
        Ok(TableRows::CharacterRoleTraits(rows))
    }

    fn collect_traits(
        &self,
        rows: &mut Vec<CharacterRoleTraitRow>,
        shared: &mut HashMap<usize, (u32, u32)>,
        character: u32,
        kind: u8,
        role: u32,
        address: usize,
    ) -> Result<()> {
        let pointers = self.pointers(address, 0)?;
        if pointers.is_empty() {
            return Ok(());
        }
        let mut tokens = Vec::with_capacity(pointers.len());
        let mut definitions = Vec::new();
        for pointer in pointers {
            if kind == CharacterRoleTraitRow::SCIENTIST {
                self.check(
                    pointer,
                    SCIENTIST_TRAIT,
                    "native scientist trait type mismatch",
                )?;
                tokens.push(self.field(pointer, cscientist::TRAIT_TOKEN)?);
            } else {
                let (token, ordinal) = if let Some(&pair) = shared.get(&pointer) {
                    pair
                } else {
                    let body = Block::<{ TRAIT_ORDINAL + 4 }>::read(self, pointer)?;
                    if body.pointer(0)? != self.site(LEADER_TRAIT)? {
                        return Err("native leader trait type mismatch");
                    }
                    let pair = (body.field(leader::TRAIT_TOKEN)?, body.field(TRAIT_ORDINAL)?);
                    shared.insert(pointer, pair);
                    pair
                };
                tokens.push(token);
                definitions.push(ordinal);
            }
        }
        rows.push(CharacterRoleTraitRow {
            character,
            kind,
            role,
            tokens,
            definitions,
        });
        Ok(())
    }
}
