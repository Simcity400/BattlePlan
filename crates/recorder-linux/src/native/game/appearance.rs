use super::{Block, COSMETIC_TAG, CountryBody, Game, Result};
use engine_native::{ccharacter, ccountry};
use engine_native_memory::{
    country_identity::Country,
    cpdx_array::{self, Array},
};
use engine_native_parts::cpolitical_status_layout::RULING_PARTY;
use engine_sites::Rva;
use replay_data::rows::{
    CountryAppearanceRow, Recorded, ReservedCountryNamingRow, Retired, Witnessed,
};

pub(super) const COUNTRY_DATABASE: Rva = Rva(0x45a2088);
const DIPLOMACY: Rva = Rva(0x436e810);
pub(super) const PARTY: Rva = Rva(0x43adaa8);
pub(super) const LEADER: Rva = Rva(0x43ab558);
pub(super) const CHARACTER: Rva = Rva(0x435f000);
pub(super) const IDEOLOGY: Rva = Rva(0x43accb0);
const NULL_IDEOLOGY: Rva = Rva(0x43ad138);

const DYNAMIC_BOUNDARY: usize = 0x80;
const COUNTRY_DIPLOMACY: usize = 0xf60;
const SUBJECTS: usize = 0x170;
const OVERLORD: usize = 0x188;
const DIPLOMACY_COUNTRY: usize = 0x2c0;
pub(super) const LEADER_IDEOLOGY: usize = 0x130;
const IDEOLOGY_TOKEN: usize = 0x10;
const GRAPHICAL_CULTURE: usize = 0x1000;
const GRAPHICAL_CULTURE_2D: usize = 0x1028;
pub(super) const ORIGINAL_TAG: usize = 0x12d4;
const ORIGINAL_TAG_BUCKETS: usize = 0x968;

impl Game {
    pub(super) fn diplomacy(&self, country: usize) -> Result<usize> {
        let diplomacy = self.pointer(country, COUNTRY_DIPLOMACY)?;
        self.check(diplomacy, DIPLOMACY, "native diplomacy type mismatch")?;
        if self.pointer(diplomacy, DIPLOMACY_COUNTRY)? != country {
            return Err("native diplomacy belongs to another country");
        }
        Ok(diplomacy)
    }

    pub(super) fn reserved_naming(
        &self,
        state: usize,
        slots: Array,
        links: Array,
        tags: Array,
    ) -> Result<(u32, ReservedCountryNamingRow)> {
        let database = self.pointer(self.site(COUNTRY_DATABASE)?, 0)?;
        let database_tags = self.array(database, 0, 32)?;
        let boundary: u32 = self.field(database, DYNAMIC_BOUNDARY)?;
        if database_tags.count != slots.count || boundary == 0 || boundary > slots.count {
            return Err("native country database differs from the country roster");
        }
        let reserved = self.pointer(slots.data, 0)?;
        self.check(
            reserved,
            super::COUNTRY,
            "native reserved country type mismatch",
        )?;
        if self.field::<u32>(reserved, ccountry::ID)? != 0 || self.field::<u32>(links.data, 0)? != 0
        {
            return Err("invalid reserved native country");
        }
        let mut roster = Vec::with_capacity(slots.count as usize);
        for slot in 0..slots.count {
            let country = self.pointer(slots.data, slot as usize * 8)?;
            self.check(
                country,
                super::COUNTRY,
                "native country roster type mismatch",
            )?;
            let id = self.field::<u32>(country, ccountry::ID)?;
            if country != reserved {
                let at = links
                    .element(id, 4)
                    .ok_or("native country roster link missing")?;
                if self.field::<u32>(at, 0)? != slot {
                    return Err("native country roster link mismatch");
                }
            }
            roster.push(id);
        }
        let status = self.political_status(reserved)?;
        let diplomacy = self.diplomacy(reserved)?;
        let party = self.pointer(status, RULING_PARTY)?;
        let group = (party != 0)
            .then(|| self.party(party, 0, party).map(|row| row.token))
            .transpose()?;
        let mut built = 0;
        for (index, offset) in [ccountry::NAME, ccountry::DEFINITE_NAME, ccountry::ADJECTIVE]
            .into_iter()
            .enumerate()
        {
            built |= u8::from(!self.text(reserved + offset)?.is_empty()) << index;
        }
        let original = self.field(reserved, ORIGINAL_TAG)?;
        let country = Country {
            pointer: reserved,
            canonical_slot: 0,
            id: 0,
        };
        let faction = self
            .country_faction(diplomacy)
            .ok()
            .map(Option::unwrap_or_default);
        let row = ReservedCountryNamingRow {
            tag: self.text(database_tags.data)?,
            name_tag: Vec::new(),
            cosmetic_tag: self.text(reserved + COSMETIC_TAG)?,
            leader_ideology: self.ruling_leader(status)?.0,
            group,
            overlord: self.field(diplomacy, OVERLORD)?,
            autonomy: self.autonomy(country, diplomacy)?.map(|row| row.state),
            built,
            original_tag: Recorded::Value(Some(self.original_tag(tags, original)?)),
            original_tag_reference: Recorded::Value(Some(original)),
            country_array: Recorded::Value(Some(roster)),
            dynamic_tag_boundary: Recorded::Value(Some(boundary as i32)),
            original_tag_buckets: Recorded::Value(self.original_tag_buckets(state).ok()),
            owned_state_count: Recorded::Value(Some(
                self.array(reserved, ccountry::OWNED_STATES, 8)?.count as i32,
            )),
            faction: Recorded::Value(faction),
            land_theatre_count: Recorded::Value(Some(
                self.array(reserved, ccountry::THEATRES, 8)?.count,
            )),
            launch_sources: Recorded::Value(Some(self.reserved_launch_sources(state, reserved))),
            reverse_visibility: Recorded::Value(
                self.reverse_visibility(diplomacy, links, faction).ok(),
            ),
            country_intel_sample: Recorded::Value(None),
            attack: Recorded::Value(Witnessed(None)),
            movement: Recorded::Value(Retired),
            raw_country_observations: Recorded::Value(Retired),
            transport_mission_inputs: Recorded::Value(Retired),
        };
        Ok((boundary, row))
    }

