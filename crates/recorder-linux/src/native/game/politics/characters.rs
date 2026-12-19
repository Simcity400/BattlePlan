use super::super::{appearance::CHARACTER, equipment::visit_entries, read_blocks};
use super::{Block, Country, Game, Result, Snapshot, TableRows};
use engine_characters::advisor_tokens;
use engine_native::{cadvisor, ccharacter, ccountry};
use engine_native_memory::cpdx_array::Array;
use engine_native_politics::{ccountry_characters as roster, character_portrait_entry as portrait};
use engine_sites::Rva;
use replay_data::rows::{
    AdvisorTokenRow, AvailableAdvisorRow, CharacterPortrait, CharacterPortraitRow, CharacterRow,
    CountryCharacterRow, HiredAdvisorRow, SliceReadRow, TableId,
};

const MANAGER: Rva = Rva(0x4494a50);
const MANAGER_POINTER: usize = 0x698;
pub(in crate::native::game) const COUNTRY_CHARACTERS: Rva = Rva(0x435f470);
pub(in crate::native::game) const COUNTRY_ROSTER: usize = 0xfc8;
pub(super) const TEMPLATE: Rva = Rva(0x435f198);
const PORTRAITS: Rva = Rva(0x435f120);
pub(super) const ADVISOR: Rva = Rva(0x435f748);
const NAME_TOKEN: usize = 0x14;
pub(super) const TEMPLATE_POINTER: usize = 0x18;
const NAME: usize = 0x20;
const TOKEN: usize = 0x40;
const COUNTRY: usize = 0x60;
const GENDER: usize = 0x68;
const PORTRAIT_HOLDER: usize = 0x70;
const PORTRAIT_ARRAY: usize = 0x78;
const TEMPLATE_FILE: usize = 0x10;
const TEMPLATE_LINE: usize = 0x30;
const TEMPLATE_GENERATED: usize = 0x278;
const ADVISOR_TOKENS: usize = 0x58;

pub(super) struct Character {
    pub(super) id: u32,
    pub(super) country: u32,
    pub(super) pointer: usize,
    pub(super) body: Block<0x108>,
    roster: u8,
    ordinal: u32,
}

impl Game {
    pub(super) fn characters(
        &self,
        state: usize,
        countries: &[Country],
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        let manager = self.character_manager(state);
        snapshot.record(
            TableId::AdvisorTokens,
            manager.and_then(|p| self.advisor_tokens(p)),
        );
        let roster = manager.and_then(|p| self.character_roster(p));
        let roster = roster.as_deref().map_err(|&reason| reason);
        snapshot.record(
            TableId::Characters,
            roster.and_then(|rows| self.character_names(rows)),
        );
        snapshot.record(
            TableId::CharacterPortraits,
            roster.and_then(|rows| self.character_portraits(rows)),
        );
        self.character_roles(roster, countries, snapshot);
        self.commanders(roster, hour, full, snapshot);

        let members = self.country_members(countries);
        if members.is_ok() {
            snapshot
                .reads
                .extend(countries.iter().map(|country| SliceReadRow {
                    table: TableId::AvailableAdvisors.index() as u32,
                    owner: country.id,
                    sample_hour: hour,
                }));
        }
        snapshot.group(
            [
                TableId::CountryCharacters,
                TableId::CountryRetiredCharacters,
                TableId::AvailableAdvisors,
                TableId::HiredAdvisors,
            ],
            members,
        );
    }

    pub(in crate::native::game) fn character_manager(&self, state: usize) -> Result<usize> {
        let manager = self.pointer(state, MANAGER_POINTER)?;
        self.check(manager, MANAGER, "native character manager type mismatch")?;
        Ok(manager)
    }

    fn character_roster(&self, manager: usize) -> Result<Vec<Character>> {
        let mut characters = Vec::new();
        for (roster, offset) in [
            ccharacter::manager::HISTORICAL_CHARACTERS,
            ccharacter::manager::DYNAMIC_CHARACTERS,
        ]
        .into_iter()
        .enumerate()
        {
            let pointers = self.pointers(manager, offset)?;
            read_blocks(self.pid, &pointers, |ordinal, pointer, body| {
                if body.pointer(0)? != self.site(CHARACTER)?
                    || body.field::<u32>(ccharacter::TYPE)? != ccharacter::REFERENCE_TYPE
                {
                    return Err("native character roster type mismatch");
                }
                characters.push(Character {
                    id: body.field(ccharacter::ID)?,
                    country: body.field(COUNTRY)?,
                    pointer,
                    body,
                    roster: roster as u8,
                    ordinal: ordinal as u32,
                });
                Ok(())
            })?;
        }
        characters.sort_unstable_by_key(|entry| entry.id);
        if characters.windows(2).any(|pair| pair[0].id == pair[1].id) {
            return Err("duplicate native character reference");
        }
        Ok(characters)
    }

    fn character_names(&self, roster: &[Character]) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(roster.len());
        let mut templates = Vec::with_capacity(roster.len());
        for entry in roster {
            let template = entry.body.pointer(TEMPLATE_POINTER)?;
            templates.push(template);
            rows.push(CharacterRow {
                id: entry.id,
                country: entry.country,
                name_token_id: entry.body.field(NAME_TOKEN)?,
                gender: entry.body.field(GENDER)?,
                roster: entry.roster,
                ordinal: entry.ordinal,
                name: entry.body.text(self, entry.pointer, NAME)?,
                token: entry.body.text(self, entry.pointer, TOKEN)?,
                template_present: u8::from(template != 0),
                ..Default::default()
            });
        }
        read_blocks::<{ TEMPLATE_GENERATED + 1 }>(self.pid, &templates, |index, pointer, body| {
            if body.pointer(0)? != self.site(TEMPLATE)? {
                return Err("native character template type mismatch");
            }
            let row = &mut rows[index];
            row.template_tag = body.field(ccharacter::template::TAG)?;
            row.template_file = body.text(self, pointer, TEMPLATE_FILE)?;
            row.template_line = body.field(TEMPLATE_LINE)?;
            row.template_generated = body.field(TEMPLATE_GENERATED)?;
            Ok(())
        })?;
        Ok(TableRows::Characters(rows))
    }

    fn character_portraits(&self, roster: &[Character]) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(roster.len());
        let mut pointers = Vec::new();
        for entry in roster {
            if entry.body.pointer(PORTRAIT_HOLDER)? != self.site(PORTRAITS)? {
                return Err("native character portrait holder type mismatch");
            }
            let entries = Array::from_header(entry.body.field(PORTRAIT_ARRAY)?, portrait::STRIDE)
                .ok_or("invalid native portrait array")?;
            for index in 0..entries.count {
                let pointer = entries
                    .element(index, portrait::STRIDE)
                    .ok_or("native portrait outside array")?;
                pointers.push((rows.len(), pointer));
            }
            rows.push(CharacterPortraitRow {
                character: entry.id,
                portraits: Vec::with_capacity(entries.count as usize),
            });
        }
        let addresses: Vec<_> = pointers.iter().map(|&(_, pointer)| pointer).collect();
        read_blocks::<{ portrait::STRIDE }>(self.pid, &addresses, |index, pointer, body| {
            rows[pointers[index].0].portraits.push(CharacterPortrait {
                category: body.field(portrait::ROLE)?,
                size: body.field(portrait::SIZE)?,
                is_set: body.field(8)?,
                kind: body.field(portrait::KIND)?,
                identity: body.text(self, pointer, portrait::IDENTITY)?,
            });
            Ok(())
        })?;
        Ok(TableRows::CharacterPortraits(rows))
    }

    fn country_members(&self, countries: &[Country]) -> Result<[TableRows; 4]> {
        let mut active = Vec::new();
        let mut retired = Vec::new();
        let mut available = Vec::new();
        let mut hired = Vec::new();
        for country in countries {
            let object = self.pointer(country.pointer, COUNTRY_ROSTER)?;
            if object == 0 {
                continue;
            }
            self.check(
                object,
                COUNTRY_CHARACTERS,
                "native country character pool type mismatch",
            )?;
            if self.pointer(object, ccountry::rosters::OWNER)? != country.pointer {
                return Err("native character pool owner mismatch");
            }
            for (offset, rows) in [
                (roster::ACTIVE_CHARACTERS, &mut active),
                (roster::RETIRED_CHARACTERS, &mut retired),
            ] {
                let records = self.array(object, offset, roster::ACTIVE_RECORD_STRIDE)?;
                visit_entries::<{ roster::ACTIVE_RECORD_STRIDE }>(
                    self,
                    records,
                    |ordinal, record| {
                        let pointer = record.pointer(0)?;
                        rows.push(CountryCharacterRow {
                            country: country.id,
                            ordinal,
                            character: (pointer != 0)
                                .then(|| self.character_id(pointer))
                                .transpose()?,
                        });
                        Ok(())
                    },
                )?;
            }
            for (ordinal, role) in self
                .pointers(object, roster::AVAILABLE_ADVISORS)?
                .into_iter()
                .enumerate()
            {
                let (character, idea) = self.advisor_identity(role)?;
                available.push(AvailableAdvisorRow {
                    country: country.id,
                    ordinal: ordinal as u32,
                    character,
                    idea,
                });
            }
            for (ordinal, role) in self
                .pointers(object, roster::APPOINTED_ADVISORS)?
                .into_iter()
                .enumerate()
            {
                let (character, idea) = self.advisor_identity(role)?;
                hired.push(HiredAdvisorRow {
                    country: country.id,
                    ordinal: ordinal as u32,
                    character,
                    idea,
                    slot: self.text(role + cadvisor::SLOT)?,
                });
            }
        }
        Ok([
            TableRows::CountryCharacters(active),
            TableRows::CountryRetiredCharacters(retired),
            TableRows::AvailableAdvisors(available),
            TableRows::HiredAdvisors(hired),
        ])
    }

    pub(super) fn advisor_identity(&self, role: usize) -> Result<(u32, Vec<u8>)> {
        let body = Block::<{ cadvisor::IDEA_TOKEN + 32 }>::read(self, role)?;
        if body.pointer(0)? != self.site(ADVISOR)? {
            return Err("native advisor type mismatch");
        }
        let character = self.character_id(body.pointer(cadvisor::CHARACTER)?)?;
        Ok((character, body.text(self, role, cadvisor::IDEA_TOKEN)?))
    }

    pub(super) fn character_id(&self, pointer: usize) -> Result<u32> {
        let reference = self.reference(pointer, CHARACTER, ccharacter::REFERENCE_TYPE)?;
        if reference == 0 {
            return Err("null native character reference");
        }
        Ok((reference >> 32) as u32)
    }

    fn advisor_tokens(&self, manager: usize) -> Result<TableRows> {
        let header = Block::read(self, manager + ADVISOR_TOKENS)?;
        let mut keys = self.advisor_keys::<{ advisor_tokens::STRIDE }>(header)?;
        keys.sort_unstable();
        if keys.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err("duplicate native advisor token");
        }
        Ok(TableRows::AdvisorTokens(
            keys.into_iter()
                .enumerate()
                .map(|(ordinal, token)| AdvisorTokenRow {
                    ordinal: ordinal as u32,
                    token,
                })
                .collect(),
        ))
    }

    pub(super) fn advisor_keys<const STRIDE: usize>(
        &self,
        header: Block<17>,
    ) -> Result<Vec<Vec<u8>>> {
        let buckets = header.pointer(0)?;
        let count = header.field::<u32>(8)?;
        let mask = header.field::<u32>(12)?;
        let overflow = header.0[16];
        let capacity = mask
            .checked_add(1)
            .filter(|n| n.is_power_of_two())
            .ok_or("invalid native advisor bucket mask")?;
        if buckets == 0 || count > capacity || overflow == u8::MAX {
            return Err("invalid native advisor token table");
        }
        if count == 0 {
            return Ok(Vec::new());
        }
        let records = Array {
            data: buckets,
            count: capacity
                .checked_add(u32::from(overflow))
                .ok_or("native advisor bucket overflow")?,
        };
        let mut keys = Vec::new();
        visit_entries::<STRIDE>(self, records, |index, bucket| {
            match bucket.0[advisor_tokens::DISTANCE] {
                0 => return Ok(()),
                255 => return Err("unexpected native advisor token sentinel"),
                _ => {
                    let pointer = records
                        .element(index, STRIDE)
                        .ok_or("native advisor bucket overflow")?;
                    keys.push(bucket.text(self, pointer, advisor_tokens::KEY)?);
                }
            }
            Ok(())
        })?;
        if keys.len() != count as usize {
            return Err("native advisor token count mismatch");
        }
        Ok(keys)
    }
}