    fn original_tag_buckets(&self, state: usize) -> Result<Vec<Vec<u32>>> {
        let buckets = self.array(state, ORIGINAL_TAG_BUCKETS, cpdx_array::STRIDE)?;
        let mut rows = Vec::new();
        for ordinal in 0..buckets.count {
            let header = buckets
                .element(ordinal, cpdx_array::STRIDE)
                .ok_or("native original tag bucket outside list")?;
            let members = self.array(header, 0, 4)?;
            rows.push(super::cores::words(self, members)?);
            if self.array(header, 0, 4)? != members {
                return Err("native original tag members changed during capture");
            }
        }
        if self.array(state, ORIGINAL_TAG_BUCKETS, cpdx_array::STRIDE)? != buckets {
            return Err("native original tag list changed during capture");
        }
        Ok(rows)
    }

    fn original_tag(&self, tags: Array, original: i32) -> Result<Vec<u8>> {
        if original <= 0 {
            return Ok(Vec::new());
        }
        self.text(
            tags.element(original as u32, 32)
                .ok_or("original native country tag outside roster")?,
        )
    }

    pub(super) fn ideology_id(&self, ideology: usize) -> Result<u32> {
        let header = Block::<12>::read(self, ideology)?;
        let kind = header.pointer(0)?;
        if kind != self.site(IDEOLOGY)? && kind != self.site(NULL_IDEOLOGY)? {
            return Err("invalid native country leader ideology type");
        }
        header.field(8)
    }

    fn ruling_leader(&self, politics: usize) -> Result<(Vec<u8>, Option<u32>)> {
        let party = self.pointer(politics, RULING_PARTY)?;
        if party == 0 {
            return Ok((Vec::new(), None));
        }
        self.check(party, PARTY, "native ruling party type mismatch")?;
        let leaders = self.array(
            party,
            engine_native::cpolitical_party_layout::COUNTRY_LEADERS,
            8,
        )?;
        if leaders.count == 0 {
            return Ok((Vec::new(), None));
        }
        let leader = self.pointer(leaders.data, 0)?;
        self.check(leader, LEADER, "native country leader type mismatch")?;
        let ideology = self.pointer(leader, LEADER_IDEOLOGY)?;
        self.ideology_id(ideology)?;
        let character = match self.pointer(
            leader,
            engine_native_parts::ccountry_leader_layout::CHARACTER,
        )? {
            0 => None,
            character => {
                self.check(character, CHARACTER, "native leader character mismatch")?;
                if self.field::<u32>(character, ccharacter::TYPE)? != ccharacter::REFERENCE_TYPE {
                    return Err("invalid native leader character reference");
                }
                Some(self.field(character, ccharacter::ID)?)
            }
        };
        Ok((self.text(ideology + IDEOLOGY_TOKEN)?, character))
    }

    pub(super) fn appearance(
        &self,
        country: Country,
        tags: Array,
        boundary: u32,
        diplomacy: usize,
        status: usize,
        body: &CountryBody,
    ) -> Result<CountryAppearanceRow> {
        let object = country.pointer;
        let roster = self.array(diplomacy, SUBJECTS, 4)?;
        let mut subjects = Vec::new();
        for ordinal in 0..roster.count {
            subjects.push(self.field(roster.data, ordinal as usize * 4)?);
        }
        let original: i32 = body.field(ORIGINAL_TAG)?;
        let original_tag = self.original_tag(tags, original)?;
        let name_tag = if country.canonical_slot >= boundary {
            original_tag.clone()
        } else {
            Vec::new()
        };
        let (leader_ideology, leader_character) = self.ruling_leader(status)?;
        let colours = body.field::<[u8; 48]>(ccountry::CURRENT_PRIMARY_COLOR)?;
        let colour =
            |offset: usize| u32::from_le_bytes(colours[offset..offset + 4].try_into().unwrap());
        Ok(CountryAppearanceRow {
            country: country.id,
            subjects: Recorded::Value(subjects),
            red: colour(0),
            green: colour(4),
            blue: colour(8),
            alpha: colour(12),
            ui_red: colour(32),
            ui_green: colour(36),
            ui_blue: colour(40),
            ui_alpha: colour(44),
            cosmetic_tag: body.text(self, object, COSMETIC_TAG)?,
            name_tag,
            leader_ideology,
            leader_character,
            overlord: self.field(diplomacy, OVERLORD)?,
            graphical_culture: body.text(self, object, GRAPHICAL_CULTURE)?,
            graphical_culture_2d: body.text(self, object, GRAPHICAL_CULTURE_2D)?,
            old_name: Some(body.text(self, object, ccountry::OLD_NAME)?),
            old_adjective: Some(body.text(self, object, ccountry::OLD_ADJECTIVE)?),
            old_definite_name: Some(body.text(self, object, ccountry::OLD_DEFINITE_NAME)?),
            original_tag: Recorded::Value(Some(original_tag)),
            original_tag_reference: Recorded::Value(Some(original)),
            transport_convoys: Recorded::Value(Retired),
        })
    }
}
